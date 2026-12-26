//! Data and Results: two tabs of one panel under the workflow. Closed, both
//! names stay in the corner of the flowchart. Enlarged, the panel lies over it.
use super::*;
use crate::ui::parts::{Button, Density, Parts};

/// The names of the pages of Results stand in the line of the tabs from here.
const PAGES: f32 = 820.;
/// A canvas from this width has room for both names beside its own buttons.
pub(super) const BESIDE_BUTTONS: i32 = 560;
const CHIP: f32 = 1100.;
const CORNER_HEIGHT: f32 = metrics::BUTTON;
/// The corner, its inset from the canvas edge and clearance above it.
const CORNER: f32 = CORNER_HEIGHT + 2. * metrics::SPACE_8;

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

    /// Results or Data lies over the workflow.
    pub(super) fn page_open(&self) -> bool {
        self.lower_is_full() && self.lower_tab().is_some()
    }

    /// The tab that is open under the workflow, with the workflow above it.
    pub(super) fn lower_split(&self) -> Option<Tab> {
        // A drawer would lie over it.
        let there = !self.lower_is_full() && self.workbench.drawer.is_none();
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
                    || self.sheet.edge.is_focused(window)))
    }

    pub(super) fn close_lower(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_value_holds(window, cx) {
            return;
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
            Tab::Data if self.data_open() => self.workbench.drawer = None,
            Tab::Data => self.toggle_data(window, cx),
            Tab::Results => self.open_results(window, cx),
        }
        cx.notify();
    }

    fn lower_tabs(&self, in_corner: bool, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let open = { self.lower_tab() }
            .filter(|_| self.lower_is_full() || self.workbench.drawer.is_none());
        let waits = self.in_memory.is_some() && !self.can_leave_run();
        let mark = { self.results.as_ref() }.filter(|_| self.in_memory.is_none());
        let mark = mark.map(|last| (last.status().tone(theme), last.heading(locale)));
        let last = mark.as_ref().map(|(_, words)| {
            let last = locale.label(Msg::Source("Last run", "Lượt chạy gần nhất"));
            format!("{last}: {words}")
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
            let face = if in_corner {
                button_base(theme, id)
                    .h_full()
                    .px_2()
                    .text_color(rgb(theme.ink))
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(move |style| style.bg(rgb(theme.selection)))
            } else {
                run_rows::strip_tab(theme, id, on)
            };
            face.debug_selector(move || id.into())
                .track_focus(&self.sheet.tabs[tab as usize])
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(on)
                .tooltip(rail::status_tip(theme, &words))
                .aria_description(words)
                .flex_none()
                .gap(px(8.))
                .child(name)
                .when(waits, |tab| tab.cursor_default())
                .when(!waits, |face| {
                    face.key_context("ActivateChoice")
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.show_tab(tab, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| s.show_tab(tab, w, c)))
                })
        };
        let results = tab(Tab::Results, "lower-results").when_some(mark, |tab, (tone, words)| {
            tab.child(
                div()
                    .id("results-mark")
                    .debug_selector(|| "results-mark".into())
                    .role(Role::Label)
                    .aria_label(words)
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .bg(rgb(tone)),
            )
        });
        div()
            .id("lower-tabs")
            .debug_selector(|| "lower-tabs".into())
            .role(Role::TabList)
            .aria_label(locale.label(Msg::Source("Data and results", "Dữ liệu và kết quả")))
            .flex()
            .flex_none()
            .h_full()
            .when(in_corner, |tabs| tabs.items_center())
            .child(tab(Tab::Data, "lower-data"))
            .when(in_corner, |tabs| {
                tabs.child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(metrics::GLYPH))
                        .bg(rgb(theme.border)),
                )
            })
            .child(results)
    }

    /// The room below the last row of Steps, where the closed panel's pill
    /// would otherwise cover it.
    pub(super) fn under_steps(&self) -> f32 {
        match self.lower_split() {
            Some(_) => 12.,
            None => CORNER,
        }
    }

    /// Both names, where the panel opens.
    pub(super) fn lower_corner(&self, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        let there = self.document.editable().is_some()
            && self.in_memory.is_none()
            // It would lie over a drawer and take its clicks and its wheel.
            && self.workbench.drawer.is_none()
            && self.lower_split().is_none();
        there.then(|| {
            div()
                // Delete and the like are for the steps, not for these names.
                .key_context("PanelHeader")
                .occlude()
                .h(px(CORNER_HEIGHT))
                .px_1()
                .rounded(px(metrics::CARD_RADIUS))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .bg(rgb(theme.workspace))
                .shadow_sm()
                .child(self.lower_tabs(true, theme, cx))
        })
    }

    /// Whether the panel goes along with the chosen step, as a switch.
    fn follows(&self, theme: Theme, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let locale = self.locale;
        let draft = self.document.editable()?;
        let step = draft
            .selected
            .as_ref()
            .filter(|_| draft.additional_steps.is_empty())?;
        let (list, at) = draft.root().locate(step)?;
        let node = &list.nodes[at];
        let on = self.sheet.follow;
        let words = locale.label(match on {
            true => Msg::Source("Follows", "Theo bước"),
            false => Msg::Source("Follow", "Theo bước"),
        });
        let name = draft.localized_title(node, locale).to_owned();
        let tip = locale.label(match on {
            true => Msg::Source(
                "Shows what the chosen step has. Press to keep what is open.",
                "Hiện dữ liệu của bước đang chọn. Bấm để giữ nguyên phần đang mở.",
            ),
            false => Msg::Source(
                "Keeps what is open. Press to follow the chosen step.",
                "Đang giữ nguyên phần đang mở. Bấm để đi theo bước đang chọn.",
            ),
        });
        let chip = button_base(theme, "lower-follow")
            .debug_selector(|| "lower-follow".into())
            .role(Role::Switch)
            .aria_label(format!("{words} {name}"))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tooltip(rail::status_tip(theme, tip))
            .track_focus(&self.sheet.chip)
            .h(px(28.))
            .max_w(px(260.))
            .min_w_0()
            .px(px(10.))
            .gap(px(6.))
            .rounded_full()
            .when(on, |chip| chip.bg(rgb(theme.hover)))
            .when(!on, |chip| chip.opacity(0.7))
            .hover(move |chip| chip.bg(rgb(theme.selection)))
            .child(div().flex_none().text_color(rgb(theme.muted)).child(words))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            );
        Some(in_memory_run::pressed(chip, cx, |s, w, c| {
            s.sheet.follow = !s.sheet.follow;
            let step = s
                .document
                .editable()
                .and_then(|draft| draft.selected.clone());
            if let Some(step) = step {
                s.follow_step(&step, w, c);
            }
            c.notify();
        }))
    }

    /// The panel with its line of tabs, `width` wide.
    pub(super) fn lower_view(
        &self,
        tab: Tab,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let full = self.lower_is_full();
        let results = self.results.as_ref().filter(|_| tab == Tab::Results);
        let pages = results.map(|results| self.results_pages(results, theme, cx));
        let (pages, below) = match width >= PAGES {
            true => (pages, None),
            false => (None, pages.filter(|_| full)),
        };
        let (larger, icon) = match full {
            true => (
                say("Back under the workflow", "Về dưới quy trình"),
                Icon::Reduce,
            ),
            false => (say("Enlarge", "Phóng to"), Icon::Enlarge),
        };
        let close = say("Close", "Đóng");
        let push = |id: &'static str, words: &'static str, icon, focus: &FocusHandle| {
            parts
                .button(id, Button::Icon, words, Some(icon))
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(focus)
                .tooltip(commands::tip(theme, words))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(results_sheet::HEAD))
            .pl_2()
            .pr_2()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(self.lower_tabs(false, theme, cx))
            .child(match results {
                Some(results) => self.run_outcome(results, theme),
                None => div().flex_1().min_w_0(),
            })
            .children(pages)
            .when(
                !full && (width >= CHIP || (tab == Tab::Data && width >= 560.)),
                |head| head.children(self.follows(theme, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .when(!self.sheet.low, |head| {
                        head.child(in_memory_run::pressed(
                            push("lower-enlarge", larger, icon, &self.sheet.enlarge),
                            cx,
                            |s, w, c| s.enlarge_lower(w, c),
                        ))
                    })
                    .child(in_memory_run::pressed(
                        push("lower-close", close, Icon::Close, &self.sheet.close),
                        cx,
                        |s, w, c| s.close_lower(w, c),
                    )),
            );
        let body = match self.data_page_view(width, theme, cx) {
            Some(data) => data,
            None => self.results_body(width >= PAGES || full, width, theme, cx),
        };
        div()
            .id("lower-panel")
            .debug_selector(|| "lower-panel".into())
            .role(if full { Role::Main } else { Role::Group })
            .aria_label(locale.label(NAMES[tab as usize]))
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
            .rounded(px(metrics::CARD_RADIUS))
            .child(head)
            .children(below.map(|pages| {
                div()
                    .flex()
                    .flex_none()
                    .px_4()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(pages)
            }))
            .child(body)
    }
}
