use super::*;

#[path = "camera/node_navigation.rs"]
mod node_navigation;

const MIN: f32 = 0.4;
const MAX: f32 = 2.;

// Fit follows the measured viewport across docking, orientation and resize.
// Manual zoom keeps the scroll handle as the sole pan state.
#[derive(Default, Clone, Copy)]
pub(super) enum Camera {
    #[default]
    Actual,
    Manual(f32),
    Fit,
}

impl Camera {
    pub(super) fn scale(self, graph: (f32, f32), viewport: (f32, f32)) -> f32 {
        match self {
            Self::Actual => 1.,
            Self::Manual(s) => s.clamp(MIN, MAX),
            Self::Fit => (viewport.0 / graph.0)
                .min(viewport.1 / graph.1)
                .clamp(MIN, 1.),
        }
    }
}

impl Shell {
    pub(super) fn canvas_bar(&self) -> f32 {
        metrics::BUTTON.max(self.line + 4.) + 16.
    }
    pub(super) fn graph_viewport(&self) -> (f32, f32) {
        let rect = self.layout.canvas;
        (rect.w as f32, (rect.h as f32 - self.canvas_bar()).max(0.))
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) extent: Cell<(f32, f32)>,
    space: bool,
    pan: Option<Pan>,
    edge: Option<Point<Pixels>>,
    scheduled: bool,
}

struct Pan {
    button: MouseButton,
    start: Point<Pixels>,
    original: Point<Pixels>,
}

fn edge_speed(distance: Pixels) -> Pixels {
    px((metrics::BUTTON - f32::from(distance)).max(0.) * 0.375)
}

impl Studio {
    fn flow_bounds(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.scroll.bounds();
        (self.document.editable()?.view == View::Flowchart
            && bounds.size.width > px(0.)
            && bounds.size.height > px(0.))
        .then_some(bounds)
    }

    // Window DIP, including the centered margins of the flex child in flowchart().
    pub(super) fn world_to_screen(&self, world: (f32, f32)) -> Option<Point<Pixels>> {
        let b = self.flow_bounds()?;
        let extent = self.navigation.extent.get();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let z = self.camera.scale(extent, (w, h));
        Some(
            b.origin
                + self.scroll.offset()
                + point(
                    px((w - extent.0 * z).max(0.) / 2. + world.0 * z),
                    px((h - extent.1 * z).max(0.) / 2. + world.1 * z),
                ),
        )
    }

    pub(super) fn screen_to_world(&self, screen: Point<Pixels>) -> Option<(f32, f32)> {
        let b = self.flow_bounds()?;
        if !b.contains(&screen) {
            return None;
        }
        let z = self.camera.scale(
            self.navigation.extent.get(),
            (b.size.width.into(), b.size.height.into()),
        );
        let p = screen - self.world_to_screen((0., 0.))?;
        Some((f32::from(p.x) / z, f32::from(p.y) / z))
    }

    fn navigable(&self, cx: &App) -> bool {
        !self.blocked(cx)
            && self.workbench.drawer.is_none()
            && self.workbench.drag.is_none()
            && self.flow_bounds().is_some()
    }

    pub(super) fn cancel_navigation(&mut self) -> bool {
        self.library_pressed = false;
        self.reorder = None;
        self.navigation.space = false;
        self.navigation.edge = None;
        if let Some(pan) = self.navigation.pan.take() {
            self.scroll.set_offset(pan.original);
            return true;
        }
        false
    }

    pub(super) fn space_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        // The shared key capture also receives events in Steps view.
        if self.navigate_nodes(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if e.keystroke.key == "space"
            && e.keystroke.modifiers == Default::default()
            && !e.is_held
            && self.navigable(cx)
            && (self.focus.is_focused(w)
                || self.camera_focus.contains_focused(w, cx)
                || self
                    .canvas_controls
                    .borrow()
                    .values()
                    .any(|item| item.focus.is_focused(w)))
        {
            self.navigation.space = true;
        }
    }

    pub(super) fn space_up(&mut self, e: &gpui::KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if e.keystroke.key == "space" {
            self.navigation.space = false;
        }
    }

