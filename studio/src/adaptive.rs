//! GPUI adapter. Keep document state and editor entities outside layout transitions.
use super::*;
use crate::catalog::Msg;
use crate::workbench::{Band, Chrome, FOCUS_DOCK_W, Layout, Mode, Side, State};
use gpui::Size;

pub(super) fn viewport(window: &Window) -> (i32, i32) {
    let size = window_frame::screen_size(window);
    (f32::from(size.width) as i32, f32::from(size.height) as i32)
}

/// The head of a side panel, the button in it, and the room at its edge.
pub(crate) const PANEL_HEAD: f32 = 44.;
pub(crate) const TOGGLE: f32 = 32.;
pub(crate) const TOGGLE_INSET: f32 = 6.;

/// Its button stands in the corner of the work area. Focus has none.
pub(super) fn panel_is_closed(layout: &Layout, side: Side) -> bool {
    let docked = layout.panel(side).mode == Mode::Docked;
    !(layout.focus || docked || layout.drawer == Some(side))
}

pub(super) fn has_closed_panel(layout: &Layout) -> bool {
    [Side::Left, Side::Right]
        .into_iter()
        .any(|side| panel_is_closed(layout, side))
}

impl Panel {
    pub(super) fn side(self) -> Side {
        match self {
            Self::Actions => Side::Left,
            Self::Properties => Side::Right,
        }
    }
}

impl Studio {
    pub(super) fn presentation(&self) -> State {
        let mut state = self.workbench.clone();
        if self.property.is_some() {
            // Force the right dock or drawer without reopening a closed preference.
            state.prefs[Side::Right as usize].open = true;
            state.drawer = Some(Side::Right);
        }
        if self.lower_tab().is_some() && (!state.focus || state.right_dock_in_focus) {
            // Data and Results share the Properties edge. Their content is
            // wider than Properties and must resize the Canvas at every width.
            state = state.with_right_sheet();
        } else if state.focus && state.right_dock_in_focus {
            state = state.with_right_dock(state.pref(Side::Right).size);
        }
        state
    }

    pub(super) fn compact(window: &Window) -> bool {
        matches!(Band::of(viewport(window).0), Band::Single | Band::Compact)
    }

    pub(super) fn show_panel(&self, panel: Panel, window: &Window) -> bool {
        let (w, h) = viewport(window);
        matches!(
            self.presentation().solve_r4(w, h).panel(panel.side()).mode,
            Mode::Docked | Mode::Overlay
        )
    }

    pub(super) fn blocked(&self, cx: &App) -> bool {
        self.subflow_canvas.is_some()
            || self.in_memory.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.library_search.is_composing(cx)
            || self.menu.is_some()
            || self.picker.is_some()
            || self.palette.is_some()
            || self.settings.is_some()
            || self.file_busy
    }

    pub(super) fn toggle_panel(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.leave_inline(window, cx) || self.blocked(cx) {
            return;
        }
        let (w, h) = viewport(window);
        let mut next = self.workbench.clone();
        if panel == Panel::Properties && next.focus {
            if next.right_dock_in_focus && next.drawer.is_none() {
                self.close_lower(window, cx);
                return;
            }
            if self.reveal_open_lower(window, cx) {
                return;
            }
        }
        let compact_properties_dock = w >= 352;
        if panel == Panel::Properties
            && self.document.editable().is_some()
            && (!next.focus || next.drawer.is_some() || w >= FOCUS_DOCK_W)
            && (compact_properties_dock || next.right_dock || self.lower_tab().is_some())
        {
            let open = !self.show_panel(panel, window);
            self.close_lower(window, cx);
            if self.lower_tab().is_some() {
                return;
            }
            self.cancel_resize();
            next = self.workbench.clone();
            if next.focus {
                if next.drawer.is_some() {
                    if w >= 1200 {
                        next.drawer = None;
                        next.right_dock_in_focus = open;
                    } else {
                        next.drawer = open.then_some(Side::Right);
                        next.right_dock_in_focus = false;
                    }
                } else {
                    next.right_dock_in_focus = open;
                }
            } else {
                next.right_dock = open;
                // Only the desktop dock toggle sets the saved preference.
                if !Self::compact(window) && next.pref(Side::Right).open != open {
                    next.prefs[Side::Right as usize].open = open;
                    next.persisted += 1;
                }
            }
            if !next.focus && (open || next.drawer == Some(Side::Right)) {
                next.drawer = None;
            }
        } else {
            self.cancel_resize();
            next = self.workbench.toggle_panel(panel.side(), w, h);
        }
        self.accept_layout(next);
        self.drawer_from = None;
        if panel == Panel::Actions && self.show_panel(panel, window) {
            window.focus(&self.library_search.focus_handle(cx), cx);
        } else if panel == Panel::Properties && self.show_panel(panel, window) {
            self.focus_properties_entry(window, cx);
        } else if self.workbench.focus {
            window.focus(&self.focus_trigger, cx);
        } else {
            window.focus(self.trigger(panel.side(), window), cx);
        }
        cx.notify();
    }

