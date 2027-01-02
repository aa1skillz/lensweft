//! The tabs of the left panel, the head of Properties, and Results below the
//! workflow.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use crate::workbench::{Side, m};
use gpui::{AnimationExt as _, SpringAnimation, SpringConfig, SpringPlayback};
use std::time::Duration;

/// What follows the chosen step, and can be pinned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Data,
    Results,
}

pub(super) const RESULTS: Msg = Msg::Source("Results", "Kết quả");
pub(super) const COMPACT_RESULTS_WIDTH: f32 = 220.;

const TAB: f32 = adaptive::TOGGLE;
/// How long the content stays for the way down.
const LEAVES: Duration = Duration::from_millis(200);
/// It is there after about 160 ms and never goes past its place.
const RISE: SpringConfig = SpringConfig::new(1700., 82.5, 1.);

/// On the icon of a panel: something waits behind it.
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
    /// Data is the open tab of the left panel, and the panel stood on the
    /// screen when the window was last drawn.
    pub(super) fn data_shows(&self) -> bool {
        let layout = { self.presentation() }.solve_r4(self.last_width, self.last_height);
        self.data_open() && matches!(layout.panel(Side::Left).mode, Mode::Docked | Mode::Overlay)
    }

    pub(super) fn data_in_sight(&self, window: &Window) -> bool {
        self.data_open() && self.show_panel(Panel::Actions, window)
    }

    /// The keyboard is in Data or in Results, so the keys that change the
    /// chosen step have nothing to do.
    pub(super) fn results_have_keys(&self, window: &Window, cx: &App) -> bool {
        self.data_has_keys(window, cx) || self.sheet.panel.contains_focused(window, cx)
    }

    pub(super) fn data_has_keys(&self, window: &Window, cx: &App) -> bool {
        self.data_open() && self.panel_focus[Panel::Actions as usize].contains_focused(window, cx)
    }

    /// The left panel, docked or over the workflow, with the tab that is open.
    pub(super) fn bring_left(&mut self, window: &Window) {
        if !self.show_panel(Panel::Actions, window) {
            let (width, height) = adaptive::viewport(window);
            let next = self.workbench.toggle_panel(Side::Left, width, height);
            self.cancel_resize();
            self.accept_layout(next);
            self.drawer_from = None;
        }
    }

    /// Actions in the left panel. False when a value in Data has to be
    /// repaired first.
    pub(super) fn show_actions_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.data_open() && self.saved_value_holds(w, cx) {
            return false;
        }
        self.close_data();
        true
    }

    fn choose_left_tab(&mut self, data: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_inline(w, cx) || self.list_waits(cx) {
            return;
        }
        if data {
            if !self.data_in_sight(w) {
                self.bring_data(w, cx);
            }
        } else if self.show_actions_tab(w, cx) {
            self.bring_left(w);
            w.focus(&self.actions_tab, cx);
        }
        cx.notify();
    }

    /// Results go back to their bar, and the workflow has the keyboard.
    pub(super) fn close_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.sheet.results) {
            return;
        }
        if self
            .workbench
            .drag
            .is_some_and(|drag| drag.side == Side::Bottom)
        {
            self.cancel_resize();
        }
        if self.sheet.glides && !cx.reduce_motion() {
            self.sheet.leaving = Some(cx.spawn(async move |studio, cx| {
                cx.background_executor().timer(LEAVES).await;
                let _ = studio.update(cx, |s, cx| {
                    s.sheet.leaving = None;
                    cx.notify();
                });
            }));
        }
        let edge = self.separators[Side::Bottom as usize].is_focused(window);
        if edge || self.sheet.panel.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Escape goes up one level. False when there is nothing to close here.
    pub(super) fn dismiss_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_clearing(window, cx) {
            return true;
        }
        if self.data_has_keys(window, cx) {
            if self.dismiss_data(window, cx) {
                return true;
            }
            // Over the workflow the panel itself is what lies on top.
            if self.workbench.drawer.is_none() && !self.saved_value_holds(window, cx) {
                window.focus(&self.focus, cx);
                return true;
            }
            return self.workbench.drawer.is_none();
        }
        let edge = self.separators[Side::Bottom as usize].is_focused(window);
        if !self.sheet.results || !edge && !self.sheet.panel.contains_focused(window, cx) {
            return false;
        }
        if !self.dismiss_run_list_page(window, cx) {
            self.close_results(window, cx);
        }
        true
    }

    /// The bar opens Results and closes them again.
    pub(super) fn toggle_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_memory.is_some() {
            self.leave_run(window, cx);
        }
        if self.in_memory.is_some() || !self.leave_inline(window, cx) {
            return;
        }
        if self.sheet.results {
            self.close_results(window, cx);
            window.focus(&self.sheet.bar, cx);
        } else {
            self.open_results(window, cx);
        }
    }

    /// F6 goes round the parts of the window that are on the screen, in the
    /// order in which Tab reaches them.
    pub(super) fn next_region(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        // What lies over the workflow keeps the keyboard.
        if self.workbench.drawer.is_some() || !self.leave_inline(w, cx) || self.blocked(cx) {
            return;
        }
        let shows = |panel| self.show_panel(panel, w);
        let regions = [
            shows(Panel::Actions),
            true,
            shows(Panel::Properties),
            self.sheet.bar.is_rendered(w),
        ];
        let here = [
            self.panel_focus[Panel::Actions as usize].contains_focused(w, cx),
            false,
            self.panel_focus[Panel::Properties as usize].contains_focused(w, cx)
                || self.step_form_has_keys(w, cx),
            self.sheet.panel.contains_focused(w, cx),
        ];
        // The bar on top belongs to no part, so F6 begins with the workflow.
        let at = here.iter().position(|here| *here).unwrap_or(1);
        let step = if back { regions.len() - 1 } else { 1 };
        let next = (1..=regions.len())
            .map(|far| (at + far * step) % regions.len())
            .find(|next| regions[*next]);
        match next {
            Some(0) if self.data_open() => w.focus(&self.sheet.data_tab, cx),
            Some(0) => w.focus(&self.actions_tab, cx),
            Some(1) => self.focus_step_in_view(w, cx),
            Some(2) => self.focus_properties_entry(w, cx),
            _ => self.focus_results(w, cx),
        }
        cx.notify();
    }

    /// There is something to open: a run, or the list of earlier ones. That
    /// list also says so when it is empty, and has its own settings.
    pub(super) fn results_can_open(&self) -> bool {
        self.results.is_some() || self.has_run_list()
    }

    /// What Results take below the canvas. None: they have no place now.
    pub(super) fn results_room(&self) -> Option<i32> {
        self.document.editable()?;
        if self.run_needs_a_list() {
            let height = self.results_height().max(240);
            // A short list takes no more of the workflow than it needs.
            return Some(self.run_list_height().map_or(height, |all| all.min(height)));
        }
        if self.sheet.results {
            return Some(self.results_height());
        }
        // A run that goes on has its line, the first one too.
        if self.progress_beside() && !self.stepping_beside() {
            return Some(m::RESULTS_BAR);
        }
        // Before the first run there is nothing to say, so nothing stands here.
        let says = self.results.is_some() || self.ran_before();
        (!self.workbench.focus && says).then_some(m::RESULTS_BAR)
    }

    /// Actions and Data, in the head of the open panel.
    pub(super) fn left_tabs(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let data = self.data_open();
        let waits = self.in_memory.is_some();
        let stops = [&self.actions_tab, &self.sheet.data_tab];
        let face = |index: usize, id: &'static str, name: Msg, tip: String| {
            let selected = (index == 1) == data;
            let name = locale.label(name);
            let tab = button_base(theme, id)
                .debug_selector(move || id.into())
                .track_focus(stops[index])
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(selected)
                // The open one needs no words for what stands below it.
                .when(!selected, |tab| tab.tooltip(rail::status_tip(theme, &tip)))
                .relative()
                .h(px(TAB))
                .px(px(9.))
                .min_w_0()
                .justify_center()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(rgb(if selected { theme.ink } else { theme.muted }))
                        .child(name),
                )
                .when(!selected && !waits, |tab| {
                    tab.hover(move |tab| tab.bg(rgb(theme.hover)))
                })
                .when(waits, |tab| {
                    tab.cursor_default().tab_stop(false).opacity(0.65)
                });
            if waits {
                tab
            } else {
                in_memory_run::pressed(tab, cx, move |s, w, c| s.choose_left_tab(index == 1, w, c))
            }
        };
        let mut data_tip = locale.label(super::shell_bar::DATA_HINT).to_owned();
        let keys = palette::Command::Data.shortcut();
        if !keys.is_empty() {
            data_tip = format!("{data_tip} · {keys}");
        }
        let actions_tip = locale.label(Msg::Source(
            "Everything that a step can do",
            "Mọi việc mà một bước có thể làm",
        ));
        div()
            .id("left-panel-tabs")
            .debug_selector(|| "left-panel-tabs".into())
            .role(Role::TabList)
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_label(locale.label(Msg::Source("Left panel", "Bảng bên trái")))
            .key_context("PanelHeader")
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                if waits || e.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let tabs = [&s.actions_tab, &s.sheet.data_tab];
                let Some(at) = tabs.iter().position(|tab| tab.is_focused(w)) else {
                    return;
                };
                let next = match e.keystroke.key.as_str() {
                    "left" | "up" | "right" | "down" => 1 - at,
                    "home" => 0,
                    "end" => 1,
                    _ => return,
                };
                w.focus(tabs[next], c);
                w.prevent_default();
                c.stop_propagation();
                c.notify();
            }))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(2.))
            .child(face(0, "actions-tab", Msg::Actions, actions_tip.into()))
            .child(face(1, "data-tab", data_page::TITLE, data_tip))
    }

    /// Data on the ground of the canvas, while the left panel is closed.
    pub(super) fn closed_data_button(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let name = self.locale.label(data_page::TITLE);
        let button = button_base(theme, "data-tab")
            .debug_selector(|| "data-tab".into())
            .track_focus(&self.sheet.data_tab)
            .key_context("PanelHeader")
            .aria_label(name)
            .tooltip(rail::status_tip(theme, name))
            .size(px(TAB))
            .flex_none()
            .justify_center()
            .hover(move |button| button.bg(rgb(theme.hover)))
            .child(Icon::Table.glyph(theme.muted));
        in_memory_run::pressed(button, cx, |s, w, c| s.choose_left_tab(true, w, c))
    }

    /// Closed, Properties still say that there is a step to look at.
    pub(super) fn waiting_step_dot(&self, theme: Theme) -> Option<Div> {
        let draft = self.document.editable()?;
        draft.selected.as_ref()?;
        Some(mark_dot(theme).debug_selector(|| "r4-properties-selected-dot".into()))
    }

    /// The head of the right panel: what it is about, and the button that
    /// closes it. There is one heading and no second one below it.
    pub(super) fn properties_head(
        &self,
        title: impl IntoElement,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .debug_selector(|| "properties-head".into())
            .key_context("PanelHeader")
            .flex()
            .flex_none()
            .items_start()
            .gap_1()
            .min_h(px(adaptive::PANEL_HEAD))
            .pl_3()
            .pr(px(adaptive::TOGGLE_INSET))
            // The name stands on one line with the tabs of the left panel.
            .pt(px((adaptive::PANEL_HEAD - adaptive::TOGGLE) / 2.))
            .pb_1()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .justify_center()
                    .min_w_0()
                    .min_h(px(adaptive::TOGGLE))
                    .child(title),
            )
            .child(self.panel_toggle(Panel::Properties, true, theme, cx))
    }

    /// Choosing a row manually pins this panel. Unpin to resume following
    /// the selected step, leaving the other panel's preference alone.
    pub(super) fn selection_pin(
        &self,
        tab: Tab,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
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
        let id = match tab {
            Tab::Data => "data-follow",
            Tab::Results => "results-follow",
        };
        let pin = Parts::new(theme, Density::Compact)
            .action(id, Button::Icon, name)
            .debug_selector(move || id.into())
            .aria_toggled(toggled(pinned))
            .aria_description(tip)
            .tooltip(rail::status_tip(theme, tip))
            .track_focus(&self.sheet.pins[tab as usize])
            .flex_none()
            .when(pinned, |pin| pin.bg(rgb(theme.selection)))
            .child(Icon::Pin.glyph(ink).when(!pinned, |glyph| {
                glyph.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.125)))
            }));
        Some(in_memory_run::pressed(pin, cx, move |s, w, c| {
            s.pin_selection(tab, w, c);
        }))
    }

    /// Pins what is chosen, or lets it follow the chosen step again.
    pub(super) fn pin_selection(&mut self, tab: Tab, w: &mut Window, cx: &mut Context<Self>) {
        let pinned = !self.sheet.follow[tab as usize];
        if pinned && self.saved_value_holds(w, cx) {
            return;
        }
        self.sheet.follow[tab as usize] = pinned;
        if pinned
            && let Some(step) = self
                .document
                .editable()
                .filter(|draft| draft.additional_steps.is_empty())
                .and_then(|draft| draft.selected.clone())
        {
            self.follow_step(&step, w, cx);
        }
        cx.notify();
    }

    /// Results below the canvas: one quiet line, or the line with what the run
    /// gave under it. The canvas has its new size at once, and only the sheet
    /// moves.
    pub(super) fn results_dock(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let area = shell.layout.results;
        if area.h <= 0 {
            return None;
        }
        let bar = m::RESULTS_BAR as f32;
        let open = self.sheet.results && area.h > m::RESULTS_BAR;
        let width = area.w as f32;
        if open {
            self.sheet.height.set(area.h);
        }
        let drawn = open || self.sheet.leaving.is_some();
        let high = if drawn {
            self.sheet.height.get() as f32
        } else {
            bar
        };
        let sheet = div()
            .id("results-dock")
            .debug_selector(|| "results-dock".into())
            .role(Role::Group)
            .aria_label(self.locale.label(RESULTS))
            .track_focus(&self.sheet.panel)
            .occlude()
            .absolute()
            .left_0()
            .bottom_0()
            // Closed, it is no wider than its words.
            .map(|sheet| match drawn {
                true => sheet.right_0(),
                false => sheet.max_w_full(),
            })
            .overflow_hidden()
            .rounded(px(metrics::CARD_RADIUS))
            .shadow(theme.floats())
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(high))
                    .min_w_0()
                    .children(self.sheet_threads(open, theme))
                    .child(self.results_head(open, width, shell, theme, cx))
                    .when(drawn, |sheet| {
                        sheet.child(self.results_body(width, theme, cx))
                    }),
            );
        let sheet = match open {
            true => self.full_view_key(sheet, cx),
            false => sheet,
        };
        let resizes = self
            .workbench
            .drag
            .is_some_and(|drag| drag.side == Side::Bottom);
        let rise = SpringAnimation::new(RISE)
            .to(if open { 1. } else { 0. })
            .playback(if resizes || !self.sheet.glides {
                SpringPlayback::Completed
            } else {
                SpringPlayback::Running
            });
        let sheet = sheet.with_spring("results-rise", rise, move |sheet, at: f32| {
            sheet.h(px(bar + (high - bar) * at.clamp(0., 1.)))
        });
        Some(
            div()
                .relative()
                .flex_none()
                .h(px(area.h as f32))
                .child(sheet)
                .when(open, |dock| dock.child(self.results_separator(area.h, cx)))
                .into_any_element(),
        )
    }

    /// The one line that stays: the answer first, then how the run went.
    fn results_head(
        &self,
        open: bool,
        width: f32,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let line = div()
            .id("results-bar")
            .debug_selector(|| "results-bar".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .w_full()
            .h(px(m::RESULTS_BAR as f32))
            .pl(px(results::INSET))
            .pr(px(4.));
        let Some(results) = self.results.as_ref() else {
            // Nothing ran yet, or only runs of another day can be looked at.
            let can = self.results_can_open();
            let words = match (open, can) {
                (true, _) => say("Earlier runs", "Lượt chạy trước").to_owned(),
                (_, true) => match (self.last_run_told(), self.no_run_told()) {
                    (Some(told), _) => told,
                    (None, Some(_)) => say("Earlier runs", "Lượt chạy trước").to_owned(),
                    (None, None) => {
                        say("Not run yet. Earlier runs", "Chưa chạy. Lượt chạy trước").into()
                    }
                },
                _ if self.no_run_told().is_some() => say(
                    "What a run gives shows here",
                    "Kết quả của lượt chạy hiện ở đây",
                )
                .to_owned(),
                _ => say("Not run yet", "Chưa chạy").to_owned(),
            };
            let name = locale.label(RESULTS);
            let line = line
                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                .child(
                    div()
                        .id("results-none")
                        .debug_selector(|| "results-none".into())
                        .role(Role::Status)
                        .aria_label(words.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .child(words),
                );
            return if can {
                self.results_press(line, open, name.into(), theme, cx)
            } else {
                line
            };
        };
        let spoken = format!("{}. {}", results.answer(locale), results.heading(locale));
        let timeline = self.strip_width(shell).is_some()
            && self
                .results_summary()
                .is_some_and(|summary| summary.has_marks());
        let line = line
            .when(open, |line| {
                line.child(self.result_tabs(
                    results,
                    !timeline && !self.canvas_run_active(),
                    theme,
                    cx,
                ))
            })
            .map(|line| {
                if open
                    && !self.canvas_run_active()
                    && (results.page == results::Page::Earlier
                        || results.status() != in_memory_run::ExecutionStatus::Succeeded)
                {
                    line.child(div().flex_1())
                } else {
                    line.child(self.run_outcome(results, open, width, theme, cx))
                }
            });
        let line = line.when(open, |line| {
            use results::results_menu::SheetMenu;
            let output = results.page == results::Page::Results;
            // An earlier comparison still owns its workbook after a failed run.
            let save = (output
                && (results.status() == in_memory_run::ExecutionStatus::Succeeded
                    || matches!(results.item, Some(results::Item::Previous(_)))
                    || self.result_export.active.is_some()))
            .then(|| self.sheet_menu(results, SheetMenu::Export, width, theme, cx))
            .flatten();
            line.children(save)
                .children(self.sheet_menu(results, SheetMenu::View, width, theme, cx))
                .children(self.full_view_button(results, theme, cx))
        });
        self.results_press(line, open, spoken, theme, cx)
    }

    /// The whole closed line opens Results. Open, only its button closes them.
    fn results_press(
        &self,
        line: Stateful<Div>,
        open: bool,
        spoken: String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let waits = self.in_memory.is_some() && !self.can_leave_run();
        let name = locale.label(if open {
            Msg::Source("Close Results", "Đóng Kết quả")
        } else {
            Msg::Source("Open Results", "Mở Kết quả")
        });
        let icon = if open {
            Icon::Expanded
        } else {
            Icon::Collapsed
        };
        let glyph = icon.glyph(theme.muted).when(!open, |glyph| {
            glyph.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.75)))
        });
        let toggle = Parts::new(theme, Density::Compact)
            .action("results-toggle", Button::Icon, name)
            .debug_selector(|| "results-toggle".into())
            .aria_expanded(open)
            .aria_description(spoken)
            .tooltip(commands::tip(theme, name))
            .track_focus(&self.sheet.bar)
            .flex_none()
            .child(glyph);
        let toggle = if waits {
            toggle.tab_stop(false).cursor_default().opacity(0.65)
        } else {
            in_memory_run::pressed(toggle, cx, |s, w, c| {
                // The line behind it would do it once more.
                c.stop_propagation();
                s.toggle_results(w, c);
            })
        };
        line.when(!open && !waits, |line| {
            line.cursor_pointer()
                .hover(move |line| line.bg(rgb(theme.hover)))
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(cx.listener(|s, _, w, c| s.toggle_results(w, c)))
        })
        .child(toggle)
    }
}