    pub(super) fn pan_start(
        &mut self,
        e: &gpui::MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation.pan.is_some() {
            self.cancel_navigation();
            cx.notify();
            return;
        }
        if (e.button == MouseButton::Middle
            || (self.navigation.space && e.button == MouseButton::Left))
            && !cx.has_active_drag()
            && self.navigable(cx)
            && self.scroll.bounds().contains(&e.position)
        {
            w.focus(&self.focus, cx);
            self.navigation.pan = Some(Pan {
                button: e.button,
                start: e.position,
                original: self.scroll.offset(),
            });
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    fn scroll_to(&self, p: Point<Pixels>, w: &mut Window) -> bool {
        let max = self.scroll.max_offset();
        let next = point(p.x.clamp(-max.x, px(0.)), p.y.clamp(-max.y, px(0.)));
        if self.scroll.offset() == next {
            return false;
        }
        self.scroll.set_offset(next);
        w.refresh();
        true
    }

    pub(super) fn pan_move(
        &mut self,
        e: &gpui::MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pan) = &self.navigation.pan {
            if e.pressed_button == Some(pan.button) && self.navigable(cx) {
                self.scroll_to(pan.original + (e.position - pan.start), w);
            } else {
                self.cancel_navigation();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        // GPUI starts a drag in the bubble phase after this capture listener.
        // Confirm the active payload after dispatch, including the very first move.
        self.navigation.edge = (e.pressed_button == Some(MouseButton::Left)
            && self.scroll.bounds().contains(&e.position))
        .then_some(e.position);
        if self.navigation.edge.is_some() && !self.navigation.scheduled {
            self.navigation.scheduled = true;
            cx.defer_in(w, Self::edge_tick);
        }
    }

    fn edge_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.navigation.scheduled = false;
        let Some(p) = self.navigation.edge else {
            return;
        };
        if !cx.has_active_drag() || self.blocked(cx) || self.workbench.drag.is_some() {
            return;
        }
        let Some(mut b) = self.flow_bounds() else {
            return;
        };
        // The Actions drawer covers the left edge. Use only its exposed canvas.
        if self.workbench.drawer == Some(Side::Left) && self.library_pressed {
            let layout = self.measure_shell(w, cx.text_scale_factor(), "").layout;
            let covered = px(layout.panel(Side::Left).size as f32 + 8.);
            b.origin.x += covered;
            b.size.width -= covered;
        } else if self.workbench.drawer.is_some() {
            return;
        }
        if !b.contains(&p) {
            return;
        }
        let delta = point(
            edge_speed(p.x - b.left()) - edge_speed(b.right() - p.x),
            edge_speed(p.y - b.top()) - edge_speed(b.bottom() - p.y),
        );
        if self.scroll_to(self.scroll.offset() + delta, w) {
            self.navigation.scheduled = true;
            cx.on_next_frame(w, Self::edge_tick);
        }
    }

    pub(super) fn pan_end(
        &mut self,
        e: &gpui::MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigation.edge = None;
        if let Some(pan) = self.navigation.pan.take() {
            if pan.button == e.button && self.navigable(cx) {
                self.scroll_to(pan.original + (e.position - pan.start), w);
            } else {
                self.scroll_to(pan.original, w);
            }
            cx.stop_propagation();
        }
    }

    pub(super) fn wheel_zoom(
        &mut self,
        e: &gpui::ScrollEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !e.modifiers.control
            || !self.navigable(cx)
            || !self.scroll.bounds().contains(&e.position)
        {
            return;
        }
        cx.stop_propagation();
        let dy = f32::from(e.delta.pixel_delta(px(metrics::ROW_COMFORTABLE)).y);
        if dy != 0. && !cx.has_active_drag() && self.navigation.pan.is_none() {
            self.zoom_at(Some(0.1 * dy.signum()), e.position, w, cx);
        }
    }

    pub(super) fn reset_zoom(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.navigable(cx) {
            self.cancel_navigation();
            cx.stop_active_drag(w);
            self.camera = Camera::Actual;
            self.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    pub(super) fn change_zoom(
        &mut self,
        delta: Option<f32>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.zoom_at(delta, w.mouse_position(), w, c);
    }

    fn zoom_at(
        &mut self,
        delta: Option<f32>,
        cursor: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.navigable(c) {
            return;
        }
        self.cancel_navigation();
        let graph = self.navigation.extent.get();
        let bounds = self.scroll.bounds();
        let viewport = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let old = self.camera.scale(graph, viewport);
        c.stop_active_drag(w);
        if let Some(delta) = delta {
            let new = ((old + delta) * 100.).round().clamp(MIN * 100., MAX * 100.) / 100.;
            let cursor = if bounds.contains(&cursor) {
                cursor
            } else {
                bounds.center()
            };
            let Some((x, y)) = self.screen_to_world(cursor) else {
                return;
            };
            let anchor = cursor - bounds.origin;
            self.scroll.set_offset(point(
                px((f32::from(anchor.x) - x * new).clamp((viewport.0 - graph.0 * new).min(0.), 0.)),
                px((f32::from(anchor.y) - y * new).clamp((viewport.1 - graph.1 * new).min(0.), 0.)),
            ));
            self.camera = Camera::Manual(new);
        } else {
            self.camera = Camera::Fit;
            self.scroll.set_offset(Point::default());
        }
        c.notify();
    }

    pub(super) fn canvas_layout(
        &self,
        scale: Option<f32>,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let height = px(shell.canvas_bar() - 16.);
        let control = |id: &'static str,
                       text: &'static str,
                       label: &'static str,
                       action: Box<dyn gpui::Action>,
                       enabled: bool| {
            button(theme, id)
                .h(height)
                .min_w(px(32.))
                .px_1()
                .justify_center()
                .aria_label(label)
                .tooltip(commands::tip(theme, label))
                .child(text)
                .when(!enabled, |d| {
                    d.text_color(rgb(theme.muted)).cursor_default()
                })
                .when(enabled, |d| {
                    d.on_click(move |_, w, c| w.dispatch_action(action.boxed_clone(), c))
                })
        };
        let layout = self.locale.label(["Layout", "Bố cục"]);
        div()
            .absolute()
            .track_focus(&self.camera_focus)
            .bottom(px(8.))
            .right(px(8.))
            .flex()
            .items_center()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .bg(rgb(theme.panel))
            .rounded(px(metrics::DIALOG_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .when_some(scale, |bar, z| {
                bar.child(control(
                    "zoom-out",
                    "−",
                    self.locale.label(["Zoom out", "Thu nhỏ"]),
                    Box::new(ZoomOut),
                    z > MIN,
                ))
                .child(
                    button(theme, "zoom-reset")
                        .px_1()
                        .h(height)
                        .justify_center()
                        .aria_label(
                            self.locale
                                .label(["Reset zoom (Ctrl+0)", "Đặt lại thu phóng (Ctrl+0)"]),
                        )
                        .on_click(|_, w, c| w.dispatch_action(Box::new(ResetZoom), c))
                        .child(format!("{:.0}%", z * 100.)),
                )
                .child(control(
                    "zoom-in",
                    "+",
                    self.locale.label(["Zoom in", "Phóng to"]),
                    Box::new(ZoomIn),
                    z < MAX,
                ))
                .child(control(
                    "view.fit",
                    self.locale.label(["Fit", "Vừa"]),
                    self.locale.label(["Fit workflow (F)", "Vừa khung (F)"]),
                    Box::new(Fit),
                    true,
                ))
                .child(div().w(px(1.)).h_5().bg(rgb(theme.border)))
            })
            .child(
                button(theme, "canvas-layout")
                    .h(height)
                    .key_context("LayoutTrigger")
                    .track_focus(&self.layout_trigger)
                    .aria_label(layout)
                    .when(self.menu.is_none(), |d| {
                        d.tooltip(commands::tip(theme, layout))
                    })
                    .aria_expanded(self.menu == Some(Menu::Layout))
                    .px_2()
                    .child(Icon::Layout.glyph(theme.muted))
                    .when(shell.layout.canvas.w as f32 >= shell.canvas_controls, |d| {
                        d.child(layout)
                    })
                    .child(Icon::Down.glyph(theme.muted))
                    .on_click(cx.listener(|this, _, w, c| this.open_menu(Menu::Layout, w, c))),
            )
            .when(self.menu == Some(Menu::Layout), |d| {
                d.child(self.choice_menu(Menu::Layout, shell, theme, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn camera_gestures_and_cancellation(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        let offset =
            |cx: &mut gpui::VisualTestContext| studio.read_with(cx, |s, _| s.scroll.offset());
        let bounds = studio.read_with(cx, |s, _| s.scroll.bounds());
        let p = bounds.center() - point(px(14.), px(10.));
        let wheel = gpui::ScrollEvent {
            position: p,
            modifiers: gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            delta: gpui::ScrollDelta::Lines(point(0., 1.)),
            ..Default::default()
        };
        for _ in 0..7 {
            cx.simulate_event(wheel.clone());
        }
        let before = studio.read_with(cx, |s, _| s.screen_to_world(p).unwrap());
        cx.simulate_event(wheel);
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Manual(1.8)));
            let after = s.world_to_screen(before).unwrap();
            assert!(
                (after.x - p.x).abs() < px(1.) && (after.y - p.y).abs() < px(1.),
                "{after:?} {p:?}"
            );
            assert!(s.screen_to_world(Point::default()).is_none());
        });
        let start = offset(cx);
        let end = p - point(px(15.), px(19.));
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        for cancel in 0..3 {
            cx.simulate_mouse_down(p, MouseButton::Middle, Default::default());
            cx.simulate_mouse_move(end, MouseButton::Middle, Default::default());
            assert_ne!(offset(cx), start);
            if cancel == 2 {
                cx.deactivate_window();
            } else if cancel == 0 {
                cx.simulate_keystrokes("escape");
            } else {
                cx.simulate_mouse_move(end, None, Default::default());
            }
            cx.simulate_mouse_up(end, MouseButton::Middle, Default::default());
            assert_eq!(offset(cx), start);
        }
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, MouseButton::Middle, Default::default());
        assert_eq!(offset(cx), start);
        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_mouse_down(p, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        assert_ne!(offset(cx), start);
        cx.simulate_keystrokes("ctrl-0");
        assert_eq!(offset(cx), Point::default());
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Actual));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), Draft::sample().document());
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
        cx.simulate_keystrokes("alt-3");
        assert!(studio.read_with(cx, |s, _| s.screen_to_world(p).is_none()));
    }

    #[gpui::test]
    fn camera_matches_rendered_node_centers(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        for keys in ["alt-1 f", "alt-2 f"] {
            cx.simulate_keystrokes(keys);
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                let graph = Graph::new(draft.root(), draft.editor().orientation());
                for item in graph.items {
                    if let Kind::Node(node, _) = item.kind {
                        let actual = s.canvas_controls.borrow()
                            [&format!("node-{}", node.id().as_str())]
                            .bounds
                            .get()
                            .center();
                        let expected = s
                            .world_to_screen((
                                item.origin.0 + item.size.0 / 2.,
                                item.origin.1 + item.size.1 / 2.,
                            ))
                            .unwrap();
                        assert!(
                            (actual.x - expected.x).abs() <= px(1.)
                                && (actual.y - expected.y).abs() <= px(1.),
                            "{actual:?} {expected:?}"
                        );
                    }
                }
            });
        }
    }

    #[gpui::test]
    fn camera_edge_drag(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(1366.), px(768.)));
        for _ in 0..10 {
            cx.dispatch_action(ZoomIn);
        }
        for library in [true, false] {
            cx.update(|w, c| {
                studio.update(c, |s, _| {
                    s.scroll.set_offset(Point::default());
                    w.refresh();
                })
            });
            cx.run_until_parked();
            let start = studio.read_with(cx, |s, _| {
                if library {
                    s.library_scroll.bounds_for_item(1).unwrap().center()
                } else {
                    s.canvas_controls.borrow()["node-intake"]
                        .bounds
                        .get()
                        .center()
                }
            });
            let b = studio.read_with(cx, |s, _| s.scroll.bounds());
            if !library {
                assert!(b.contains(&start), "{b:?} {start:?}");
                // A pan starting on an action must never arm its reorder source.
                cx.simulate_click(start, Default::default());
                let space = gpui::Keystroke::parse("space").unwrap();
                cx.simulate_event(KeyDownEvent {
                    keystroke: space.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
                let moved = start - point(px(0.), px(16.));
                cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
                studio.read_with(cx, |s, c| {
                    assert!(s.navigation.pan.is_some() && s.reorder.is_none());
                    assert!(!c.has_active_drag() && s.scroll.offset().y < px(0.));
                });
                cx.simulate_keystrokes("escape");
                cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
                cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
                assert_eq!(
                    studio.read_with(cx, |s, _| s.scroll.offset()),
                    Point::default()
                );
            }
            let p = point(b.center().x, b.bottom() - px(4.));
            let y = studio.read_with(cx, |s, _| s.scroll.offset().y);
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            cx.simulate_mouse_move(p, MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |_, cx| cx.has_active_drag()));
            cx.simulate_mouse_move(p, MouseButton::Left, Default::default());
            cx.simulate_event(gpui::ScrollEvent {
                position: p,
                modifiers: gpui::Modifiers {
                    control: true,
                    ..Default::default()
                },
                delta: gpui::ScrollDelta::Lines(point(0., -1.)),
                ..Default::default()
            });
            assert!(
                studio.read_with(cx, |s, c| matches!(s.camera, Camera::Manual(MAX))
                    && c.has_active_drag())
            );
            cx.run_until_parked();
            let next = studio.read_with(cx, |s, _| s.scroll.offset().y);
            assert!(next < y, "{next:?} vs {y:?}");
            // Test platform does not tick the display clock automatically.
            cx.update(|w, c| studio.update(c, |s, c| s.edge_tick(w, c)));
            let more = studio.read_with(cx, |s, _| s.scroll.offset().y);
            assert!(more < next);
            cx.simulate_keystrokes("escape");
            cx.update(|w, c| studio.update(c, |s, c| s.edge_tick(w, c)));
            assert_eq!(more, studio.read_with(cx, |s, _| s.scroll.offset().y));
            assert!(!studio.read_with(cx, |_, cx| cx.has_active_drag()));
            cx.simulate_mouse_up(p, MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
        }
    }

    #[test]
    fn camera_empty_sequence_fits_both_orientations() {
        let draft = Draft::sample();
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let mut root = draft.root();
            root.nodes = &[];
            let graph = Graph::new(root, orientation);
            assert_eq!(graph.items.len(), 3);
            assert_eq!(Camera::Fit.scale(graph.size, (360., 240.)), 1.);
        }
    }

