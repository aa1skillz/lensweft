//! Navigation and sheets in the right panel beside the workflow.
use super::*;
use crate::ui::parts::{Button, Density, Parts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Data,
    Results,
}

impl Tab {
    const fn name(self) -> Msg {
        match self {
            Self::Data => data_page::TITLE,
            Self::Results => Msg::Source("Results", "Kết quả"),
        }
    }
}

const NAMES: [Msg; 3] = [Msg::Properties, Tab::Data.name(), Tab::Results.name()];
pub(super) const COMPACT_RESULTS_WIDTH: f32 = 220.;

#[derive(IntoElement)]
struct RailHeading {
    tabs: [FocusHandle; 3],
    names: [&'static str; 3],
    title: AnyElement,
    theme: Theme,
}

impl RenderOnce for RailHeading {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        // The close button shares this reserved line. A keyboard label never
        // needs to cover the canvas or the controls in the sheet.
        let label = self.tabs.iter().zip(self.names).find_map(|(tab, name)| {
            (window.last_input_was_keyboard() && tab.is_focused(window)).then_some(name)
        });
        div()
            .flex_1()
            .min_w_0()
            .pl_3()
            .when(label.is_none(), |line| line.child(self.title))
            .when_some(label, |line, name| {
                line.child(
                    div()
                        .id("right-panel-focus-tip")
                        .debug_selector(|| "right-panel-focus-tip".into())
                        .role(Role::Tooltip)
                        .aria_label(name)
                        .truncate()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(self.theme.muted))
                        .child(name),
                )
            })
    }
}

// Vertical sliders distinguish the inspector from the horizontal canvas controls.
fn adjustments(ink: u32) -> Div {
    let slider = |top| {
        div()
            .relative()
            .w(px(2.))
            .h(px(16.))
            .rounded_full()
            .bg(rgb(ink))
            .child(
                div()
                    .absolute()
                    .left(px(-2.))
                    .top(px(top))
                    .w(px(6.))
                    .h(px(4.))
                    .rounded(px(1.))
                    .bg(rgb(ink)),
            )
    };
    div().flex().gap(px(5.)).child(slider(3.)).child(slider(9.))
}

impl Studio {
    pub(super) fn lower_tab(&self) -> Option<Tab> {
        if self.data_open() {
            Some(Tab::Data)
        } else {
            self.sheet.results.then_some(Tab::Results)
        }
    }

    /// The panel has all the room: the user asked for it, or a low window has
    /// none for both.
    pub(super) fn lower_is_full(&self) -> bool {
        self.sheet.full || self.sheet.low
    }

    /// Data and Results keep the workflow visible beside the right dock.
    pub(super) fn page_open(&self) -> bool {
        // Data and Results are right-docked sheets. They never replace the
        // workflow or create an overlay, including when an older command left
        // the historical `full` flag set.
        false
    }

