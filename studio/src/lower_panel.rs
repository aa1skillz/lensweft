//! Data and Results: two tabs of one panel under the workflow. Closed, both
//! names stay on the bottom bar. Enlarged, the panel fills the centre column.
use super::*;
use crate::ui::parts::{Button, Density, Parts};

/// Below this width the camera takes its own row under the tabs.
const BESIDE_BUTTONS: i32 = 432;
const NAMED_TABS: i32 = 576;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Data,
    Results,
}

const NAMES: [Msg; 2] = [data_page::TITLE, Msg::Source("Results", "Kết quả")];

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

    pub(super) fn results_full(&self) -> bool {
        self.sheet.results && self.lower_is_full()
    }

    /// The keyboard is in the panel, so the keys that change the chosen step
    /// have nothing to do.
    pub(super) fn results_have_keys(&self, window: &Window, cx: &App) -> bool {
        self.page_open()
            || (self.lower_split().is_some()
                && (self.sheet.panel.contains_focused(window, cx)
                    || self.sheet.edge.is_focused(window)
                    || self.sheet.enlarge.is_focused(window)
                    || self.sheet.close.is_focused(window)
                    || self.sheet.chip.is_focused(window)
                    || self.sheet.tabs.iter().any(|tab| tab.is_focused(window))))
    }

    pub(super) fn close_lower(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_value_holds(window, cx) {
            return;
        }
        if let Some(tab) = self.lower_tab() {
            self.sheet.last = tab;
        }
        if self.close_data() | std::mem::take(&mut self.sheet.results) {
            self.sheet.full = false;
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

    fn enlarge_lower(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet.full = !self.sheet.full;
        self.workbench.drawer = None;
        window.focus(&self.sheet.enlarge, cx);
        cx.notify();
    }

    /// Escape goes up one level. False when there is nothing to close here.
    pub(super) fn dismiss_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_clearing(window, cx) {
            return true;
        }
        if !self.results_have_keys(window, cx) {
            return false;
        }
        if self.dismiss_data(window, cx) {
            return true;
        }
        if self.sheet.full && !self.sheet.low {
            self.sheet.full = false;
            // What had the keyboard may not be there in the smaller panel.
            if !self.focus_open_result(window, cx) {
                window.focus(&self.sheet.enlarge, cx);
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
        match tab {
            _ if self.in_memory.is_some() => {}
            _ if self.lower_tab() == Some(tab) && self.workbench.drawer.is_none() => {
                self.close_lower(window, cx)
            }
            Tab::Data => self.toggle_data(window, cx),
            Tab::Results => self.open_results(window, cx),
        }
        cx.notify();
    }

    fn lower_tabs(&self, compact: bool, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let open = { self.lower_tab() }
            .filter(|_| self.lower_is_full() || self.workbench.drawer.is_none());
        let waits = self.in_memory.is_some() && !self.can_leave_run();
        let mark = self.results.as_ref().filter(|_| self.in_memory.is_none());
        let unread = self.sheet.unread && open != Some(Tab::Results) && mark.is_some();
        let last = mark.map(|results| {
            let words = results.heading(locale);
            let last = locale.label(Msg::Source("Last run", "Lượt chạy gần nhất"));
            if unread {
                let new = locale.label(Msg::Source("New results", "Kết quả mới"));
                format!("{new} · {last}: {words}")
            } else {
                format!("{last}: {words}")
            }
        });
        let tab = |tab: Tab, id: &'static str| {
            let name = locale.label(NAMES[tab as usize]);
            let words = match tab {
                _ if waits => locale.label(super::shell_bar::STOP_FIRST).to_owned(),
                Tab::Data => format!(
                    "{} · {}",
                    locale.label(super::shell_bar::DATA_HINT),
                    palette::Command::Data.shortcut()
                ),
                Tab::Results => last.clone().unwrap_or_else(|| {
                    let words = Msg::Source(
                        "Run the workflow to see its results",
                        "Chạy quy trình để xem kết quả",
                    );
                    locale.label(words).to_owned()
                }),
            };
            let on = open == Some(tab);
            let ink = if on { theme.ink } else { theme.muted };
            let icon = match tab {
                Tab::Data => Icon::Table,
                Tab::Results => Icon::File,
            };
            let face = button_base(theme, id)
                .relative()
                .when(on, |face| face.bg(rgb(theme.selection)))
                .when(!on && !waits, |face| {
                    face.hover(move |face| face.bg(rgb(theme.hover)))
                })
                .px(px(if compact {
                    metrics::SPACE_4
                } else {
                    metrics::SPACE_12
                }))
                .text_color(rgb(ink))
                .font_weight(FontWeight::SEMIBOLD);
            face.debug_selector(move || id.into())
                .track_focus(&self.sheet.tabs[tab as usize])
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(on)
                .aria_expanded(on)
                .tooltip(rail::status_tip(theme, &format!("{name} · {words}")))
                .aria_description(words)
                .flex_none()
                .gap(px(if compact {
                    metrics::SPACE_4
                } else {
                    metrics::SPACE_8
                }))
                .child(icon.glyph(ink))
                .when(!compact, |tab| tab.child(name))
                .when(compact, |tab| tab.w(px(34.)).justify_center())
                .when(waits, |tab| {
                    tab.cursor_default().tab_stop(false).opacity(0.65)
                })
                .when(!waits, |face| {
                    let other = self.sheet.tabs[1 - tab as usize].clone();
                    let face = face.on_key_down(cx.listener(move |_, e: &KeyDownEvent, w, c| {
                        if e.keystroke.modifiers == gpui::Modifiers::default()
                            && matches!(&*e.keystroke.key, "left" | "right")
                        {
                            w.focus(&other, c);
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }));
                    in_memory_run::pressed(face, cx, move |s, w, c| s.show_tab(tab, w, c))
                })
        };
        let results = tab(Tab::Results, "lower-results").when(unread, |tab| {
            let new = locale.label(Msg::Source("New results", "Kết quả mới"));
            tab.child(
                div()
                    .id("results-mark")
                    .debug_selector(|| "results-mark".into())
                    .role(Role::Label)
                    .aria_label(new)
                    .absolute()
                    .right_0()
                    .top_0()
                    .size(px(metrics::SPACE_8))
                    .rounded_full()
                    .bg(rgb(theme.tone(crate::style::Family::Table).ink)),
            )
        });
        div()
            .id("lower-tabs")
            .debug_selector(|| "lower-tabs".into())
            .role(Role::TabList)
            .aria_label(locale.label(Msg::Source("Data and results", "Dữ liệu và kết quả")))
            .key_context("PanelHeader")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(tab(Tab::Data, "lower-data"))
            .child(results)
    }

    pub(super) fn footer_controls_width(&self, shell: &Shell) -> f32 {
        if shell.layout.canvas.w < NAMED_TABS {
            176.
        } else {
            292.
        }
    }

    pub(super) fn stacked_footer(&self, shell: &Shell) -> bool {
        shell.layout.canvas.w < BESIDE_BUTTONS
            && self
                .document
                .editable()
                .is_some_and(|d| d.view == View::Flowchart)
    }

    pub(super) fn lower_bar(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let width = shell.layout.canvas.w;
        let bar = shell.canvas_bar();
        let full = self.page_open();
        let stacked = self.stacked_footer(shell);
        let open = self.lower_tab().is_some();
        let tools = draft.view == View::Flowchart && !full;
        let active = self.in_memory.is_none() && self.workbench.drawer.is_none();
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let push = |id: &'static str, words: &'static str, focus: &FocusHandle| {
            parts
                .action(id, Button::Icon, words)
                .debug_selector(move || id.into())
                .key_context("PanelHeader")
                .flex_none()
                .track_focus(focus)
                .tooltip(commands::tip(theme, words))
        };
        let (larger, icon) = match full {
            true => (say("Restore panel", "Khôi phục khung"), Icon::Reduce),
            false => (say("Enlarge", "Phóng to"), Icon::Enlarge),
        };
        let toggle = if full {
            match draft.view {
                View::Flowchart => say("Return to Flowchart", "Quay lại Lưu đồ"),
                View::Steps => say("Return to Steps", "Quay lại Các bước"),
            }
        } else if open {
            say("Collapse panel", "Thu gọn khung")
        } else {
            match self.sheet.last {
                Tab::Data => say("Open Data", "Mở Dữ liệu"),
                Tab::Results => say("Open Results", "Mở Kết quả"),
            }
        };
        let chevron = Icon::Expanded.glyph(theme.ink).when(!open, |glyph| {
            glyph.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
        });
        let camera = tools.then(|| {
            let zoom = self.camera.scale(
                self.navigation.extent.get(),
                self.graph_viewport_with_overview(shell),
            );
            div()
                .id("designer-camera-strip")
                .debug_selector(|| "designer-camera-strip".into())
                .flex()
                .items_center()
                .h_full()
                .flex_none()
                .child(self.canvas_layout(Some(zoom), shell, theme, cx))
        });
        let controls = div()
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .when(!stacked && tools, |d| {
                d.ml_2().pl_2().child(
                    div()
                        .absolute()
                        .left_0()
                        .w(px(1.))
                        .h(px(metrics::GLYPH))
                        .bg(rgb(theme.border)),
                )
            })
            .when(open && !self.sheet.low, |buttons| {
                buttons.child(in_memory_run::pressed(
                    push("lower-enlarge", larger, &self.sheet.enlarge).child(icon.glyph(theme.ink)),
                    cx,
                    |s, w, c| s.enlarge_lower(w, c),
                ))
            })
            .child(in_memory_run::pressed(
                push(
                    if open { "lower-close" } else { "lower-reopen" },
                    toggle,
                    &self.sheet.close,
                )
                .aria_expanded(open)
                .child(chevron),
                cx,
                |s, w, c| {
                    if s.lower_tab().is_some() {
                        s.close_lower(w, c)
                    } else {
                        s.show_tab(s.sheet.last, w, c)
                    }
                },
            ));
        let (inline, below) = if stacked {
            (None, camera)
        } else {
            (camera, None)
        };
        // The whole footer excludes canvas gestures, including the space
        // between the tabs, camera controls and the edges of the bar.
        let measured = self.navigation.buttons.clone();
        div()
            .id("lower-bar")
            .debug_selector(|| "lower-bar".into())
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .flex_col()
            .px_2()
            .rounded_b(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.workspace))
            .child(
                canvas(
                    move |bounds, _, _| measured.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(rgb(theme.border)),
            )
            .child(
                div()
                    .flex()
                    .h(px(bar))
                    .items_center()
                    .when(active || self.run_goes_on(), |line| {
                        line.child(TabPlace::Below.wrap(self.lower_tabs(
                            width < NAMED_TABS,
                            theme,
                            cx,
                        )))
                    })
                    .child(div().flex_1().min_w_0())
                    .children(inline)
                    .when(active, |line| line.child(TabPlace::Below.wrap(controls))),
            )
            .when(stacked, |footer| {
                footer.child(
                    div()
                        .flex()
                        .h(px(bar))
                        .justify_end()
                        .items_center()
                        .children(below),
                )
            })
    }

    /// Header used when Data or Results lives in the right dock. The old lower
    /// bar remains available to the focused run reader, but normal workflow
    /// browsing keeps the Canvas and the dock on one row.
    pub(super) fn dock_bar(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let tab = self.lower_tab();
        let property_name = locale.label(Msg::Properties);
        let properties = button_base(theme, "right-properties-tab")
            .debug_selector(|| "right-properties-tab".into())
            .track_focus(&self.properties_trigger)
            .role(Role::Tab)
            .aria_label(property_name)
            .aria_selected(tab.is_none())
            .when(tab.is_none(), |button| button.bg(rgb(theme.selection)))
            .when(tab.is_none(), |button| {
                button.font_weight(FontWeight::SEMIBOLD)
            })
            .px(px(metrics::SPACE_12))
            .h(px(adaptive::PANEL_HEAD))
            .flex_none()
            .child(Icon::Properties.glyph(if tab.is_none() {
                theme.ink
            } else {
                theme.muted
            }))
            .child(property_name)
            .on_click(cx.listener(|s, _, w, c| s.show_properties_dock(w, c)));
        div()
            .id("right-panel-tabs")
            .debug_selector(|| "right-panel-tabs".into())
            .role(Role::TabList)
            .aria_label(locale.label(Msg::Source("Right panel", "Bảng bên phải")))
            .key_context("PanelHeader")
            .flex()
            .items_center()
            .h(px(adaptive::PANEL_HEAD))
            .flex_none()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(properties)
            .child(self.lower_tabs(false, theme, cx))
            .child(div().flex_1())
            .child(self.panel_toggle(Panel::Properties, true, theme, cx))
    }

    pub(super) fn show_properties_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lower_tab().is_some() {
            self.close_lower(window, cx);
        }
        if !self.workbench.pref(crate::workbench::Side::Right).open {
            let (w, h) = adaptive::viewport(window);
            self.accept_layout(
                self.workbench
                    .toggle_panel(crate::workbench::Side::Right, w, h),
            );
        }
        self.focus_properties_entry(window, cx);
        cx.notify();
    }

    pub(super) fn dock_panel_content(
        &self,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(tab) = self.lower_tab() else {
            return div().size_full();
        };
        div()
            .id("right-panel-content")
            .debug_selector(|| "right-panel-content".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .child(self.dock_bar(theme, cx))
            .child(self.lower_view(tab, width, theme, cx))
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
        let head = results.map(|results| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .px_4()
                .gap_2()
                .min_h(px(results_sheet::HEAD))
                .border_b_1()
                .border_color(rgb(theme.border))
                .when(width < 520., |head| head.flex_col().items_start().py_2())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .map(|line| {
                            if width < 520. {
                                line.w_full()
                            } else {
                                line.flex_1()
                            }
                        })
                        .child(self.run_outcome(results, theme))
                        .when(results.page == results::Page::Results, |line| {
                            line.children(self.selection_pin(theme, cx))
                        }),
                )
                .child(self.results_pages(results, theme, cx))
        });
        let body = match self.data_page_view(width, theme, cx) {
            Some(data) => data,
            None => self.results_body(width, theme, cx),
        };
        div()
            .id("lower-panel")
            .debug_selector(|| "lower-panel".into())
            .role(Role::Group)
            .aria_label(self.locale.label(NAMES[tab as usize]))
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
            .border_t_1()
            .border_color(rgb(theme.border))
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