    #[test]
    fn camera_fit_floor_and_edge_speed() {
        assert_eq!(edge_speed(px(0.)), px(12.));
        assert_eq!(edge_speed(px(16.)), px(6.));
        assert_eq!(edge_speed(px(50.)), px(0.));
        assert_eq!(Camera::Fit.scale((8000., 200.), (600., 300.)), MIN);
    }

    #[gpui::test]
    fn camera_dispatch_geometry_and_document_boundaries(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        for key in ["alt-1", "alt-2"] {
            cx.simulate_keystrokes(key);
            for (w, h) in [(911., 512.), (1366., 768.), (640., 430.)] {
                cx.simulate_resize(size(px(w), px(h)));
                cx.run_until_parked();
                cx.simulate_keystrokes("f");
                cx.update(|window, c| {
                    let s = studio.read(c);
                    let shell = s.measure_shell(window, 1., "");
                    let (width, height) = shell.graph_viewport();
                    let bounds = s.scroll.bounds();
                    assert_eq!(bounds.size, size(px(width), px(height)));
                    assert_eq!(
                        bounds.origin,
                        point(
                            px(shell.layout.canvas.x as f32),
                            px(shell.layout.canvas.y as f32)
                        )
                    );
                    assert!(matches!(s.camera, Camera::Fit));
                    assert_eq!(s.scroll.offset(), Point::default());
                    assert_eq!(s.scroll.max_offset(), Point::default());
                    for item in s.canvas_controls.borrow().values() {
                        let b = item.bounds.get();
                        assert!(
                            b.left() >= bounds.left()
                                && b.right() <= bounds.right()
                                && b.top() >= bounds.top()
                                && b.bottom() <= bounds.bottom()
                        );
                    }
                });
            }
        }
        cx.simulate_keystrokes("alt-1");
        for _ in 0..18 {
            cx.dispatch_action(ZoomIn);
        }
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(MAX))));
        for _ in 0..18 {
            cx.dispatch_action(ZoomOut);
        }
        cx.simulate_keystrokes("alt-3 f");
        cx.dispatch_action(ZoomIn);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(MIN))));
        cx.dispatch_action(Flowchart);
        cx.simulate_keystrokes("ctrl-k f i t enter");
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Fit));
            let d = s.document.editable().unwrap();
            assert!(!d.is_dirty() && !d.editor().can_undo());
            assert_eq!(d.document(), Draft::sample().document());
            assert_eq!(d.selected, Draft::sample().selected);
        });
    }
}