    /// The tab that is open under the workflow, with the workflow above it.
    pub(super) fn lower_split(&self) -> Option<Tab> {
        // A drawer would lie over it. The sheet itself stays in the right dock.
        let there = self.workbench.drawer.is_none();
        self.lower_tab().filter(|_| there)
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(super) fn results_full(&self) -> bool {
        self.sheet.results && self.lower_is_full()
    }

    /// The keyboard is in the panel, so the keys that change the chosen step
    /// have nothing to do.
    pub(super) fn results_have_keys(&self, window: &Window, cx: &App) -> bool {
        self.lower_split().is_some()
            && !self.check_open()
            && self.panel_focus[Panel::Properties as usize].contains_focused(window, cx)
    }

    /// Bring back the current page after Focus or a drawer hid it.
    pub(super) fn reveal_open_lower(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.lower_tab() else {
            return false;
        };
        self.show_properties_tab();
        self.workbench.drawer = None;
        self.workbench.right_dock_in_focus = self.workbench.focus;
        match tab {
            Tab::Data => {
                if !self.saved_value_holds(window, cx) {
                    self.data_takes_keys(window, cx);
                }
            }
            Tab::Results => window.focus(&self.sheet.tabs[1], cx),
        }
        cx.notify();
        true
    }

    pub(super) fn close_lower(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_value_holds(window, cx) {
            return;
        }
        let tab = self.lower_tab();
        let right_dock_in_focus = self.workbench.right_dock_in_focus;
        if (tab.is_some() || right_dock_in_focus)
            && self
                .workbench
                .drag
                .is_some_and(|drag| drag.side == Side::Right)
        {
            self.cancel_resize();
        }
        if let Some(tab) = tab {
            self.sheet.last = tab;
        }
        if self.close_data() | std::mem::take(&mut self.sheet.results) | right_dock_in_focus {
            self.sheet.full = false;
            self.workbench.right_dock_in_focus = false;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// The workflow has to be seen. The panel goes back under it.
    pub(super) fn leave_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.uncover_workflow() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn uncover_workflow(&mut self) -> bool {
        let covered = self.page_open();
        self.sheet.full = false;
        if covered && self.sheet.low {
            self.close_data();
            self.sheet.results = false;
        }
        covered
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn open_results_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet.full = true;
        self.open_results(window, cx);
    }

    /// Escape goes up one level. False when there is nothing to close here.
    pub(super) fn dismiss_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_clearing(window, cx) {
            return true;
        }
        if !self.results_have_keys(window, cx) {
            return false;
        }
        if self.dismiss_run_list_page(window, cx) || self.dismiss_data(window, cx) {
            return true;
        }
        if self.sheet.full && !self.sheet.low {
            self.sheet.full = false;
            // What had the keyboard may not be there in the smaller panel.
            if !self.focus_open_result(window, cx) {
                window.focus(&self.sheet.tabs[1], cx);
            }
            cx.notify();
        } else {
            self.close_lower(window, cx);
        }
        true
    }

    pub(super) fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_memory.is_some() {
            self.leave_run(window, cx);
        }
        if self.in_memory.is_some() {
            return;
        }
        if self.lower_tab() == Some(tab) && (self.check_open() || self.workbench.drawer.is_some()) {
            self.reveal_open_lower(window, cx);
            return;
        }
        if !self.leave_inline(window, cx) || self.lower_tab() == Some(tab) {
            return;
        }
        self.cancel_resize();
        let visible_selection = self.document.editable().and_then(|draft| {
            let selected = draft.selected.clone()?;
            let id = format!("node-{}", selected.as_str());
            let viewport = self.flow_bounds()?;
            self.canvas_controls
                .borrow()
                .get(&id)
                .filter(|card| card.drawn && viewport.contains(&card.bounds.get().center()))?;
            Some((selected, id, viewport, self.fit_selection_paint(cx)?))
        });
        match tab {
            Tab::Data => self.toggle_data(window, cx),
            Tab::Results => self.open_results(window, cx),
        }
        if let Some((selected, id, old_viewport, paint)) = visible_selection
            && self.lower_tab() == Some(tab)
        {
            let zoom = self.camera;
            camera::after_designer_layout(window, cx, move |s, w, c| {
                if s.lower_tab() == Some(tab)
                    && s.camera == zoom
                    && s.document
                        .editable()
                        .and_then(|draft| draft.selected.as_ref())
                        == Some(&selected)
                    && let Some(viewport) = s.flow_bounds()
                    && viewport.size.width < old_viewport.size.width
                    && s.canvas_controls.borrow().get(&id).is_none_or(|card| {
                        !card.drawn || !viewport.contains(&card.bounds.get().center())
                    })
                {
                    s.reveal_camera_selection(&paint, w, c);
                }
            });
        }
        cx.notify();
    }

    fn dock_stops(&self) -> [&FocusHandle; 3] {
        [
            &self.dock_properties_tab,
            &self.sheet.tabs[0],
            &self.sheet.tabs[1],
        ]
    }

    pub(super) fn dock_rail(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let checking = self.check_open();
        let open = self.lower_tab().filter(|_| !checking);
        let waits = self.in_memory.is_some() && !self.can_leave_run();
        let mark = self.results.as_ref().filter(|_| self.in_memory.is_none());
        let unread = self.sheet.unread && open != Some(Tab::Results) && mark.is_some();
        let no_results = locale.label(Msg::Source(
            "Run the workflow to see its results",
            "Chạy quy trình để xem kết quả",
        ));
        let results_hint = mark.map_or_else(
            || no_results.to_owned(),
            |results| {
                let last = locale.label(Msg::Source("Last run", "Lượt chạy gần nhất"));
                format!("{last}: {}", results.heading(locale))
            },
        );
        let data_hint = format!(
            "{} · {}",
            locale.label(super::shell_bar::DATA_HINT),
            palette::Command::Data.shortcut()
        );
        let stop_first = locale.label(super::shell_bar::STOP_FIRST);
        let new_results = locale.label(Msg::Source("New results", "Kết quả mới"));
        let results_hint = if unread {
            format!("{new_results} · {results_hint}")
        } else {
            results_hint
        };
        let stops = self.dock_stops();
        let face = |index: usize,
                    id: &'static str,
                    selected,
                    glyph: fn(u32) -> AnyElement,
                    description: &str| {
            let name = locale.label(NAMES[index]);
            let description = if waits { stop_first } else { description };
            let tip = if description.is_empty() {
                name.to_owned()
            } else {
                format!("{name} · {description}")
            };
            let ink = if selected { theme.accent } else { theme.muted };
            button_base(theme, id)
                .debug_selector(move || id.into())
                .track_focus(stops[index])
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(selected)
                .when(!description.is_empty(), |button| {
                    button.aria_description(description.to_owned())
                })
                .tooltip(rail::status_tip(theme, &tip))
                .relative()
                .size(px(32.))
                .flex_none()
                .justify_center()
                .child(glyph(ink))
                .when(selected, |button| {
                    button.bg(rgb(theme.selection)).child(
                        div()
                            .absolute()
                            .left(px(1.))
                            .top(px(9.))
                            .h(px(14.))
                            .w(px(2.))
                            .rounded_full()
                            .bg(rgb(theme.accent)),
                    )
                })
                .when(!selected && !waits, |button| {
                    button.hover(move |button| button.bg(rgb(theme.hover)))
                })
                .when(waits, |button| {
                    button.cursor_default().tab_stop(false).opacity(0.65)
                })
        };
        let properties = face(
            0,
            "right-properties-tab",
            open.is_none() && !checking,
            |ink| adjustments(ink).into_any_element(),
            "",
        )
        .when(!waits, |button| {
            in_memory_run::pressed(button, cx, Self::show_properties_dock)
        });
        let data = face(
            1,
            "lower-data",
            open == Some(Tab::Data),
            |ink| Icon::Table.glyph(ink).into_any_element(),
            &data_hint,
        )
        .when(!waits, |button| {
            in_memory_run::pressed(button, cx, |s, w, c| s.show_tab(Tab::Data, w, c))
        });
        let results = face(
            2,
            "lower-results",
            open == Some(Tab::Results),
            |ink| Icon::Runs.glyph(ink).into_any_element(),
            &results_hint,
        )
        .when(unread, |face| {
            face.child(
                div()
                    .id("results-mark")
                    .debug_selector(|| "results-mark".into())
                    .absolute()
                    .right(px(3.))
                    .top(px(3.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(theme.accent)),
            )
        })
        .when(!waits, |button| {
            in_memory_run::pressed(button, cx, |s, w, c| s.show_tab(Tab::Results, w, c))
        });
        div()
            .id("right-panel-tabs")
            .debug_selector(|| "right-panel-tabs".into())
            .role(Role::TabList)
            .aria_orientation(gpui::Orientation::Vertical)
            .aria_label(locale.label(Msg::Source("Right panel", "Bảng bên phải")))
            .key_context("PanelHeader")
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                if waits || e.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let tabs = s.dock_stops();
                let Some(index) = tabs.iter().position(|tab| tab.is_focused(w)) else {
                    return;
                };
                let next = match e.keystroke.key.as_str() {
                    "up" => (index + 2) % 3,
                    "down" => (index + 1) % 3,
                    "home" => 0,
                    "end" => 2,
                    _ => return,
                };
                w.focus(tabs[next], c);
                w.prevent_default();
                c.stop_propagation();
                c.notify();
            }))
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .py(px(3.))
            .w(px(crate::workbench::m::RIGHT_NAV_W as f32))
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.workspace))
            .child(properties)
            .child(
                div()
                    .id("lower-tabs")
                    .debug_selector(|| "lower-tabs".into())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(data)
                    .child(results),
            )
    }

    pub(super) fn footer_controls_width(&self, _shell: &Shell) -> f32 {
        0.
    }

    pub(super) fn stacked_footer(&self, _shell: &Shell) -> bool {
        false
    }

    pub(super) fn dock_bar(&self, theme: Theme, cx: &Context<Self>) -> Div {
        div()
            .relative()
            .flex()
            .items_center()
            .h(px(adaptive::PANEL_HEAD))
            .flex_none()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(1.))
                    .bg(rgb(theme.border)),
            )
            .child(RailHeading {
                tabs: self.dock_stops().map(Clone::clone),
                names: NAMES.map(|name| self.locale.label(name)),
                title: match self.lower_tab() {
                    None => self.dock_title(Msg::Properties, "properties-title"),
                    Some(tab @ Tab::Data) => self.dock_title(tab.name(), "dock-data-title"),
                    Some(tab @ Tab::Results) => self.dock_title(tab.name(), "dock-results-title"),
                }
                .into_any_element(),
                theme,
            })
            .pr(px(adaptive::TOGGLE_INSET))
            .child(self.panel_toggle(Panel::Properties, true, theme, cx))
    }

    pub(super) fn show_properties_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lower_tab().is_none() && !self.check_open() {
            return;
        }
        let right_dock_in_focus = self.workbench.right_dock_in_focus;
        self.close_lower(window, cx);
        if self.lower_tab().is_some() {
            return;
        }
        self.workbench.right_dock_in_focus = right_dock_in_focus;
        self.cancel_resize();
        self.show_properties_tab();
        if !self.workbench.focus && self.workbench.drawer != Some(Side::Right) {
            self.workbench.right_dock = true;
        }
        self.focus_properties_entry(window, cx);
        cx.notify();
    }

    pub(super) fn dock_panel_content(
        &self,
        content_width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("right-panel-content")
            .debug_selector(|| "right-panel-content".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .rounded(px(metrics::CARD_RADIUS))
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .child(self.dock_bar(theme, cx))
            .children(
                self.lower_tab()
                    .map(|tab| self.lower_view(tab, content_width, theme, cx)),
            )
    }

    /// Choosing a row manually pins this panel. Unpin to resume following
    /// the selected step, leaving the other panel's preference alone.
    pub(super) fn selection_pin(&self, theme: Theme, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let tab = self.lower_split()?;
        if self.in_memory.is_some() || (tab == Tab::Results && self.last_run_is_old()) {
            return None;
        }
        let pinned = !self.sheet.follow[tab as usize];
        let name = self
            .locale
            .label(Msg::Source("Pin selection", "Ghim lựa chọn"));
        let tip = self.locale.label(if pinned {
            Msg::Source(
                "Unpin to follow the selected step",
                "Bỏ ghim để theo bước đang chọn",
            )
        } else {
            Msg::Source(
                "Keep this selection when changing steps",
                "Giữ lựa chọn này khi đổi bước",
            )
        });
        let ink = if pinned { theme.ink } else { theme.muted };
        let pin = Parts::new(theme, Density::Compact)
            .action("lower-follow", Button::Icon, name)
            .debug_selector(|| "lower-follow".into())
            .aria_toggled(toggled(pinned))
            .aria_description(tip)
            .tooltip(rail::status_tip(theme, tip))
            .track_focus(&self.sheet.chip)
            .flex_none()
            .when(pinned, |pin| pin.bg(rgb(theme.selection)))
            .child(Icon::Pin.glyph(ink).when(!pinned, |glyph| {
                glyph.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.125)))
            }));
        Some(in_memory_run::pressed(pin, cx, move |s, w, c| {
            if pinned && s.saved_value_holds(w, c) {
                return;
            }
            s.sheet.follow[tab as usize] = pinned;
            if pinned
                && let Some(step) = s
                    .document
                    .editable()
                    .filter(|draft| draft.additional_steps.is_empty())
                    .and_then(|draft| draft.selected.clone())
            {
                s.follow_step(&step, w, c);
            }
            c.notify();
        }))
    }

    /// The sheet above the footer, in the same column as the workflow.
    pub(super) fn lower_view(
        &self,
        tab: Tab,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let results = self.results.as_ref().filter(|_| tab == Tab::Results);
        let compact = width < COMPACT_RESULTS_WIDTH;
        let head = results.map(|results| {
            div()
                .flex()
                .flex_none()
                .flex_col()
                .items_start()
                .py_2()
                .px_4()
                .gap_2()
                .min_w_0()
                .min_h(px(results_sheet::HEAD))
                .border_b_1()
                .border_color(rgb(theme.border))
                .when(compact, |head| head.px_2().py_1().gap_1())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .w_full()
                        .child(self.run_outcome(results, compact, theme))
                        .when(results.page == results::Page::Results, |line| {
                            let reserve_pin = self.in_memory.is_some()
                                && self.lower_split() == Some(Tab::Results)
                                && !self.last_run_is_old();
                            line.children(self.selection_pin(theme, cx))
                                .when(reserve_pin, |line| {
                                    let control = Parts::new(theme, Density::Compact);
                                    line.child(div().size(px(control.height())).flex_none())
                                })
                        }),
                )
                .child(self.results_pages(results, compact, theme, cx))
        });
        let body = match self.data_page_view(width, theme, cx) {
            Some(data) => data,
            None => self.results_body(width, theme, cx),
        };
        div()
            .id("lower-panel")
            .debug_selector(|| "lower-panel".into())
            .role(Role::Group)
            .aria_label(self.locale.label(tab.name()))
            .track_focus(&self.sheet.panel)
            .occlude()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .when(tab == Tab::Results && self.sheet.unread, |sheet| {
                sheet
                    .capture_any_mouse_down(cx.listener(|s, _, _, _| s.sheet.unread = false))
                    .capture_key_down(
                        cx.listener(|s, _: &KeyDownEvent, _, _| s.sheet.unread = false),
                    )
            })
            .children(head)
            .child(body)
    }
}