    pub(crate) fn focus_properties_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        let first = match self.document.editable().and_then(Draft::selected_node) {
            _ if self.check_open() => self.check_focus(),
            Some(Node::Action {
                action: Action::Log { .. },
                ..
            }) => &self.message_focus,
            Some(Node::Action {
                action: Action::Catalog(action),
                ..
            }) if action.message_parts().is_some() => &self.message_focus,
            Some(Node::Action { action, .. })
                if self.offers_table_edit(action)
                    || self.offers_text_edit(action)
                    || table_form::holds_script(action)
                    || table_form::holds_formula(action)
                    || table_form::holds_read(action) =>
            {
                &self.edit_all_focus
            }
            Some(Node::Action { action, .. })
                if binding_entry(action).is_some() || action.id() == LOG.id =>
            {
                &self.file_focus[0]
            }
            _ if self.typed_json_property_ready(cx) => &self.typed_json_focus,
            Some(Node::If { .. }) => &self.condition_focus,
            Some(Node::Call { .. }) if self.can_edit_step() => &self.edit_all_focus,
            Some(Node::Call { .. }) => self.trigger(Side::Right, window),
            _ => &self.properties_trigger,
        };
        window.focus(first, cx);
    }

    /// The button of the panel, or the workspace while a small bar has no room
    /// for it: keys go nowhere from a control that is not drawn.
    pub(super) fn trigger(&self, side: Side, window: &Window) -> &FocusHandle {
        let button = self.panel_button(side);
        if button.is_rendered(window) {
            button
        } else {
            &self.focus
        }
    }

    pub(super) fn panel_button(&self, side: Side) -> &FocusHandle {
        if side == Side::Left {
            &self.library_trigger
        } else {
            &self.properties_trigger
        }
    }

    /// A narrow bar drops commands, and another step has other fields. Keys must
    /// keep working when the focused control goes away, so focus moves to the
    /// workspace.
    pub(super) fn keep_keys_alive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What had the keyboard went away, such as the button of a file that is
        // chosen now. The form goes on with its first control.
        if let Some(picker) = &self.picker
            && let Some(form) = &picker.table_form
        {
            let mut held = window.focused(cx).into_iter();
            if !held.any(|focused| focused.is_rendered(window)) {
                let mut stops = form.stops(cx).into_iter();
                let first = stops.find(|stop| stop.is_rendered(window));
                window.focus(first.as_ref().unwrap_or(&picker.cancel), cx);
            }
            return;
        }
        // A smaller window can take the control that had the keyboard during a
        // run. The run goes on, so its keys have to as well.
        if let Some(panel) = &self.in_memory {
            let stops = panel.key_stops().into_iter();
            let mut stops = stops.chain([&self.runtime_run_trigger]);
            let stop = stops.find(|stop| stop.is_rendered(window));
            let held = window
                .focused(cx)
                .is_some_and(|held| held.is_rendered(window));
            if let Some(stop) = stop.filter(|_| !held) {
                window.focus(stop, cx);
                return;
            }
        }
        let bar = [
            &self.search_trigger,
            &self.test_trigger,
            &self.focus_trigger,
        ];
        let gone = window.focused(cx);
        let edges = [&self.library_trigger, &self.properties_trigger];
        if gone.as_ref().is_some_and(|gone| edges.contains(&gone))
            && (self.workbench.focus || self.page_open())
        {
            self.give_keys_to_the_workspace(window, cx);
            return;
        }
        let Some(gone) = gone.filter(|focused| !bar.contains(&focused)) else {
            self.give_keys_to_the_workspace(window, cx);
            return;
        };
        // Many commands give the keyboard to the right control themselves, and
        // need two frames for it because that control has to be drawn first.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |studio, window, cx| {
                if gone.is_focused(window) && !gone.is_rendered(window) {
                    studio.give_keys_to_the_workspace(window, cx);
                }
            });
        });
    }

    fn give_keys_to_the_workspace(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_none()
            && self.palette.is_none()
            && self.settings.is_none()
            && self.menu.is_none()
        {
            let home = self.home_focus().cloned();
            window.focus(home.as_ref().unwrap_or(&self.focus), cx);
        }
    }

    pub(super) fn viewport_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = viewport(window);
        let dimensions_changed = (w, h) != (self.last_width, self.last_height);
        let resize_focus = self.capture_resize_focus(window, cx);
        self.retire_focus_camera_return();
        self.cancel_navigation_for_viewport(dimensions_changed, window, cx);
        cx.stop_active_drag(window);
        self.workbench = self.workbench.on_viewport(self.last_width, w, h);
        self.last_width = w;
        self.last_height = h;
        for panel in [Panel::Actions, Panel::Properties] {
            let group = &self.panel_focus[panel as usize];
            if !self.show_panel(panel, window) && group.contains_focused(window, cx) {
                if self.workbench.focus {
                    window.focus(&self.focus_trigger, cx);
                } else {
                    window.focus(self.trigger(panel.side(), window), cx);
                }
            }
        }
        // Its button went with the panel.
        if self.menu == Some(Menu::Step) && !self.show_panel(Panel::Properties, window) {
            self.menu = None;
            window.focus(self.trigger(Side::Right, window), cx);
        }
        if let Some(settings) = &self.settings {
            settings.reveal_setting_row(window);
        }
        self.reveal_library_focus(window, cx);
        self.reveal_menu_focus(window);
        self.finish_resize_focus(resize_focus, window, cx);
        if dimensions_changed {
            self.reveal_only_compact_library_match(window, cx);
            if self.stepping_shows() {
                camera::after_designer_layout(window, cx, |s, w, _| s.reveal_held_step(w));
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_inline(window, cx) || self.blocked(cx) {
            return;
        }
        if !self.workbench.focus {
            self.begin_focus_camera_return(window, cx);
            self.before_focus_drawer = self.workbench.drawer;
        }
        cx.stop_active_drag(window);
        self.workbench = self.workbench.toggle_focus();
        if !self.workbench.focus {
            self.workbench.drawer = self.before_focus_drawer.take();
        }
        if self.workbench.focus {
            let panel = [Panel::Actions, Panel::Properties]
                .into_iter()
                .find(|p| self.panel_focus[*p as usize].contains_focused(window, cx));
            self.before_focus = window.focused(cx).map(|f| (f, panel));
            window.focus(&self.focus, cx);
        } else if let Some((previous, panel)) = self.before_focus.take() {
            // The original dock may have collapsed during Focus.
            if let Some(panel) = panel
                && !self.show_panel(panel, window)
            {
                window.focus(self.trigger(panel.side(), window), cx);
            } else if panel.is_some()
                || previous.is_rendered(window)
                // Focus hides the panel edges. Their controls, in the corner of
                // the canvas or in the open header, return with the shell.
                || previous == self.library_trigger
                || previous == self.properties_trigger
                || self.dock_stops().contains(&&previous)
            {
                window.focus(&previous, cx);
            } else {
                window.focus(&self.focus, cx);
            }
        }
        if !self.workbench.focus {
            self.finish_focus_camera_return(window, cx);
        }
        cx.notify();
    }

    pub(super) fn dismiss_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drawer = self.workbench.drawer;
        let (mut next, layer) = self.workbench.escape();
        if layer == Some("focus") {
            self.toggle_focus(window, cx);
            return;
        }
        if layer.is_none() && next.right_dock && Self::compact(window) && self.lower_tab().is_none()
        {
            next.right_dock = false;
            self.workbench = next;
            window.focus(self.trigger(Side::Right, window), cx);
            cx.notify();
            return;
        }
        self.workbench = next;
        if let Some(side) = drawer
            && layer == Some("drawer")
        {
            // A step that was opened from its card gives the keys back to it.
            let card = self.drawer_from.take();
            let card = card.filter(|card| side == Side::Right && card.is_rendered(window));
            if self.workbench.focus {
                window.focus(&self.focus_trigger, cx);
            } else if let Some(card) = card {
                window.focus(&card, cx);
            } else {
                window.focus(self.trigger(side, window), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_resize(&mut self) {
        self.workbench.drag = None;
    }

    fn sizing_right_sheet(&self, side: Side) -> bool {
        side == Side::Right && self.lower_tab().is_some()
    }

    fn resize_state(&self, side: Side) -> State {
        if self.sizing_right_sheet(side) {
            self.workbench.with_right_sheet()
        } else if side == Side::Right && self.workbench.right_dock_in_focus {
            self.presentation()
        } else {
            self.workbench.clone()
        }
    }

    fn accept_panel_resize(&mut self, side: Side, mut next: State) {
        if self.sizing_right_sheet(side) {
            self.workbench.keep_right_sheet_resize(next);
        } else {
            if side == Side::Right && self.workbench.right_dock_in_focus {
                // Keep the new width, with the Workspace's visibility intact.
                next.right_dock = self.workbench.right_dock;
                next.prefs[Side::Right as usize].open = self.workbench.pref(Side::Right).open;
                next.drawer = self.workbench.drawer;
            }
            self.accept_layout(next);
        }
    }

    fn separator(&self, side: Side, width: i32, cx: &Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        const HIT: f32 = 9.;
        let gap = crate::workbench::m::GUTTER as f32;
        let sheet = self.sizing_right_sheet(side);
        let (min, max, _) = if sheet {
            self.workbench.with_right_sheet().panel_range(side)
        } else {
            side.range()
        };
        let label = match (side, sheet) {
            (Side::Left, _) => Msg::ResizeActions,
            (_, true) => Msg::Source("Resize right panel", "Đổi độ rộng bảng bên phải"),
            _ => Msg::ResizeProperties,
        };
        let label = self.locale.label(label);
        let help = self.locale.label(Msg::ResizeHelp);
        let active = self.workbench.drag.is_some_and(|d| d.side == side);
        let group = if side == Side::Left {
            "left-splitter"
        } else {
            "right-splitter"
        };
        div()
            .group(group)
            .id(("separator", side as usize))
            .debug_selector(move || group.into())
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(HIT))
            // Centred in the ground between two sheets.
            .when(side == Side::Left, |d| d.right(px(-(gap + HIT) / 2.)))
            .when(side == Side::Right, |d| d.left(px(-(gap + HIT) / 2.)))
            .child(
                div()
                    .absolute()
                    .left(px(HIT / 2. - 1.))
                    .w(px(2.))
                    .top_4()
                    .bottom_4()
                    .rounded_full()
                    .map(|line| {
                        // Quiet when the pointer only passes, clear while it drags.
                        if active {
                            line.bg(rgb(theme.accent))
                        } else {
                            line.group_hover(group, move |s| {
                                s.bg(gpui::rgba((theme.accent << 8) | 0x80))
                            })
                        }
                    }),
            )
            .occlude()
            .cursor_col_resize()
            .track_focus(&self.separators[side as usize])
            .role(Role::Splitter)
            .aria_label(label)
            .aria_description(help)
            .aria_orientation(gpui::Orientation::Vertical)
            .aria_min_numeric_value(min.into())
            .aria_max_numeric_value(max.into())
            .aria_numeric_value(width.into())
            .aria_numeric_value_step(crate::workbench::m::KEY_STEP.into())
            .aria_value(format!("{width} DIP"))
            .focus_visible(move |s| theme.focus_ring(s.bg(rgb(theme.selection))))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let mods = event.keystroke.modifiers;
                if this.blocked(cx)
                    || this.workbench.drag.is_some()
                    || mods.control
                    || mods.alt
                    || mods.platform
                {
                    return;
                }
                let direction = if side == Side::Left { 1 } else { -1 };
                let (w, h) = viewport(window);
                let state = this.resize_state(side);
                let next = match event.keystroke.key.as_str() {
                    "left" => state.key_resize_docked(side, -direction, mods.shift, w, h),
                    "right" => state.key_resize_docked(side, direction, mods.shift, w, h),
                    "home" | "enter" => state.reset_size(side),
                    _ => return,
                };
                this.accept_panel_resize(side, next);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    if this.blocked(cx) {
                        return;
                    }
                    window.focus(&this.separators[side as usize], cx);
                    if event.click_count == 2 {
                        let next = this.resize_state(side).reset_size(side);
                        this.accept_panel_resize(side, next);
                    } else {
                        this.drag_start = event.position.x;
                        let next = if this.sizing_right_sheet(side) {
                            this.workbench.begin_right_sheet_drag(width)
                        } else {
                            this.workbench.begin_drag(side)
                        };
                        this.workbench = next;
                    }
                    cx.notify();
                }),
            )
    }

    // Listen at window capture phase even over occluding children. A root div's
    // hover-tested mouse-up misses releases over the moving separator itself.
    pub(super) fn pointer_events(cx: &Context<Self>) -> impl IntoElement + use<> {
        fn capture<E: gpui::MouseEvent>(
            window: &mut Window,
            listener: impl Fn(&E, &mut Window, &mut App) + 'static,
        ) {
            window.on_mouse_event(move |event, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    listener(event, window, cx);
                }
            });
        }

        let start = cx.listener(Self::pan_start);
        // GPUI starts a drag on threshold crossing, even after button loss,
        // and delivers any mouse-up to on_drop. Guard both sources in capture.
        let pan = cx.listener(|s, e: &gpui::MouseMoveEvent, w, c| {
            if s.step_box_move(e, w, c) {
                return;
            }
            if e.pressed_button != Some(MouseButton::Left) {
                s.cancel_sources(w, c);
            }
            s.pan_move(e, w, c);
        });
        let end = cx.listener(|s, e: &gpui::MouseUpEvent, w, c| {
            if e.button == MouseButton::Left && s.step_box_end(w, c) {
                return;
            }
            s.library_pressed = false;
            if e.button != MouseButton::Left {
                s.cancel_sources(w, c);
            } else if s.reorder.is_some() {
                // Keep the source until the typed bubble-phase handler runs.
                c.defer_in(w, |s, _, _| s.reorder = None);
            }
            s.pan_end(e, w, c);
        });
        let wheel = cx.listener(Self::wheel_zoom);
        let exit = cx.listener(|this, _: &gpui::MouseExitEvent, w, cx| {
            this.cancel_sources(w, cx);
            if this.cancel_navigation() {
                cx.notify();
            }
        });
        let moved = cx.listener(Self::resize_move);
        let released = cx.listener(Self::resize_end);
        let exited = cx.listener(Self::interrupt_resize::<gpui::MouseExitEvent>);
        let pressed = cx.listener(Self::interrupt_resize::<gpui::MouseDownEvent>);
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                capture(window, moved);
                capture(window, released);
                capture(window, exited);
                capture(window, pressed);
                capture(window, start);
                capture(window, pan);
                capture(window, end);
                capture(window, wheel);
                capture(window, exit);
            },
        )
        .absolute()
    }

    fn cancel_sources(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.library_pressed = false;
        self.reorder = None;
        cx.stop_active_drag(w);
    }

    fn interrupt_resize<E>(&mut self, _: &E, _: &mut Window, cx: &mut Context<Self>) {
        if self.workbench.drag.is_some() {
            self.cancel_resize();
            cx.notify();
        }
    }

    fn resize_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.workbench.drag else {
            return;
        };
        if !self.blocked(cx) && event.pressed_button == Some(MouseButton::Left) {
            let delta = f32::from(event.position.x - self.drag_start) as i32;
            let state = self.resize_state(drag.side);
            self.workbench.drag = state
                .drag_to(if drag.side == Side::Left {
                    delta
                } else {
                    -delta
                })
                .drag;
        } else {
            self.cancel_resize();
        }
        cx.notify();
    }

    fn resize_end(
        &mut self,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.workbench.drag {
            let size = window.viewport_size();
            let p = event.position;
            if event.button == MouseButton::Left
                && !self.blocked(cx)
                && p.x >= px(0.)
                && p.y >= px(0.)
                && p.x < size.width
                && p.y < size.height
            {
                let next = self.resize_state(drag.side).end_drag();
                self.accept_panel_resize(drag.side, next);
            } else {
                self.cancel_resize();
            }
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Opens and closes one panel. It stands in the head of the panel, and in the
    /// same corner of the work area while the panel is closed.
    pub(super) fn panel_toggle(
        &self,
        panel: Panel,
        open: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let side = panel.side();
        let (id, icon, keys, hint, show, hide) = if panel == Panel::Actions {
            (
                "toggle-actions",
                if open {
                    Icon::ActionsOpen
                } else {
                    Icon::Actions
                },
                "Control+B",
                "Ctrl+B",
                Msg::Source("Show Actions panel", "Hiện bảng hành động"),
                Msg::Source("Hide Actions panel", "Ẩn bảng hành động"),
            )
        } else {
            (
                "toggle-properties",
                if open {
                    Icon::PropertiesOpen
                } else {
                    Icon::Properties
                },
                "Control+Alt+B",
                "Ctrl+Alt+B",
                Msg::Source("Show right panel", "Hiện bảng bên phải"),
                Msg::Source("Hide right panel", "Ẩn bảng bên phải"),
            )
        };
        let label = self.locale.label(if open { hide } else { show });
        let ink = if open { theme.ink } else { theme.muted };
        button(theme, id)
            .debug_selector(move || id.into())
            .track_focus(self.panel_button(side))
            // The keys that change a step do nothing from here.
            .key_context("ActivateChoice PanelHeader")
            .relative()
            .h(px(TOGGLE))
            .w(px(TOGGLE))
            .flex_none()
            .justify_center()
            .aria_label(label)
            .aria_expanded(open)
            .aria_keyshortcuts(keys)
            .tooltip(commands::tip(theme, &format!("{label} {hint}")))
            .child(icon.glyph(ink))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| s.toggle_panel(panel, w, c)))
            .on_click(cx.listener(move |s, _, w, c| s.toggle_panel(panel, w, c)))
    }

    /// The buttons of the closed panels, each in its corner of the work area.
    pub(super) fn closed_panel_toggles(
        &self,
        layout: &Layout,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        // A run locks the panels, and its list lies in their place. A form
        // takes their room until it closes.
        let form = { self.picker.as_ref() }.is_some_and(|picker| picker.table_form.is_some());
        if self.in_memory.is_some() || form {
            return Vec::new();
        }
        let closed = [Panel::Actions, Panel::Properties].into_iter();
        let closed = closed.filter(|panel| panel_is_closed(layout, panel.side()));
        let toggles = closed.map(|panel| {
            let button = self.panel_toggle(panel, false, theme, cx);
            let ground = layout.side_strip_width(panel.side()) as f32;
            let edge = px(ground + TOGGLE_INSET);
            // At rest only its glyphs, on the ground of the canvas.
            let corner = ui::parts::quiet_group(theme, ("closed-panel", panel as usize))
                .absolute()
                .top(px((PANEL_HEAD - TOGGLE) / 2.))
                .occlude();
            match panel {
                Panel::Actions => corner.left(edge).child(button),
                Panel::Properties => corner
                    .right(edge)
                    .when(self.document.editable().is_some(), |corner| {
                        corner.child(self.dock_tabs(false, theme, cx))
                    })
                    .child(button),
            }
        });
        toggles.collect()
    }

    pub(super) fn panel_view(
        &self,
        panel: Panel,
        layout: &Layout,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let side = panel.side();
        let solved = layout.panel(side);
        let progress = panel == Panel::Properties && self.progress_beside() && !self.run_on_page();
        let content = match (panel, &self.document) {
            (Panel::Actions, _) => self
                .actions_panel(self.document.editable(), theme, cx)
                .into_any_element(),
            // The list of the run lies here, above the locked workbench.
            (Panel::Properties, _) if progress => div().into_any_element(),
            (Panel::Properties, Document::Editable(draft)) if self.check_open() => {
                self.check_panel(draft, theme, cx).into_any_element()
            }
            (Panel::Properties, _) if self.lower_tab().is_some() => self
                .dock_panel_content(solved.size as f32, theme, cx)
                .into_any_element(),
            (Panel::Properties, Document::Editable(draft)) => {
                self.properties_panel(draft, theme, cx).into_any_element()
            }
            (Panel::Properties, Document::ReadOnly { workflow, .. }) => div()
                .size_full()
                .child(self.panel_header(
                    Panel::Properties,
                    self.locale.label(Msg::Properties),
                    theme,
                    cx,
                ))
                .child(div().p_3().child(read_only_message(workflow, self.locale)))
                .into_any_element(),
        };
        div()
            .id(("workbench-panel", panel as usize))
            .when(panel == Panel::Properties, |d| {
                d.debug_selector(|| "right-panel-column".into())
            })
            .track_focus(&self.panel_focus[panel as usize])
            .relative()
            .flex()
            .flex_none()
            .w(px(solved.size as f32))
            // A docked sheet lies on the ground: only a drawer floats.
            .when(solved.mode == Mode::Docked, |d| {
                d.mx(px(layout.gutter as f32))
                    .rounded(px(metrics::CARD_RADIUS))
            })
            // A docked panel stretches with its row. A percentage height cannot
            // resolve above the run view and would end at the panel's content.
            .when(solved.mode == Mode::Overlay, |d| {
                d.absolute()
                    .overflow_hidden()
                    .rounded(px(metrics::DIALOG_RADIUS))
                    .top(px(8.))
                    .bottom(px(8.))
                    .shadow_lg()
                    .occlude()
                    .when(panel == Panel::Actions, |d| d.left(px(8.)))
                    .when(panel == Panel::Properties, |d| d.right(px(8.)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when(!progress, |d| {
                        d.bg(rgb(theme.workspace)).rounded(px(metrics::CARD_RADIUS))
                    })
                    .child(content),
            )
            .when(solved.mode == Mode::Docked, |d| {
                d.child(self.separator(side, solved.size, cx))
            })
    }
}

pub(super) const FAMILY: &str = crate::style::FAMILY;

#[derive(Clone)]
pub(super) struct Shell {
    pub layout: Layout,
    /// What an open form takes of the canvas, at its right.
    pub beside: i32,
    pub detail: shell_bar::Detail,
    /// Search stays on the bar in all but the smallest windows.
    pub search: bool,
    /// The views stand in the middle of the bar.
    pub centred: bool,
    /// Room for the state of the file on the narrowest bar.
    pub state: shell_bar::StateRoom,
    pub font: f32,
    pub line: f32,
    pub caption: f32,
    /// The one place that Save, Saved and their like share.
    pub save_slot: f32,
    /// What the window buttons take at the right end of the bar.
    pub bar_end: f32,
    /// The widest zoom percentage in the text of the canvas buttons.
    pub percent: f32,
    /// The names of the tabs in the head of the right panel.
    pub tab_names: [f32; 3],
    pub menu_width: f32,
    pub menu_max_size: Size<Pixels>,
}

impl Shell {
    /// The height of one control on the bar and over the Canvas.
    pub(super) fn control(&self) -> f32 {
        metrics::BUTTON.max(self.line + 4.)
    }
}

impl Studio {
    pub(super) fn measure_shell(&self, window: &Window, scale: f32) -> Shell {
        self.measure_shell_in_aperture(window, scale, viewport(window))
    }

    /// The same native shell solver for a bounded workbench aperture, not a
    /// second layout source. Normal Studio still measures the actual window.
    pub(super) fn measure_shell_in_aperture(
        &self,
        window: &Window,
        scale: f32,
        (w, h): (i32, i32),
    ) -> Shell {
        let scale = scale.clamp(1., 2.25);
        // The panels and the Canvas share what the notices leave.
        let above = self.disk_conflict_height(scale) as i32;
        let h = h - above - self.recheck_height.get().ceil() as i32;
        let font = metrics::BODY * scale;
        let caption = metrics::CAPTION * scale;
        let shape_with_weight = |text: &str, size: f32, weight| {
            let run = gpui::TextRun {
                len: text.len(),
                font: gpui::Font {
                    weight,
                    ..gpui::font(FAMILY)
                },
                color: rgb(0).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                window
                    .text_system()
                    .shape_line(text.to_owned().into(), px(size), &[run], None);
            (
                f32::from(line.width).ceil(),
                f32::from(line.ascent).abs() + f32::from(line.descent).abs(),
            )
        };
        let shape = |text, size| shape_with_weight(text, size, FontWeight::NORMAL);
        use palette::Command::*;
        let commands = [Undo, Flowchart, Steps].map(|cmd| shape(cmd.label(self.locale), font));
        let menu_width = [
            New,
            Open,
            Save,
            SaveAs,
            Manager,
            Templates,
            Actions,
            Inspector,
            Focus,
            Variables,
            Appearance,
            ExecutionSettings,
            Vertical,
            Horizontal,
            Fit,
            Earlier,
            Later,
            Delete,
            Undo,
        ]
        .into_iter()
        .map(|cmd| shape(cmd.label(self.locale), font).0 + shape(cmd.shortcut(), caption).0 + 76.)
        .fold(232., f32::max);
        let line = commands
            .iter()
            .map(|(_, height)| *height)
            .fold(18. * scale, f32::max)
            .ceil();
        let chrome = Chrome {
            tabs: metrics::BAR.max(line + 16.).ceil() as i32,
            toolbar: 0,
            subflow: 0,
            // The ground below the sheets.
            status: crate::workbench::m::GUTTER,
        };
        let strong = |text| shape_with_weight(text, font, FontWeight::SEMIBOLD).0;
        let views = strong(Flowchart.label(self.locale)) + strong(Steps.label(self.locale));
        let save = [shell_bar::SAVE, shell_bar::SAVED]
            .into_iter()
            .map(|label| shape(self.locale.label(label), font).0)
            .fold(0., f32::max)
            + metrics::GLYPH
            + 6.;
        let bar_end = self.bar_end(window);
        let captions = shell_bar::Captions {
            views,
            check: shape(self.locale.label(shell_bar::CHECK), font).0,
            save,
            trouble: self.file_trouble().map(|words| {
                let saves = self.document.editable().is_some();
                (shape(words, caption).0, saves)
            }),
            exit: self.workbench.focus.then(|| {
                shape(
                    self.locale
                        .label(Msg::Source("Exit Focus", "Thoát tập trung")),
                    font,
                )
                .0
            }),
        };
        let widths = shell_bar::BarWidths::measure(captions, bar_end);
        // Beside an open form the canvas has all the room that is left, so the
        // step that is edited stays in sight.
        let form = self.beside_table_form(window);
        let mut state = self.presentation();
        if form.is_some() {
            state.prefs.iter_mut().for_each(|panel| panel.open = false);
            state.drawer = None;
        }
        let mut layout = state.solve_r4_measured(
            w,
            h,
            chrome,
            widths.full.ceil() as i32,
            widths.views.ceil() as i32,
        );
        layout.canvas.y += above;
        let end = layout.canvas.x + layout.canvas.w;
        let beside = form.map_or(0, |start| (end - start).max(0));
        layout.canvas.w -= beside;
        self.bar_height.set(chrome.tabs as f32);
        Shell {
            layout,
            beside,
            detail: widths.detail(w as f32),
            centred: w as f32 >= widths.centre.max(widths.full),
            search: shell_bar::has_search(w as f32 - bar_end, self.workbench.focus),
            state: shell_bar::state_room(w as f32 - bar_end, captions),
            font,
            line,
            caption,
            save_slot: shell_bar::save_slot(save),
            bar_end,
            percent: shape("200%", font).0,
            tab_names: lower_panel::NAMES
                .map(|name| shape_with_weight(self.locale.label(name), font, FontWeight::MEDIUM).0),
            menu_width,
            menu_max_size: commands::placement::menu_size(w, h),
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "focus_shell_test.rs"]
mod focus_shell_test;

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_catalog::{SYSTEM_CONFIRM_AUTHORING_VERSION, SYSTEM_CONFIRM_ID};

    fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        resize(cx, 1366);
        (studio, cx)
    }

    fn resize(cx: &mut VisualTestContext, width: i32) {
        cx.simulate_resize(size(px(width as f32), px(512.)));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn adaptive_library_moves_between_enabled_rows_and_returns_to_trigger(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        studio.update(cx, |s, c| {
            s.library_show_all = true;
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
        cx.simulate_keystrokes("down down");
        cx.update(|w, c| {
            assert!(studio.read(c).library_rows[&(crate::catalog::BUSINESS_ID, 1)].is_focused(w));
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            assert!(
                studio.read(c).library_rows[&(crate::catalog::ENVIRONMENT_ID, 1)].is_focused(w)
            );
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            assert!(studio.read(c).library_rows[&(crate::catalog::NOTIFY_ID, 1)].is_focused(w));
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.library_rows[&(SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION)]
                    .is_focused(w)
            );
        });
        let request = (
            crate::catalog::SYSTEM_REQUEST_INPUT_ID,
            crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
        );
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&request];
            assert!(row.is_rendered(w) && row.is_focused(w), "Request Input v2");
        });
        let wait = (
            lensweft_catalog::SYSTEM_WAIT_ID,
            lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
        );
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&wait];
            assert!(row.is_rendered(w) && row.is_focused(w), "System Wait v2");
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&(crate::catalog::SYSTEM_SESSION_ID, 1)];
            assert!(row.is_rendered(w) && row.is_focused(w), "System Session");
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&(crate::catalog::SYSTEM_CHOOSE_FILE_ID, 1)];
            assert!(row.is_rendered(w) && row.is_focused(w), "Choose File");
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&(crate::catalog::SYSTEM_CHOOSE_FOLDER_ID, 1)];
            assert!(row.is_rendered(w) && row.is_focused(w), "Choose Folder");
        });
        let browser_rows = [
            crate::catalog::BROWSER_LAUNCH_ID,
            crate::catalog::BROWSER_WAIT_ID,
            crate::catalog::BROWSER_GET_TEXT_ID,
            crate::catalog::BROWSER_EXTRACT_TABLE_ID,
            crate::catalog::BROWSER_CLOSE_ID,
            crate::catalog::BROWSER_NAVIGATE_ID,
        ];
        for id in browser_rows {
            cx.simulate_keystrokes("down");
            cx.update(|w, c| {
                let row = &studio.read(c).library_rows[&(id, 1)];
                assert!(row.is_rendered(w) && row.is_focused(w), "focus: {id}@1");
            });
        }
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_rows[&("file.checksum", 1)].is_focused(w));
        });
        #[cfg(debug_assertions)]
        {
            let row = cx.debug_bounds("library-file.checksum").unwrap();
            let list = studio.read_with(cx, |s, _| s.library_scroll.bounds());
            assert!(
                row.top() >= list.top() && row.bottom() <= list.bottom(),
                "{row:?} outside {list:?}"
            );
        }
        cx.simulate_keystrokes("enter escape");
        cx.update(|w, c| assert!(studio.read(c).library_rows[&("file.checksum", 1)].is_focused(w)));
        for (id, version) in browser_rows.into_iter().rev().map(|id| (id, 1)).chain([
            (crate::catalog::SYSTEM_CHOOSE_FOLDER_ID, 1),
            (crate::catalog::SYSTEM_CHOOSE_FILE_ID, 1),
            (crate::catalog::SYSTEM_SESSION_ID, 1),
            wait,
            request,
            (SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION),
            (crate::catalog::NOTIFY_ID, 1),
            (crate::catalog::ENVIRONMENT_ID, 1),
            (crate::catalog::BUSINESS_ID, 1),
            ("system.log", 1),
        ]) {
            cx.simulate_keystrokes("up");
            cx.update(|w, c| {
                assert!(
                    studio.read(c).library_rows[&(id, version)].is_focused(w),
                    "focus: {id}@{version}"
                );
            });
        }
        cx.simulate_keystrokes("enter");
        assert!(studio.read_with(cx, |s, _| matches!(
            s.picker.as_ref().unwrap().phase,
            Phase::Configure(..)
        )));
        resize(cx, 640);
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| assert!(studio.read(c).trigger(Side::Left, w).is_focused(w)));
        cx.simulate_keystrokes("enter");
        for (id, version) in [
            (crate::catalog::CLIPBOARD_WRITE_ID, 1),
            (crate::catalog::CLIPBOARD_READ_ID, 1),
            ("control.continue", 1),
            ("control.break", 1),
            ("control.stop", 1),
            (crate::catalog::TRY_ID, 1),
            (crate::catalog::LOOP_ID, 1),
            (crate::catalog::IF_ID, 1),
            (crate::catalog::EXTRACT_JSON_ID, 2),
            (crate::catalog::EXTRACT_JSON_ID, 1),
            ("data.parse_json", 1),
            ("data.lookup", 1),
            ("data.map_columns", 1),
            (
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_TABLE_VERSION,
            ),
            (
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_GET_VERSION,
            ),
            ("data.join", lensweft_catalog::COMPARE_VERSION),
            lensweft_editor::script::PYTHON_STEP,
            (
                lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
                lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION,
            ),
            ("list.reverse", 1),
            ("list.slice", 1),
            ("list.contains", 1),
            ("list.get", 1),
            ("list.length", 1),
            ("number.clamp", 1),
            ("number.negate", 1),
            ("number.max", 1),
            ("number.min", 1),
            ("number.abs", 1),
            ("number.remainder", 1),
            ("number.subtract", 1),
            ("number.multiply", 1),
            ("number.divide", 1),
            ("number.compare", 1),
            ("number.add", 1),
            ("boolean.or", 1),
            ("boolean.not", 1),
            ("boolean.and", 1),
            (crate::catalog::SET_VARIABLE_ID, 3),
            (crate::catalog::SET_VARIABLE_ID, 2),
            (crate::catalog::SET_VARIABLE_ID, 1),
            ("date.components", 1),
            ("date.weekday", 1),
            ("date.compare", 1),
            (lensweft_catalog::DATE_NOW_ID, 2),
            ("date.difference", 1),
            ("text.count", 1),
            ("text.pad", 1),
            ("text.repeat", 1),
            ("text.index_of", 1),
            ("text.substring", 1),
            ("text.join", 1),
            ("text.compare", 1),
            ("text.length", 1),
            ("text.case", 1),
            (crate::catalog::REGEX_ID, 1),
            (crate::catalog::FORMAT_ID, 1),
            (crate::catalog::FORMAT_ID, 2),
            (crate::catalog::DATE_FORMAT_ID, 1),
            ("date.parse", 1),
            ("date.boundary", 1),
            (crate::catalog::DATE_ADD_ID, 1),
            ("text.trim", 1),
            ("text.split", 1),
            ("text.sanitize_filename", 1),
            ("text.replace", 1),
            (crate::catalog::PDF_MERGE_ID, 1),
            (crate::catalog::PDF_SPLIT_ID, 1),
            (crate::catalog::PDF_EXTRACT_ID, 1),
            (crate::catalog::EXCEL_SESSION_CLOSE_ID, 1),
            (crate::catalog::EXCEL_SESSION_READ_RANGE_ID, 1),
            (crate::catalog::EXCEL_SESSION_CREATE_ID, 1),
            (crate::catalog::EXCEL_READ_FILE_ID, 1),
            (crate::catalog::EXCEL_CREATE_FILE_ID, 1),
            (crate::catalog::CSV_WRITE_ID, 1),
            ("csv.read", 1),
            (crate::catalog::FILE_UNZIP_ID, 1),
            (crate::catalog::FILE_LIST_ID, 1),
            (crate::catalog::FILE_MKDIR_ID, 1),
            (crate::catalog::FILE_MOVE_ID, 1),
            (crate::catalog::FILE_COPY_ID, 1),
        ] {
            cx.simulate_keystrokes("up");
            cx.update(|w, c| {
                assert!(
                    studio.read(c).library_rows[&(id, version)].is_focused(w),
                    "focus: {id}@{version}"
                )
            });
        }
        cx.simulate_keystrokes("escape escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.trigger(Side::Left, w).is_focused(w) && s.workbench.drawer.is_none());
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
    }

    #[cfg(debug_assertions)]
    fn compact_library_focus(cx: &mut TestAppContext, locale: Locale, comfortable: bool) {
        let (studio, cx) = setup(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(911.), px(512.)));
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.comfortable = comfortable;
            s.library_show_all = true;
            s.dark = comfortable;
            w.focus(s.trigger(Side::Left, w), c);
            c.notify();
            s.document.editable().unwrap().workflow_bytes()
        });
        cx.simulate_keystrokes("enter");
        let check_versioned = |cx: &mut VisualTestContext, id, version, selector| {
            cx.run_until_parked();
            let bounds = cx.debug_bounds(selector).unwrap();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.library_rows[&(id, version)].is_focused(w),
                    "compact Library focus: {id}@{version}"
                );
                let viewport = s.library_scroll.bounds();
                assert!(
                    bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom(),
                    "{id} at {bounds:?} outside {viewport:?}"
                );
                let entry = s
                    .library_results(c)
                    .into_iter()
                    .find(|e| (e.id, e.version) == (id, version))
                    .unwrap();
                let place = match id {
                    "control.break" | "control.continue" => {
                        assert!(s.library_goes.is_none());
                        locale.label(library::CHOOSE_LOOP).to_owned()
                    }
                    _ => s.library_place(s.document.editable().unwrap()),
                };
                let name = format!("{}. {place}", locale.label(entry.title));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["role"] == "Button" && node["aria"]["label"] == name
                    }),
                    "accessible action: {name}"
                );
            });
        };
        let check = |cx: &mut VisualTestContext, id, selector| check_versioned(cx, id, 1, selector);
        let check_confirm = |cx: &mut VisualTestContext| {
            check_versioned(
                cx,
                SYSTEM_CONFIRM_ID,
                SYSTEM_CONFIRM_AUTHORING_VERSION,
                "library-system.confirm",
            );
        };
        let check_wait = |cx: &mut VisualTestContext| {
            check_versioned(
                cx,
                lensweft_catalog::SYSTEM_WAIT_ID,
                lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
                "library-system.wait",
            );
        };
        let check_request = |cx: &mut VisualTestContext| {
            check_versioned(
                cx,
                crate::catalog::SYSTEM_REQUEST_INPUT_ID,
                crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
                "library-system.request_input",
            );
        };
        // Over the filter button into the list. Tab skips headings and
        // view-only entries even though they occupy scroll slots.
        cx.simulate_keystrokes("tab tab tab");
        check(
            cx,
            crate::catalog::BUSINESS_ID,
            "library-queue.raise_business",
        );
        cx.simulate_keystrokes("tab");
        check(
            cx,
            crate::catalog::ENVIRONMENT_ID,
            "library-system.environment",
        );
        cx.simulate_keystrokes("tab");
        check(cx, crate::catalog::NOTIFY_ID, "library-system.notify");
        cx.simulate_keystrokes("tab");
        check_confirm(cx);
        cx.simulate_keystrokes("tab");
        check_request(cx);
        cx.simulate_keystrokes("tab");
        check_wait(cx);
        cx.simulate_keystrokes("tab");
        check(
            cx,
            crate::catalog::SYSTEM_SESSION_ID,
            "library-system.session",
        );
        cx.simulate_keystrokes("tab");
        check(
            cx,
            crate::catalog::SYSTEM_CHOOSE_FILE_ID,
            "library-system.choose_file",
        );
        cx.simulate_keystrokes("tab");
        check(
            cx,
            crate::catalog::SYSTEM_CHOOSE_FOLDER_ID,
            "library-system.choose_folder",
        );
        let browser_rows = [
            (crate::catalog::BROWSER_LAUNCH_ID, "library-browser.launch"),
            (crate::catalog::BROWSER_WAIT_ID, "library-browser.wait"),
            (
                crate::catalog::BROWSER_GET_TEXT_ID,
                "library-browser.get_text",
            ),
            (
                crate::catalog::BROWSER_EXTRACT_TABLE_ID,
                "library-browser.extract_table",
            ),
            (crate::catalog::BROWSER_CLOSE_ID, "library-browser.close"),
            (
                crate::catalog::BROWSER_NAVIGATE_ID,
                "library-browser.navigate",
            ),
        ];
        for (id, selector) in browser_rows {
            cx.simulate_keystrokes("tab");
            check(cx, id, selector);
        }
        cx.simulate_keystrokes("tab");
        check(cx, "file.checksum", "library-file.checksum");
        for (id, selector) in browser_rows.into_iter().rev() {
            cx.simulate_keystrokes("shift-tab");
            check(cx, id, selector);
        }
        cx.simulate_keystrokes("shift-tab");
        check(
            cx,
            crate::catalog::SYSTEM_CHOOSE_FOLDER_ID,
            "library-system.choose_folder",
        );
        cx.simulate_keystrokes("shift-tab");
        check(
            cx,
            crate::catalog::SYSTEM_CHOOSE_FILE_ID,
            "library-system.choose_file",
        );
        cx.simulate_keystrokes("shift-tab");
        check(
            cx,
            crate::catalog::SYSTEM_SESSION_ID,
            "library-system.session",
        );
        cx.simulate_keystrokes("shift-tab");
        check_wait(cx);
        cx.simulate_keystrokes("shift-tab");
        check_request(cx);
        cx.simulate_keystrokes("shift-tab");
        check_confirm(cx);
        cx.simulate_keystrokes("shift-tab");
        check(cx, crate::catalog::NOTIFY_ID, "library-system.notify");
        cx.simulate_keystrokes("shift-tab");
        check(
            cx,
            crate::catalog::ENVIRONMENT_ID,
            "library-system.environment",
        );
        cx.simulate_keystrokes("shift-tab");
        check(
            cx,
            crate::catalog::BUSINESS_ID,
            "library-queue.raise_business",
        );
        cx.simulate_keystrokes("shift-tab");
        check(cx, "system.log", "library-system.log");
        // Up from search reaches both Clipboard rows, then the existing Data and Text rows.
        cx.simulate_keystrokes("shift-tab shift-tab up");
        check(
            cx,
            crate::catalog::CLIPBOARD_WRITE_ID,
            "library-clipboard.write",
        );
        cx.simulate_keystrokes("up");
        check(
            cx,
            crate::catalog::CLIPBOARD_READ_ID,
            "library-clipboard.read",
        );
        for (id, selector) in [
            ("control.continue", "library-control.continue"),
            ("control.break", "library-control.break"),
            ("control.stop", "library-control.stop"),
            (crate::catalog::TRY_ID, "library-control.try"),
            (crate::catalog::LOOP_ID, "library-control.for_each"),
            (crate::catalog::IF_ID, "library-control.if"),
        ] {
            cx.simulate_keystrokes("up");
            check(cx, id, selector);
            if matches!(id, "control.break" | "control.continue") {
                let add = if id == "control.break" {
                    "library-add-control.break"
                } else {
                    "library-add-control.continue"
                };
                assert!(cx.debug_bounds(add).is_none());
                cx.simulate_keystrokes("enter");
                check(cx, id, selector);
                studio.read_with(cx, |s, _| {
                    assert!(s.picker.is_none());
                    assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
                });
            }
        }
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            crate::catalog::EXTRACT_JSON_ID,
            2,
            "library-data.extract_json@2",
        );
        cx.simulate_keystrokes("up");
        check(
            cx,
            crate::catalog::EXTRACT_JSON_ID,
            "library-data.extract_json",
        );
        cx.simulate_keystrokes("up");
        check(cx, "data.parse_json", "library-data.parse_json");
        cx.simulate_keystrokes("up");
        check(cx, "data.lookup", "library-data.lookup");
        cx.simulate_keystrokes("up");
        check(cx, "data.map_columns", "library-data.map_columns");
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_TABLE_VERSION,
            "library-http.request@3",
        );
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_GET_VERSION,
            "library-http.request",
        );
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            "data.join",
            lensweft_catalog::COMPARE_VERSION,
            "library-data.join",
        );
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            lensweft_catalog::SCRIPT_PYTHON_ID,
            lensweft_catalog::SCRIPT_PYTHON_AUTHORING_VERSION,
            "library-script.python",
        );
        cx.simulate_keystrokes("up");
        check_versioned(
            cx,
            lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
            lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION,
            "library-script.javascript",
        );
        for (id, selector) in [
            ("list.reverse", "library-list.reverse"),
            ("list.slice", "library-list.slice"),
            ("list.contains", "library-list.contains"),
            ("list.get", "library-list.get"),
            ("list.length", "library-list.length"),
            ("number.clamp", "library-number.clamp"),
            ("number.negate", "library-number.negate"),
            ("number.max", "library-number.max"),
            ("number.min", "library-number.min"),
            ("number.abs", "library-number.abs"),
            ("number.remainder", "library-number.remainder"),
            ("number.subtract", "library-number.subtract"),
            ("number.multiply", "library-number.multiply"),
            ("number.divide", "library-number.divide"),
            ("number.compare", "library-number.compare"),
            ("number.add", "library-number.add"),
            ("boolean.or", "library-boolean.or"),
            ("boolean.not", "library-boolean.not"),
            ("boolean.and", "library-boolean.and"),
        ] {
            cx.simulate_keystrokes("up");
            check(cx, id, selector);
        }
        cx.simulate_keystrokes("up");
        check_versioned(cx, crate::catalog::SET_VARIABLE_ID, 3, "library-var.set@3");
        cx.simulate_keystrokes("up");
        check_versioned(cx, crate::catalog::SET_VARIABLE_ID, 2, "library-var.set@2");
        cx.simulate_keystrokes("up");
        check(cx, crate::catalog::SET_VARIABLE_ID, "library-var.set");
        for (id, selector) in [
            ("date.components", "library-date.components"),
            ("date.weekday", "library-date.weekday"),
            ("date.compare", "library-date.compare"),
        ] {
            cx.simulate_keystrokes("up");
            check(cx, id, selector);
        }
        cx.simulate_keystrokes("up");
        check_versioned(cx, lensweft_catalog::DATE_NOW_ID, 2, "library-date.now");
        for (id, selector) in [
            ("date.difference", "library-date.difference"),
            ("text.count", "library-text.count"),
            ("text.pad", "library-text.pad"),
            ("text.repeat", "library-text.repeat"),
            ("text.index_of", "library-text.index_of"),
            ("text.substring", "library-text.substring"),
            ("text.join", "library-text.join"),
            ("text.compare", "library-text.compare"),
            ("text.length", "library-text.length"),
            ("text.case", "library-text.case"),
        ] {
            cx.simulate_keystrokes("up");
            check(cx, id, selector);
        }
        cx.simulate_keystrokes("up");
        check(cx, crate::catalog::REGEX_ID, "library-text.regex");
        cx.simulate_keystrokes("up");
        check(cx, crate::catalog::FORMAT_ID, "library-text.format");
        cx.simulate_keystrokes("up");
        check_versioned(cx, crate::catalog::FORMAT_ID, 2, "library-text.format");
        cx.simulate_keystrokes("up");
        check(cx, crate::catalog::DATE_FORMAT_ID, "library-date.format");
        cx.simulate_keystrokes("up");
        check(cx, "date.parse", "library-date.parse");
        cx.simulate_keystrokes("up");
        check(cx, "date.boundary", "library-date.boundary");
        cx.simulate_keystrokes("enter");
        assert!(studio.read_with(cx, |s, _| matches!(
            s.picker.as_ref().unwrap().phase,
            Phase::Bindings(..)
        )));
        assert!(cx.debug_bounds("date-boundary-choice").is_some());
        cx.simulate_keystrokes("escape");
        check(cx, "date.boundary", "library-date.boundary");
        cx.simulate_keystrokes("up");
        check(cx, crate::catalog::DATE_ADD_ID, "library-date.add");
        cx.simulate_keystrokes("up");
        check(cx, "text.trim", "library-text.trim");
        cx.simulate_resize(size(px(800.), px(460.)));
        check(cx, "text.trim", "library-text.trim");
        cx.simulate_keystrokes("enter");
        assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
        cx.simulate_keystrokes("escape");
        check(cx, "text.trim", "library-text.trim");
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| assert!(studio.read(c).library_search.focus_handle(c).is_focused(w)));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.trigger(Side::Left, w).is_focused(w) && s.workbench.drawer.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn compact_library_keyboard_focus_en(cx: &mut TestAppContext) {
        compact_library_focus(cx, Locale::En, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn compact_library_keyboard_focus_vi(cx: &mut TestAppContext) {
        compact_library_focus(cx, Locale::Vi, true);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn adaptive_binding_dialog_fits_and_restores_field(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
        // Checksum cannot run yet, so the list shows it only on request.
        studio.update(cx, |s, _| s.library_show_all = true);
        // Select the actual Checksum row, not the fifth insertable action.
        cx.simulate_input("file.checksum");
        cx.run_until_parked();
        studio.read_with(cx, |s, c| {
            let rows = s.library_results(c);
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].id, rows[0].version), ("file.checksum", 1));
            assert!(rows[0].can_insert());
        });
        cx.simulate_keystrokes("down");
        cx.update(|w, c| {
            let row = &studio.read(c).library_rows[&("file.checksum", 1)];
            assert!(row.is_focused(w) && row.is_rendered(w));
        });
        cx.simulate_keystrokes("enter");
        assert!(studio.read_with(cx, |s, _| matches!(
            &s.picker.as_ref().unwrap().phase,
            Phase::Bindings(form) if !form.editing()
        )));
        cx.simulate_keystrokes("x tab tab space tab tab enter");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(matches!(
                draft.selected_node(),
                Some(Node::Action { action, .. })
                    if (action.id(), action.version()) == ("file.checksum", 1)
            ));
            assert_eq!(draft.editor().undo_depth(), 1);
        });
        for (locale, comfortable) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.comfortable = comfortable;
                s.workbench.prefs[Side::Right as usize].size = 260;
                c.notify();
            });
            resize(cx, 1366);
            let scroll = cx.debug_bounds("properties-scroll").unwrap();
            let field = cx.debug_bounds("file-edit-0").unwrap();
            assert!(field.left() >= scroll.left() && field.right() <= scroll.right());
            cx.simulate_click(field.center(), Default::default());
            cx.simulate_keystrokes("ctrl-a z");
            cx.simulate_resize(size(px(352.), px(320.)));
            cx.run_until_parked();
            let dialog = cx.debug_bounds("insert-picker").unwrap();
            assert!(
                dialog.left() >= px(0.)
                    && dialog.right() <= px(352.)
                    && dialog.top() >= px(0.)
                    && dialog.bottom() <= px(320.),
                "{dialog:?}"
            );
            for name in ["cancel-insert", "commit-insert"] {
                let control = cx.debug_bounds(name).unwrap();
                assert!(
                    control.left() >= dialog.left()
                        && control.right() <= dialog.right()
                        && control.bottom() <= dialog.bottom(),
                    "{control:?}"
                );
            }
            resize(cx, 1366);
            cx.simulate_keystrokes("escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.file_focus[0].is_focused(w));
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
            });
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    fn mount_condition_designer<'a>(
        app: &'a mut TestAppContext,
        locale: Locale,
        width: f32,
        height: f32,
        view: &str,
    ) -> (Entity<Studio>, &'a mut VisualTestContext) {
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let fixture = include_bytes!("../samples/route-request.lwflow");
        let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
            lensweft_editor::workflow::decode(fixture).unwrap()
        else {
            panic!("SETUP: actual editable condition workflow");
        };
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Condition fixture",
                w,
                c,
            );
            w.activate_window();
        });
        draw_condition_designer(test);
        test.simulate_keystrokes(&format!("{view} home"));
        draw_condition_designer(test);
        (studio, test)
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    fn draw_condition_designer(test: &mut VisualTestContext) {
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn panel_buttons_stand_with_their_panel_and_keep_their_place(app: &mut TestAppContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) = mount_condition_designer(app, locale, 1440., 900., "alt-1");
            let click = |test: &mut VisualTestContext, name: &'static str| {
                let b = test
                    .debug_bounds(name)
                    .expect("actual mounted panel control");
                assert!(b.size.width >= px(24.) && b.size.height >= px(24.));
                test.simulate_click(b.center(), gpui::Modifiers::default());
                draw_condition_designer(test);
            };
            let before = studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    s.workbench.prefs,
                )
            });
            let initial = studio.read_with(test, |s, _| s.scroll.bounds().size.width);
            let places = ["toggle-actions", "toggle-properties"];
            let at = places.map(|name| test.debug_bounds(name).unwrap());
            let bar = test.debug_bounds("studio-document-titlebar").unwrap();
            // Each in the head of its own panel, at the outer edge.
            let canvas = studio.read_with(test, |s, _| s.scroll.bounds());
            assert!(at.iter().all(|one| one.top() >= bar.bottom()));
            assert!(at[0].right() <= canvas.left() && at[1].left() >= canvas.right());
            assert!(test.debug_bounds("r4-properties-selected-dot").is_none());
            click(test, "toggle-actions");
            click(test, "toggle-properties");
            // The buttons stay where they are, so a second press undoes the first,
            // and the canvas has all the room.
            assert_eq!(places.map(|name| test.debug_bounds(name).unwrap()), at);
            let canvas = studio.read_with(test, |s, _| s.scroll.bounds());
            assert!(at.iter().all(|one| canvas.contains(&one.center())));
            let chosen = studio.read_with(test, |s, _| {
                s.document.editable().unwrap().selected.is_some()
            });
            let dot = test.debug_bounds("r4-properties-selected-dot");
            assert_eq!(dot.is_some(), chosen);
            let tab = test.debug_bounds("right-properties-tab").unwrap();
            assert!(dot.is_none_or(|dot| tab.contains(&dot.center())));
            assert!(
                studio.read_with(test, |s, _| s.scroll.bounds().size.width) > initial + px(400.)
            );
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let names = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter_map(|n| n["aria"]["label"].as_str())
                    .collect::<Vec<_>>();
                let expected = if locale == Locale::En {
                    ["Show Actions panel", "Show right panel"]
                } else {
                    ["Hiện bảng hành động", "Hiện bảng bên phải"]
                };
                for name in expected {
                    assert!(names.contains(&name));
                }
            });
            // Focus takes the icons away and gives the keyboard back to them.
            for at in 0..3 {
                test.update(|w, c| w.focus(&studio.read(c).dock_stops()[at].clone(), c));
                draw_condition_designer(test);
                test.simulate_keystrokes("ctrl-alt-f");
                draw_condition_designer(test);
                assert!(test.debug_bounds("closed-panel-tabs").is_none());
                test.simulate_keystrokes("ctrl-alt-f");
                draw_condition_designer(test);
                test.update(|w, c| assert!(studio.read(c).dock_stops()[at].is_focused(w), "{at}"));
            }
            click(test, "toggle-properties");
            click(test, "toggle-actions");
            studio.read_with(test, |s, _| assert_eq!(s.workbench.prefs, before.2));
            test.simulate_resize(size(px(640.), px(480.)));
            draw_condition_designer(test);
            assert!(test.debug_bounds("right-panel-tabs").is_some());
            studio.read_with(test, |s, _| assert!(s.workbench.drawer.is_none()));
            // The R4 title-bar command (same exact existing Focus command)
            // owns one toggle; do not create a second Focus control here.
            test.simulate_keystrokes("ctrl-alt-f");
            draw_condition_designer(test);
            assert!(test.debug_bounds("toggle-actions").is_none());
            studio.read_with(test, |s, _| {
                assert!(s.workbench.focus && s.workbench.drawer.is_none())
            });
            test.simulate_keystrokes("ctrl-alt-f");
            draw_condition_designer(test);
            studio.read_with(test, |s, _| {
                assert!(!s.workbench.focus);
                assert!(s.workbench.drawer.is_none());
                assert_eq!(s.workbench.prefs, before.2);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (d.portable_test_wire().unwrap(), d.editor().history_state()),
                    (before.0, before.1)
                );
            });
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn right_dock_tabs_keep_the_workflow_and_camera_live(app: &mut TestAppContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let settle_dock = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.simulate_next_frame(c);
                    w.draw(c).clear(c);
                });
            }
        };
        for (locale, width, height) in [(Locale::En, 1440., 900.), (Locale::Vi, 640., 480.)] {
            let (studio, test) = mount_condition_designer(app, locale, width, height, "alt-1");
            let click = |test: &mut VisualTestContext, selector| {
                let bounds = test
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{selector}"));
                assert!(
                    bounds.left() >= px(0.) && bounds.right() <= px(width),
                    "{selector}: {bounds:?}"
                );
                test.simulate_click(bounds.center(), Default::default());
                settle_dock(test);
            };
            let draft = |test: &mut VisualTestContext| {
                studio.read_with(test, |s, _| {
                    let draft = s.document.editable().unwrap();
                    (
                        draft.portable_test_wire().unwrap(),
                        draft.editor().history_state(),
                        draft.selected.clone(),
                    )
                })
            };
            if test.debug_bounds("right-panel-tabs").is_none() {
                click(test, "toggle-properties");
            }
            click(test, "if-condition");
            let before = draft(test);
            assert_eq!(before.2.as_ref().map(Id::as_str), Some("has_attachment"));
            studio.read_with(test, |s, _| {
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
            });
            let original_canvas = test.debug_bounds("designer-scroll").unwrap();
            click(test, "zoom-in");
            click(test, "flowchart-overview-toggle");
            assert!(test.debug_bounds("flowchart-overview-map").is_some());
            click(test, "flowchart-overview-toggle");
            let camera = studio.read_with(test, |s, _| s.camera);
            assert!(matches!(camera, Camera::Manual(_)));
            studio.update_in(test, |s, w, c| {
                let paint = s.fit_selection_paint(c).unwrap();
                s.reveal_camera_selection(&paint, w, c);
            });
            settle_dock(test);

            let selected_is_visible = |test: &mut VisualTestContext| {
                let canvas = test.debug_bounds("designer-scroll").unwrap();
                studio.read_with(test, |s, _| {
                    let card = s.canvas_controls.borrow()["node-has_attachment"]
                        .bounds
                        .get();
                    assert!(
                        canvas.contains(&card.center()),
                        "{width}: {canvas:?}, {card:?}"
                    );
                });
            };
            selected_is_visible(test);
            let mut pan = None;
            for (selector, tab) in [
                ("lower-data", lower_panel::Tab::Data),
                ("lower-results", lower_panel::Tab::Results),
            ] {
                click(test, selector);
                let canvas = test.debug_bounds("designer-scroll").unwrap();
                let sheet = test.debug_bounds("right-panel-content").unwrap();
                let title = test
                    .debug_bounds(match tab {
                        lower_panel::Tab::Data => "dock-data-title",
                        lower_panel::Tab::Results => "dock-results-title",
                    })
                    .expect("active sheet heading");
                assert!(
                    title.left() >= sheet.left()
                        && title.right() <= test.debug_bounds("toggle-properties").unwrap().left()
                );
                let camera_chip = test.debug_bounds("designer-camera-strip").unwrap();
                assert!(canvas.right() <= sheet.left());
                assert!(canvas.size.width < original_canvas.size.width);
                assert!(camera_chip.right() <= sheet.left());
                assert!(test.debug_bounds("lower-bar").is_none());
                test.update(|w, c| {
                    let s = studio.read(c);
                    assert_eq!(s.lower_tab(), Some(tab));
                    assert!(
                        s.presentation()
                            .solve_r4(width as i32, height as i32)
                            .drawer
                            .is_none()
                    );
                    assert!(s.panel_focus[Panel::Properties as usize].contains_focused(w, c));
                    assert!(s.camera == camera);
                });
                selected_is_visible(test);
                assert!(draft(test) == before);
                if tab == lower_panel::Tab::Data {
                    studio.update(test, |s, c| {
                        let max = s.scroll.max_offset();
                        let offset = s.scroll.offset();
                        s.scroll.set_offset(point(
                            (offset.x - px(2.)).max(-max.x),
                            (offset.y - px(2.)).max(-max.y),
                        ));
                        c.notify();
                    });
                    settle_dock(test);
                    let offset = studio.read_with(test, |s, _| s.scroll.offset());
                    if width == 640. {
                        assert!(offset.x < px(0.) || offset.y < px(0.));
                    }
                    pan = Some(offset);
                } else {
                    assert_eq!(
                        studio.read_with(test, |s, _| s.scroll.offset()),
                        pan.unwrap()
                    );
                }
            }

            test.simulate_keystrokes("down enter");
            settle_dock(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.lower_tab().is_none());
                assert!(s.condition_focus.is_focused(w));
            });
            click(test, "lower-data");
            test.simulate_keystrokes("f5");
            settle_dock(test);
            assert!(test.debug_bounds("check-panel").is_some());
            click(test, "check-close");
            click(test, "lower-data");
            test.simulate_resize(size(px(728.), px(568.)));
            settle_dock(test);
            let sheet = test.debug_bounds("right-panel-content").unwrap();
            assert!(test.debug_bounds("designer-scroll").unwrap().right() <= sheet.left());
            test.simulate_resize(size(px(width), px(height)));
            settle_dock(test);
            test.simulate_keystrokes("ctrl-alt-b");
            settle_dock(test);
            // Closed, the same tabs wait as icons in the corner of the canvas.
            assert!(test.debug_bounds("right-panel-tabs").is_none());
            let tabs = test.debug_bounds("closed-panel-tabs").unwrap();
            for tab in ["lower-data", "lower-results"] {
                assert!(tabs.contains(&test.debug_bounds(tab).unwrap().center()));
            }
            assert!(test.debug_bounds("lower-bar").is_none());
            assert!(test.debug_bounds("flowchart-overview-toggle").is_some());
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.properties_trigger.is_focused(w));
                assert!(s.camera == camera);
            });
            assert!(draft(test) == before);
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn a_compact_panel_docks_and_opens_data_and_results_from_its_tabs(app: &mut TestAppContext) {
        use lower_panel::Tab;

        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for width in [479, 480, 519, 520] {
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            resize(test, width);
            studio.update_in(test, |s, w, c| {
                w.activate_window();
                w.focus(&s.focus, c);
            });
            draw_condition_designer(test);
            let snapshot = |test: &mut VisualTestContext| {
                studio.read_with(test, |s, _| {
                    let draft = s.document.editable().unwrap();
                    (
                        draft.workflow_bytes(),
                        draft.editor().history_state(),
                        draft.selected.clone(),
                        s.workbench.prefs,
                    )
                })
            };
            let before = snapshot(test);
            let open = |test: &mut VisualTestContext| {
                test.simulate_keystrokes("ctrl-alt-b");
                draw_condition_designer(test);
                test.update(|w, c| {
                    let s = studio.read(c);
                    let layout = s.measure_shell(w, c.text_scale_factor()).layout;
                    assert_eq!(layout.panel(Side::Right).mode, Mode::Docked, "{width}");
                    assert!(s.panel_focus[Panel::Properties as usize].contains_focused(w, c));
                });
                let rail = test
                    .debug_bounds("right-panel-tabs")
                    .expect("visible right rail");
                let column = test.debug_bounds("right-panel-column").unwrap();
                // In the head of the panel, and no column of their own.
                assert!(rail.bottom() <= column.top() + px(PANEL_HEAD));
                assert_eq!(column.intersect(&rail), rail);
                assert!(test.debug_bounds("right-splitter").is_some());
            };
            let closed = |test: &mut VisualTestContext| {
                assert!(test.debug_bounds("right-panel-tabs").is_none(), "{width}");
                test.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.workbench.drawer.is_none() && s.lower_tab().is_none());
                    assert!(s.properties_trigger.is_focused(w));
                });
            };
            assert!(test.debug_bounds("right-panel-tabs").is_none());
            open(test);
            test.simulate_keystrokes("ctrl-alt-b");
            draw_condition_designer(test);
            closed(test);

            let tab_to_tabs = |test: &mut VisualTestContext| {
                for _ in 0..32 {
                    if test.update(|w, c| studio.read(c).dock_properties_tab.is_focused(w)) {
                        return;
                    }
                    test.simulate_keystrokes("tab");
                    draw_condition_designer(test);
                }
                panic!("Properties tab is not reachable with Tab at {width} DIP");
            };
            open(test);
            tab_to_tabs(test);
            test.simulate_keystrokes("ctrl-alt-f");
            draw_condition_designer(test);
            assert!(test.debug_bounds("right-panel-tabs").is_none());
            test.simulate_keystrokes("escape");
            draw_condition_designer(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.workbench.focus && s.workbench.drawer.is_none());
                assert!(s.dock_properties_tab.is_focused(w));
            });
            test.simulate_keystrokes("escape");
            draw_condition_designer(test);
            closed(test);

            for (tab, selector, keys) in [
                (Tab::Data, "lower-data", "down enter"),
                (Tab::Results, "lower-results", "end space"),
            ] {
                for keyboard in [false, true] {
                    open(test);
                    if keyboard {
                        tab_to_tabs(test);
                        test.simulate_keystrokes(keys);
                    } else {
                        let target = test.debug_bounds(selector).unwrap();
                        test.simulate_click(target.center(), Default::default());
                    }
                    draw_condition_designer(test);
                    let canvas = test.debug_bounds("designer-scroll").unwrap();
                    let content = test.debug_bounds("right-panel-content").unwrap();
                    assert!(canvas.right() <= content.left());
                    assert!(test.debug_bounds("lower-bar").is_none());
                    test.update(|w, c| {
                        let s = studio.read(c);
                        let layout = s.measure_shell(w, c.text_scale_factor()).layout;
                        assert_eq!(s.lower_tab(), Some(tab));
                        assert!(s.workbench.drawer.is_none());
                        assert_eq!(layout.panel(Side::Right).mode, Mode::Docked);
                        assert!(s.panel_focus[Panel::Properties as usize].contains_focused(w, c));
                    });
                    test.simulate_keystrokes("ctrl-alt-b");
                    draw_condition_designer(test);
                    closed(test);
                }
            }
            assert_eq!(snapshot(test), before);
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn right_dock_reflows_a_selected_card_without_changing_zoom(app: &mut TestAppContext) {
        let (studio, test) = setup(app);
        let mut wire: serde_json::Value =
            serde_json::from_slice(include_bytes!("../samples/route-request.lwflow")).unwrap();
        wire["body"] = wire["body"][0]["then"].take();
        let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
            lensweft_editor::workflow::decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable fixture");
        };
        let mut draft = Draft::new(flow);
        draft.view = View::Flowchart;
        draft.selected = Some(Id::new("ready_for_review").unwrap());
        studio.update_in(test, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
        });
        for (width, height) in [(352., 320.), (728., 568.), (1440., 900.)] {
            test.simulate_resize(size(px(width), px(height)));
            draw_condition_designer(test);
            if test.debug_bounds("right-panel-tabs").is_none() {
                test.simulate_keystrokes("ctrl-alt-b");
                draw_condition_designer(test);
            }
            for tab in ["lower-data", "lower-results", "right-properties-tab"] {
                let bounds = test.debug_bounds(tab).unwrap();
                test.simulate_click(bounds.center(), Default::default());
                draw_condition_designer(test);
                let canvas = test.debug_bounds("designer-scroll").unwrap();
                studio.read_with(test, |s, _| {
                    let card = s.canvas_controls.borrow()["node-ready_for_review"]
                        .bounds
                        .get();
                    assert!(
                        card.left() - px(1.) >= canvas.left()
                            && card.right() + px(1.) <= canvas.right(),
                        "{width} {tab}: {card:?} in {canvas:?}"
                    );
                    assert!(matches!(s.camera, Camera::Actual));
                    if width == 1440. {
                        // CanvasControl measures inside the one-pixel border.
                        assert_eq!(card.size.width + px(2.), px(272.));
                    }
                });
            }
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn right_dock_opens_without_a_step_and_keeps_add_a_step(app: &mut TestAppContext) {
        let (studio, test) = setup(app);
        resize(test, 728);
        let mut wire: serde_json::Value =
            serde_json::from_slice(&Draft::sample().workflow_bytes()).unwrap();
        wire["body"] = serde_json::json!([]);
        let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
            lensweft_editor::workflow::decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable fixture");
        };
        studio.update_in(test, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
            w.activate_window();
        });
        draw_condition_designer(test);
        assert!(test.debug_bounds("empty-workflow-add").is_some());
        test.simulate_keystrokes("ctrl-alt-b");
        draw_condition_designer(test);
        for tab in ["lower-data", "lower-results", "right-properties-tab"] {
            let bounds = test.debug_bounds(tab).unwrap();
            test.simulate_click(bounds.center(), Default::default());
            draw_condition_designer(test);
            assert!(test.debug_bounds("designer-scroll").is_some());
            assert!(test.debug_bounds("empty-workflow-add").is_some());
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none());
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn file_data_returns_to_the_draft_behind_actions(app: &mut TestAppContext) {
        let (studio, test) = setup(app);
        resize(test, 640);
        let click = |test: &mut VisualTestContext, selector| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector}"));
            test.simulate_click(bounds.center(), Default::default());
            draw_condition_designer(test);
        };
        let snapshot = |s: &Studio, _: &App| {
            let draft = s.document.editable().unwrap();
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().undo_depth(),
            )
        };
        let before = studio.read_with(test, snapshot);
        click(test, "toggle-properties");
        click(test, "lower-data");
        click(test, "data-add-input");
        test.simulate_input("Incoming");
        draw_condition_designer(test);

        click(test, "toggle-actions");
        assert_eq!(
            studio.read_with(test, |s, _| s.workbench.drawer),
            Some(Side::Left)
        );
        click(test, "file-trigger");
        assert!(studio.read_with(test, |s, _| s.menu == Some(Menu::File)));
        test.simulate_keystrokes("home down down down down down down down down down enter");
        draw_condition_designer(test);
        assert!(studio.read_with(test, |s, _| s.data_open() && s.workbench.drawer.is_none()));
        assert_eq!(studio.read_with(test, snapshot), before);
        assert!(test.debug_bounds("data-port-form").is_some());
        test.simulate_input(" draft");
        draw_condition_designer(test);
        click(test, "data-port-apply");
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(
                draft
                    .document()
                    .variables()
                    .iter()
                    .any(|v| v.name == "Incoming draft")
            );
            assert_eq!(draft.editor().undo_depth(), before.1 + 1);
        });
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn focus_mode_keeps_data_visible_when_opened_and_reopened(app: &mut TestAppContext) {
        let (studio, test) = setup(app);
        resize(test, 640);
        test.simulate_keystrokes("ctrl-alt-f ctrl-alt-b");
        draw_condition_designer(test);
        studio.read_with(test, |s, _| {
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
        });
        let data = test.debug_bounds("lower-data").unwrap().center();
        test.simulate_click(data, Default::default());
        draw_condition_designer(test);
        let assert_docked = |test: &mut VisualTestContext| {
            let canvas = test.debug_bounds("designer-scroll").unwrap();
            let panel = test.debug_bounds("right-panel-content").unwrap();
            assert!(canvas.right() <= panel.left());
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.data_open() && s.workbench.focus && s.workbench.drawer.is_none());
                assert!(s.panel_focus[Panel::Properties as usize].contains_focused(w, c));
            });
        };
        assert_docked(test);

        test.simulate_keystrokes("ctrl-alt-f");
        draw_condition_designer(test);
        studio.read_with(test, |s, _| assert!(!s.workbench.focus && s.data_open()));
        assert!(test.debug_bounds("right-panel-content").is_some());

        test.simulate_keystrokes("ctrl-alt-f");
        draw_condition_designer(test);
        studio.read_with(test, |s, _| assert!(s.workbench.focus && s.data_open()));
        assert!(test.debug_bounds("right-panel-content").is_none());
        test.simulate_keystrokes("ctrl-alt-b");
        draw_condition_designer(test);
        assert_docked(test);
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn compact_designer_card_opens_live_condition_for_keyboard_edit_and_one_undo(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, mode) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-3")] {
            let (studio, test) = mount_condition_designer(app, locale, 352., 320., mode);
            let (origin, wire, history, revision, prefs) = test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let controls = s.canvas_controls.borrow();
                let card = &controls["node-has_attachment"];
                assert!(Studio::compact(w) && s.workbench.drawer.is_none());
                assert!(card.focus.is_focused(w));
                assert!(s.scroll.bounds().contains(&card.bounds.get().center()));
                assert!(matches!(
                    d.selected_node(),
                    Some(Node::If {
                        condition: false,
                        ..
                    })
                ));
                (
                    card.bounds.get().center(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    d.document().revision(),
                    s.workbench.prefs,
                )
            });
            test.simulate_click(origin, Default::default());
            draw_condition_designer(test);
            let control = test
                .debug_bounds("if-condition")
                .expect("actual typed If control in drawer");
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(s.workbench.drawer, Some(Side::Right));
                assert!(s.show_panel(Panel::Properties, w));
                assert!(control.right() <= w.viewport_size().width && control.bottom() <= w.viewport_size().height);
                assert!(s.condition_focus.is_rendered(w));
                assert_eq!(d.selected.as_ref().map(Id::as_str), Some("has_attachment"));
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert!(
                    s.condition_focus.is_focused(w),
                    "A102_INTENDED_STOCK_RED: a compact Designer click opened the selected If drawer but left focus outside its actual condition control"
                );
                assert!(!s.canvas_controls.borrow()["node-has_attachment"].focus.is_focused(w));
            });

            // Only the real typed condition action owns this Enter and adds one Undo.
            test.simulate_keystrokes("enter");
            draw_condition_designer(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.condition_focus.is_focused(w));
                assert!(matches!(
                    d.selected_node(),
                    Some(Node::If {
                        condition: true,
                        ..
                    })
                ));
                assert_ne!(d.editor().history_state(), history);
                assert_eq!(d.document().revision(), revision + 1);
                assert_eq!(d.editor().undo_depth(), 1);
                assert_ne!(d.portable_test_wire().unwrap(), wire);
            });
            test.simulate_keystrokes("escape");
            draw_condition_designer(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.workbench.drawer.is_none());
                // The keys are back on the card that opened it.
                let step = s.document.editable().unwrap().selected.as_ref().unwrap();
                let card = format!("node-{}", step.as_str());
                assert!(s.canvas_controls.borrow()[&card].focus.is_focused(w));
                assert!(!s.condition_focus.is_rendered(w));
            });
            // The key opens it again with the edited current selection.
            test.simulate_keystrokes("ctrl-alt-b");
            draw_condition_designer(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.condition_focus.is_focused(w));
                assert!(matches!(
                    d.selected_node(),
                    Some(Node::If {
                        condition: true,
                        ..
                    })
                ));
                assert_eq!(d.editor().undo_depth(), 1);
            });
            test.simulate_keystrokes("escape");
            draw_condition_designer(test);

            // The narrowest bar leaves Undo to its key and Search.
            test.simulate_keystrokes("ctrl-z");
            draw_condition_designer(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.workbench.drawer.is_none());
                assert_eq!(s.workbench.prefs, prefs);
                assert!(matches!(
                    d.selected_node(),
                    Some(Node::If {
                        condition: false,
                        ..
                    })
                ));
                assert_eq!(d.selected.as_ref().map(Id::as_str), Some("has_attachment"));
                assert_eq!(d.document().revision(), revision + 2);
                let before: serde_json::Value = serde_json::from_slice(&wire).unwrap();
                let mut restored: serde_json::Value =
                    serde_json::from_slice(&d.portable_test_wire().unwrap()).unwrap();
                restored["revision"] = before["revision"].clone();
                assert_eq!(restored, before);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.editor().undo_depth(), 0);
                assert!(
                    s.canvas_controls.borrow()["node-has_attachment"]
                        .focus
                        .is_focused(w)
                );
            });
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn wide_designer_condition_card_does_not_redirect_native_focus_into_the_dock(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, test) = mount_condition_designer(app, Locale::En, 1640., 900., "alt-1");
        let pos = test.update(|w, c| {
            let s = studio.read(c);
            assert!(!Studio::compact(w) && s.show_panel(Panel::Properties, w));
            let card = &s.canvas_controls.borrow()["node-has_attachment"];
            card.bounds.get().center()
        });
        test.simulate_click(pos, Default::default());
        draw_condition_designer(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.workbench.drawer.is_none());
            assert!(
                s.canvas_controls.borrow()["node-has_attachment"]
                    .focus
                    .is_focused(w)
            );
            assert!(s.condition_focus.is_rendered(w) && !s.condition_focus.is_focused(w));
            assert!(matches!(
                d.selected_node(),
                Some(Node::If {
                    condition: false,
                    ..
                })
            ));
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn wide_canvas_retired_card_cannot_select_in_equal_wire_replacement(app: &mut TestAppContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, test) = mount_condition_designer(app, Locale::En, 1640., 900., "alt-1");
        let id = Id::new("has_attachment").unwrap();
        let prior = test.update(|w, c| {
            let s = studio.read(c);
            assert!(!Studio::compact(w) && w.is_window_active());
            let card = &s.canvas_controls.borrow()["node-has_attachment"];
            assert!(card.drawn && card.focus.is_rendered(w));
            let draft = s.document.editable().unwrap();
            (
                DraftPin::for_draft(&s.document_session, draft),
                draft.view,
                draft.document().revision(),
                draft.portable_test_wire().unwrap(),
            )
        });
        let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/route-request.lwflow"))
                .unwrap()
        else {
            panic!("fixture must be editable");
        };
        studio.update_in(test, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Equal-wire new visit",
                w,
                c,
            );
        });
        draw_condition_designer(test);
        test.simulate_keystrokes("alt-1 home");
        draw_condition_designer(test);
        let other = test.update(|w, c| {
            let s = studio.read(c);
            let card = &s.canvas_controls.borrow()["node-ready_for_review"];
            assert!(card.drawn && card.focus.is_rendered(w));
            card.bounds.get().center()
        });
        test.simulate_click(other, Default::default());
        draw_condition_designer(test);
        let (focus, selection, history, undo, dirty, drawer, original_focus) =
            test.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    draft.selected.as_ref().unwrap().as_str(),
                    "ready_for_review"
                );
                assert!(draft.view == prior.1 && !prior.0.matches(s));
                assert_eq!(draft.document().revision(), prior.2);
                assert_eq!(draft.portable_test_wire().unwrap(), prior.3);
                let card = &s.canvas_controls.borrow()["node-has_attachment"];
                assert!(card.drawn && card.focus.is_rendered(w));
                (
                    card.focus.clone(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                    draft.is_dirty(),
                    s.workbench.drawer,
                    w.focused(c).unwrap(),
                )
            });
        // Call the production activation path with a retired draft receipt and a
        // live rendered focus handle to isolate the session guard. This is not
        // an assertion about when a native compositor delivers held clicks.
        studio.update_in(test, |s, w, c| {
            s.activate_painted_canvas_card((&id, prior.1, &prior.0, &focus), w, c);
        });
        draw_condition_designer(test);
        let fresh = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(
                draft.selected, selection,
                "WIDE_CANVAS_RETIRED_PAINT_SELECTED_NEW_VISIT"
            );
            assert_eq!(draft.portable_test_wire().unwrap(), prior.3);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), undo);
            assert_eq!(draft.is_dirty(), dirty);
            assert!(s.workbench.drawer == drawer && original_focus.is_focused(w));
            s.canvas_controls.borrow()["node-has_attachment"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(fresh, Default::default());
        draw_condition_designer(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref(), Some(&id));
            assert!(
                s.canvas_controls.borrow()["node-has_attachment"]
                    .focus
                    .is_focused(w)
            );
            assert!(s.condition_focus.is_rendered(w) && !s.condition_focus.is_focused(w));
            assert!(s.workbench.drawer.is_none() && s.property.is_none());
            assert_eq!(draft.portable_test_wire().unwrap(), prior.3);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), undo);
            assert_eq!(draft.is_dirty(), dirty);
        });
    }

    #[gpui::test]
    fn adaptive_pending_edit_survives_focus_and_band_changes(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.simulate_keystrokes("a l o g enter x enter");
        let snapshot = |cx: &VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.document().clone(),
                    d.document().revision(),
                    d.is_dirty(),
                    d.editor().can_undo(),
                    d.selected.clone(),
                )
            })
        };
        let before = snapshot(cx);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.toggle_panel(Panel::Properties, w, c);
                s.edit_message(w, c);
            })
        });
        cx.simulate_keystrokes("ctrl-a d r a f t");
        let input = studio.read_with(cx, |s, _| s.property.as_ref().unwrap().input.clone());
        for width in [900, 640, 1000, 1080, 1920, 900] {
            resize(cx, width);
            cx.update(|w, c| {
                studio.update(c, |s, c| {
                    s.toggle_focus(w, c);
                    s.toggle_panel(Panel::Actions, w, c);
                    assert!(!s.workbench.focus);
                    assert!(!s.workbench.pref(Side::Right).open);
                    assert!(s.show_panel(Panel::Properties, w));
                    assert_eq!(
                        s.presentation().solve(width, 512).drawer,
                        (width < 960).then_some(Side::Right)
                    );
                    assert!(input.focus_handle(c).is_focused(w));
                    assert_eq!(input.read(c).value(), "draft");
                })
            });
            #[cfg(debug_assertions)]
            {
                let scroll = cx.debug_bounds("properties-scroll").unwrap();
                for name in ["cancel-message", "apply-message"] {
                    let control = cx.debug_bounds(name).unwrap();
                    assert!(
                        control.left() >= scroll.left() && control.right() <= scroll.right(),
                        "{width}: {control:?} outside {scroll:?}"
                    );
                }
            }
            assert_eq!(snapshot(cx), before);
        }
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.property.is_none()));
        assert_eq!(snapshot(cx), before);
    }

    #[gpui::test]
    fn adaptive_overlay_precedence_and_focus_restoration(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                w.focus(&s.library_search.focus_handle(c), c);
            })
        });
        resize(cx, 1060);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(s.trigger(Side::Left, w).is_focused(w));
                assert!(s.show_panel(Panel::Properties, w));
                s.toggle_focus(w, c);
                s.toggle_panel(Panel::Actions, w, c);
                s.toggle_panel(Panel::Properties, w, c);
                assert_eq!(s.workbench.drawer, Some(Side::Right));
                assert!(!s.show_panel(Panel::Actions, w));
            })
        });
        cx.simulate_keystrokes("ctrl-k");
        resize(cx, 911);
        assert!(studio.read_with(cx, |s, _| s.palette.is_some()));
        cx.simulate_keystrokes("escape");
        studio.read_with(cx, |s, _| {
            assert!(s.palette.is_none() && s.workbench.focus);
            assert_eq!(s.workbench.drawer, Some(Side::Right));
        });
        cx.simulate_keystrokes("a");
        assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()
            && s.workbench.drawer == Some(Side::Right)));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.focus_trigger.is_focused(w));
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
        });
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.trigger(Side::Left, w).is_focused(w));
            assert_eq!(s.workbench, State::default());
            assert!(!s.document.editable().unwrap().is_dirty());
        });
    }

    #[gpui::test]
    fn adaptive_read_only_and_measured_chrome(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
        cx.update(|w, c| studio.update(c, |s, c| s.load_file(source, w, c)));
        for width in [640, 911, 1000, 1060, 1080, 1366] {
            resize(cx, width);
            cx.update(|w, c| {
                studio.update(c, |s, c| {
                    assert!(s.document.editable().is_none());
                    s.edit_message(w, c);
                    assert!(s.property.is_none());
                    assert_eq!(s.show_panel(Panel::Actions, w), width >= 1080);
                    assert_eq!(s.show_panel(Panel::Properties, w), width >= 960);
                    for locale in [Locale::En, Locale::Vi] {
                        s.locale = locale;
                        let regular = s.measure_shell(w, 1.);
                        let large = s.measure_shell(w, 2.25);
                        assert!(large.layout.chrome.tabs > regular.layout.chrome.tabs);
                        if width == 640 {
                            assert_ne!(regular.layout.toolbar, "full");
                            assert!(large.menu_width < (width - large.layout.rail) as f32);
                            assert!(large.canvas_bar() > regular.canvas_bar());
                        }
                        assert!(large.layout.canvas.h >= 240);
                        assert_eq!(
                            large.layout.canvas.h,
                            512 - large.layout.chrome.tabs
                                - large.layout.chrome.toolbar
                                - large.layout.chrome.status
                        );
                        assert_eq!(large.layout.panel(Side::Bottom).mode, Mode::Closed);
                    }
                    s.toggle_focus(w, c);
                    s.toggle_panel(Panel::Properties, w, c);
                    assert!(s.show_panel(Panel::Properties, w));
                    s.dismiss_layout(w, c);
                    s.dismiss_layout(w, c);
                    assert_eq!(s.workbench, State::default());
                })
            });
        }
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn focus_toolbar_exit_restores_its_live_compact_view_equivalent(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            cx.run_until_parked();
        };
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(1366.), px(768.)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                w.activate_window();
                c.notify();
            });
            draw(cx);
            let snapshot = |s: &Studio| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    s.workbench.prefs,
                )
            };
            let (session, before) = cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(
                    s.measure_shell(w, c.text_scale_factor()).layout.toolbar,
                    "full"
                );
                assert!(!s.focus_trigger.is_rendered(w) && s.file_trigger.is_rendered(w));
                let focus = s.file_trigger.clone();
                let pinned = (Rc::clone(&s.document_session), snapshot(s));
                w.focus(&focus, c);
                pinned
            });
            cx.simulate_keystrokes("ctrl-alt-f");
            draw(cx);
            if compact {
                cx.simulate_resize(size(px(352.), px(320.)));
                draw(cx);
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.workbench.focus && s.workbench.drawer.is_none());
                assert!(s.focus_trigger.is_rendered(w) && s.focus.is_focused(w));
                assert_eq!(
                    s.measure_shell(w, c.text_scale_factor()).layout.toolbar,
                    "focus"
                );
                assert_eq!(
                    w.viewport_size().width,
                    px(if compact { 352. } else { 1366. })
                );
            });
            cx.simulate_keystrokes("escape");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.workbench.focus && s.workbench.drawer.is_none());
                assert_eq!(
                    s.measure_shell(w, c.text_scale_factor()).layout.toolbar == "full",
                    !compact
                );
                assert!(
                    !s.focus_trigger.is_rendered(w) && s.file_trigger.is_focused(w),
                    "Leaving Focus returns to the control it was entered from"
                );
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(snapshot(s), before);
                assert!(s.menu.is_none() && !s.file_busy && s.settings.is_none());
            });
            assert!(
                !cx.has_pending_prompt()
                    && !cx.did_prompt_for_paths()
                    && !cx.did_prompt_for_new_path()
            );
        }
    }

    #[gpui::test]
    fn adaptive_focus_palette_restores_dock_and_respects_menu(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.simulate_accessibility_activation();
        cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
        cx.simulate_keystrokes("ctrl-k");
        assert!(studio.read_with(cx, |s, _| s.palette.is_some() && !s.workbench.focus));
        // "focus" also matches camera commands. Search by the exact command ID.
        assert_eq!(palette::Command::Focus.id(), "view.focus");
        cx.simulate_input("view.focus");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.palette.is_some() && !s.workbench.focus);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let list = nodes
                .values()
                .find(|node| {
                    node["aria"]["role"] == "ListBox"
                        && node["aria"]["label"] == s.locale.label(Msg::Commands)
                })
                .expect("rendered Command Search results");
            let mut selected = list["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| &nodes[id.as_str().unwrap()]["aria"])
                .filter(|aria| aria["role"] == "ListBoxOption" && aria["selected"] == true);
            let active = selected.next().expect("active Command Search result");
            assert_eq!(active["label"], s.locale.label(Msg::FocusMode));
            assert!(selected.next().is_none());
        });
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("command-active").is_some());
        cx.simulate_keystrokes("enter");
        assert!(studio.read_with(cx, |s, _| s.workbench.focus));
        assert!(studio.read_with(cx, |s, _| s.palette.is_none()));
        cx.update(|w, c| studio.update(c, |s, c| s.open_menu(Menu::File, w, c)));
        assert!(studio.read_with(cx, |s, _| s.menu.is_some() && s.workbench.focus));
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.menu.is_none() && s.workbench.focus));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_search.focus_handle(c).is_focused(w));
            assert_eq!(s.workbench, State::default());
        });
    }

    #[gpui::test]
    fn keys_keep_working_when_the_bar_drops_the_focused_command(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.update(|w, c| {
            w.activate_window();
            w.focus(&studio.read(c).search_trigger.clone(), c);
        });
        resize(cx, 1366);
        cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
        resize(cx, 320);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.search_trigger.is_rendered(w) && s.focus.is_focused(w));
        });
        cx.simulate_keystrokes("ctrl-k");
        assert!(studio.read_with(cx, |s, _| s.palette.is_some()));
    }

    #[gpui::test]
    fn adaptive_drag_undock_and_backdrop(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        let pos = |x| point(px(x), px(200.));
        cx.simulate_mouse_down(pos(262.), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(pos(302.), MouseButton::Left, Default::default());
        assert_eq!(
            studio.read_with(cx, |s, _| s.workbench.drag.unwrap().live),
            288
        );
        resize(cx, 500);
        cx.simulate_mouse_up(pos(302.), MouseButton::Left, Default::default());
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert_eq!(s.workbench, State::default());
                s.toggle_panel(Panel::Actions, w, c);
                assert_eq!(s.workbench.drawer, Some(Side::Left));
            })
        });
        cx.run_until_parked();
        cx.simulate_click(pos(490.), Default::default());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.trigger(Side::Left, w).is_focused(w));
            assert_eq!(s.workbench, State::default());
            assert!(!s.document.editable().unwrap().is_dirty());
        });
    }

    #[gpui::test]
    fn adaptive_if_keyboard_activation_and_cross_view_undo(cx: &mut TestAppContext) {
        let (studio, cx) = setup(cx);
        cx.simulate_resize(size(px(640.), px(430.)));
        // Compact cards only open Properties in an active window.
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        cx.update(|w, _| assert!(w.is_window_active()));

        // The node's GPUI click activates on key release.
        let press = |cx: &mut VisualTestContext, key| {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        };
        let tab_to = |cx: &mut VisualTestContext, focus: &FocusHandle| {
            for _ in 0..48 {
                if cx.update(|window, _| focus.is_focused(window)) {
                    return;
                }
                press(cx, "tab");
            }
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "control did not receive focus after 48 Tabs"
            );
        };

        let assert_condition = |draft: &Draft, expected, undo_depth| {
            let Some(Node::If { condition, .. }) = draft.selected_node() else {
                panic!("If step is not selected");
            };
            assert_eq!(*condition, expected);
            assert_eq!(draft.editor().undo_depth(), undo_depth);
        };

        press(cx, "alt-3");
        let (before, node_focus) = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.view == View::Steps);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert_ne!(
                draft.selected.as_ref().map(|id| id.as_str()),
                Some("intake_valid")
            );
            (
                draft.document().body().to_vec(),
                s.canvas_controls.borrow()["node-intake_valid"]
                    .focus
                    .clone(),
            )
        });
        tab_to(cx, &node_focus);
        press(cx, "enter");
        let condition_focus = cx.update(|window, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert_eq!(
                draft.selected.as_ref().map(|id| id.as_str()),
                Some("intake_valid")
            );
            assert_condition(draft, true, 0);
            assert!(s.condition_focus.is_focused(window));
            assert!(s.show_panel(Panel::Properties, window));
            s.condition_focus.clone()
        });
        tab_to(cx, &condition_focus);
        #[cfg(debug_assertions)]
        {
            let field = cx.debug_bounds("if-condition").unwrap();
            let panel = cx.debug_bounds("properties-scroll").unwrap();
            assert!(
                field.left() >= panel.left()
                    && field.right() <= panel.right()
                    && field.top() >= panel.top()
                    && field.bottom() <= panel.bottom(),
                "{field:?} outside {panel:?}"
            );
        }

        press(cx, "space");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_condition(draft, false, 1);
            assert!(draft.is_dirty());
        });

        press(cx, "escape");
        press(cx, "alt-1");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.view == View::Flowchart);
            assert_condition(draft, false, 1);
        });
        press(cx, "ctrl-z");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().body(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "adaptive_splitter_shell_test.rs"]
mod splitter_shell_test;
