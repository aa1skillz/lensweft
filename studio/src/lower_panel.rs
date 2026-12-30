//! The tabs and the sheets of the right panel beside the workflow.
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

pub(super) const NAMES: [Msg; 3] = [Msg::Properties, Tab::Data.name(), Tab::Results.name()];
pub(super) const COMPACT_RESULTS_WIDTH: f32 = 220.;

/// Which tabs in the head of the panel say their name beside the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TabNames {
    #[default]
    All,
    /// The head has no room for three names, so only the open one says its own.
    /// The one with the keyboard has its name below it, over the panel: a name
    /// inside would move the others away from a press that has just begun.
    Open(Option<usize>),
}

const TAB: f32 = adaptive::TOGGLE;
const NAME_IDS: [&str; 3] = ["properties-title", "dock-data-title", "dock-results-title"];
/// Around a name: the icon, the gap after it, the ends and the outline.
const TAB_ROOM: f32 = metrics::GLYPH + 4. + 2. * 7. + 2.;
/// Room for the ring of one tab beside the ground of the next.
const TAB_GAP: f32 = 3.;

impl TabNames {
    fn fit(panel: f32, names: [f32; 3], keyed: Option<usize>) -> Self {
        let tabs = names.iter().map(|name| name + TAB_ROOM).sum::<f32>() + 2. * TAB_GAP;
        let toggle = adaptive::TOGGLE + metrics::SPACE_4;
        if tabs + toggle + 2. * adaptive::TOGGLE_INSET <= panel {
            Self::All
        } else {
            Self::Open(keyed)
        }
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

/// On the icon of a tab: something waits behind it.
fn mark_dot(theme: Theme) -> Div {
    div()
        .absolute()
        .left(px(19.))
        .top(px(5.))
        .size(px(6.))
        .rounded_full()
        .bg(rgb(theme.accent))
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

    pub(super) fn dock_stops(&self) -> [&FocusHandle; 3] {
        [
            &self.dock_properties_tab,
            &self.sheet.tabs[0],
            &self.sheet.tabs[1],
        ]
    }

    /// Settled before a frame is built, where the window is at hand.
    pub(super) fn fit_dock_tabs(&self, shell: &Shell, window: &Window) {
        let keyed = window
            .last_input_was_keyboard()
            .then(|| {
                self.dock_stops()
                    .iter()
                    .position(|tab| tab.is_focused(window))
            })
            .flatten();
        let panel = shell.layout.panel(Side::Right).size as f32;
        self.tab_names
            .set(TabNames::fit(panel, shell.tab_names, keyed));
    }

    /// Properties, Data and Results: in the head of the open panel, or as
    /// icons in the corner of the canvas while it is closed.
    pub(super) fn dock_tabs(
        &self,
        opened: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let checking = self.check_open();
        let open = self.lower_tab().filter(|_| opened && !checking);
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
        let mut data_hint = locale.label(super::shell_bar::DATA_HINT).to_owned();
        let keys = palette::Command::Data.shortcut();
        if !keys.is_empty() {
            data_hint = format!("{data_hint} · {keys}");
        }
        let stop_first = locale.label(super::shell_bar::STOP_FIRST);
        let new_results = locale.label(Msg::Source("New results", "Kết quả mới"));
        let results_hint = if unread {
            format!("{new_results} · {results_hint}")
        } else {
            results_hint
        };
        let stops = self.dock_stops();
        // None while the list of Check stands in for Properties.
        let chosen = match open {
            None => (opened && !checking).then_some(0),
            Some(tab) => Some(tab as usize + 1),
        };
        let tagged = match self.tab_names.get() {
            TabNames::All => None,
            TabNames::Open(keyed) => keyed,
        };
        let says = |index: usize| {
            opened
                && match self.tab_names.get() {
                    TabNames::All => true,
                    TabNames::Open(_) => chosen == Some(index),
                }
        };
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
                .h(px(TAB))
                .min_w(px(TAB))
                .px(px(7.))
                .gap(px(4.))
                .flex_none()
                .justify_center()
                // The same slot for each icon, so every tab has one shape.
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .size(px(metrics::GLYPH))
                        .items_center()
                        .justify_center()
                        .child(glyph(ink)),
                )
                .when(says(index), |button| {
                    let heading = NAME_IDS[index];
                    // The narrowest panel cuts even the one name.
                    button.flex_shrink(1.).child(
                        div()
                            .min_w_0()
                            .truncate()
                            .debug_selector(move || heading.into())
                            .font_weight(FontWeight::MEDIUM)
                            .when(!selected, |name| name.text_color(rgb(theme.muted)))
                            .child(name),
                    )
                })
                .when(tagged == Some(index) && !says(index), |button| {
                    let heading = NAME_IDS[index];
                    let tag = div()
                        .debug_selector(move || heading.into())
                        .absolute()
                        .top(px(TAB + 6.))
                        .right_0()
                        .px(px(9.))
                        .py(px(6.))
                        .rounded(px(metrics::CARD_RADIUS))
                        .shadow(theme.lifted())
                        .bg(rgb(theme.workspace))
                        .text_size(px(metrics::CAPTION))
                        .line_height(px(metrics::CAPTION_LINE))
                        .whitespace_nowrap()
                        .child(name);
                    button.child(gpui::deferred(tag))
                })
                // The ground alone is too faint to say which one is open.
                .when(selected, |button| {
                    button.bg(rgb(theme.selection)).child(
                        div()
                            .debug_selector(|| "open-tab-line".into())
                            .absolute()
                            .left(px(7.))
                            .right(px(7.))
                            .bottom(px(2.))
                            .h(px(2.))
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
        // Closed, the panel still says that there is a step to look at.
        let waiting =
            !opened && { self.document.editable() }.is_some_and(|draft| draft.selected.is_some());
        let properties = face(
            0,
            "right-properties-tab",
            chosen == Some(0),
            |ink| adjustments(ink).into_any_element(),
            if waiting {
                locale.label(Msg::Source("A step is chosen", "Đang chọn một bước"))
            } else {
                ""
            },
        )
        .when(waiting, |face| {
            face.child(mark_dot(theme).debug_selector(|| "r4-properties-selected-dot".into()))
        })
        .when(!waits, |button| {
            in_memory_run::pressed(button, cx, move |s, w, c| {
                if opened {
                    s.show_properties_dock(w, c);
                } else {
                    s.toggle_panel(Panel::Properties, w, c);
                }
            })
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
                mark_dot(theme)
                    .id("results-mark")
                    .debug_selector(|| "results-mark".into()),
            )
        })
        .when(!waits, |button| {
            in_memory_run::pressed(button, cx, |s, w, c| s.show_tab(Tab::Results, w, c))
        });
        div()
            .id("right-panel-tabs")
            .debug_selector(move || {
                if opened {
                    "right-panel-tabs".into()
                } else {
                    "closed-panel-tabs".into()
                }
            })
            .role(Role::TabList)
            .aria_orientation(gpui::Orientation::Horizontal)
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
                    "left" | "up" => (index + 2) % 3,
                    "right" | "down" => (index + 1) % 3,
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
            .min_w(px(3. * TAB + 2. * TAB_GAP))
            .items_center()
            .gap(px(TAB_GAP))
            .child(properties)
            .child(
                div()
                    .id("lower-tabs")
                    .debug_selector(|| "lower-tabs".into())
                    .flex()
                    .min_w(px(2. * TAB + TAB_GAP))
                    .gap(px(TAB_GAP))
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
            // The tabs stand at the edge that stays when the panel gets wider,
            // so another tab does not move away from under the pointer.
            .justify_end()
            .gap(px(metrics::SPACE_4))
            .child(self.dock_heading(if self.check_open() {
                check::TITLE
            } else {
                NAMES[self.lower_tab().map_or(0, |tab| tab as usize + 1)]
            }))
            .child(self.dock_tabs(true, theme, cx))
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
