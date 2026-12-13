use super::*;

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

fn anchored_offset(
    extent: f32,
    viewport: f32,
    old: f32,
    new: f32,
    scroll: f32,
    anchor: f32,
) -> f32 {
    let margin = ((viewport - extent * old) / 2.).max(0.);
    (anchor - (anchor - scroll - margin) * new / old).clamp((viewport - extent * new).min(0.), 0.)
}

impl Studio {
    pub(super) fn change_zoom(
        &mut self,
        delta: Option<f32>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c) {
            return;
        }
        let Some(d) = self
            .document
            .editable()
            .filter(|d| d.view == View::Flowchart)
        else {
            return;
        };
        let graph = Graph::new(d.root(), d.editor().orientation()).size;
        let bounds = self.scroll.bounds();
        let viewport = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if viewport.0 <= 0. || viewport.1 <= 0. {
            return;
        }
        let old = self.camera.scale(graph, viewport);
        c.stop_active_drag(w);
        if let Some(delta) = delta {
            let new = ((old + delta) * 100.).round().clamp(MIN * 100., MAX * 100.) / 100.;
            let cursor = w.mouse_position();
            let anchor = if bounds.contains(&cursor) {
                cursor
            } else {
                bounds.center()
            } - bounds.origin;
            let scroll = self.scroll.offset();
            self.scroll.set_offset(point(
                px(anchored_offset(
                    graph.0,
                    viewport.0,
                    old,
                    new,
                    scroll.x.into(),
                    anchor.x.into(),
                )),
                px(anchored_offset(
                    graph.1,
                    viewport.1,
                    old,
                    new,
                    scroll.y.into(),
                    anchor.y.into(),
                )),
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
                .child(div().px_1().child(format!("{:.0}%", z * 100.)))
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
    fn camera_bounds_and_pointer_anchor() {
        assert_eq!(anchored_offset(600., 400., 1., 2., -40., 100.), -180.);
        assert_eq!(anchored_offset(300., 400., 1., 2., 0., 200.), -100.);
        assert_eq!(anchored_offset(600., 400., 1., 0.5, -180., 100.), 0.);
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
