//! The one bar above the workbench, and the message that appears over the
//! Canvas. Presentation only: every control runs an existing command.
use super::*;
use crate::catalog::Msg;
use adaptive::{TOGGLE, TOGGLE_INSET};
use commands::tip;
use palette::Command as Cmd;
use std::time::Duration;

const NOTICE_TIME: Duration = Duration::from_secs(6);
const GAP: f32 = 4.;
/// The ends of the bar stand above the edges of the sheets.
const EDGE: f32 = crate::workbench::m::GUTTER as f32;
const NOTICE_INSET: f32 = 12.;
/// What a message takes of the foot of the canvas.
pub(super) const NOTICE_ROOM: f32 = NOTICE_INSET + 48.;
/// Glyph, gap, both insets and borders around a caption.
const CAPTION_ROOM: f32 = metrics::GLYPH + 6. + 18. + 2.;
const ICON: f32 = 34.;
const TINY_EDGE: f32 = 6.;
const TINY_GAP: f32 = 2.;
const VIEW_FRAME: f32 = 6.;
const MENU_ICON: f32 = 26.;
pub(super) const STOP_FIRST: Msg = Msg::Source(
    "Stop the run before editing",
    "Dừng lượt chạy trước khi sửa",
);
const HOME: f32 = TOGGLE_INSET + TOGGLE;
/// Insets, mark for changes and arrow around the name on its button.
const NAME_FRAME: f32 = 60.;
/// Enough of the workflow name to know it by.
const NAME_MIN: f32 = 88.;
/// The name keeps this much in the narrowest windows.
const NAME_LEAST: f32 = 44.;
const ARROW: f32 = 14.;
const WORDS_MAX: f32 = 200.;

/// How much of the bar is spelled out. Every step keeps the same commands or
/// leaves them one key or one menu away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Detail {
    /// The name, views, Search, Check and Run. The rest stays in the menu, in
    /// Search and on its keys.
    Tiny,
    /// Icons without Undo and Redo.
    Slim,
    Icons,
    /// The views and Save are named; Check is an icon.
    Views,
    Full,
}

/// Widths measured from the actual text, one per level.
#[derive(Clone, Copy, Debug)]
pub(super) struct BarWidths {
    pub full: f32,
    pub views: f32,
    pub icons: f32,
    pub slim: f32,
    /// From here the views stand in the middle of the bar.
    pub centre: f32,
}

/// Measured captions, in DIP at the current text size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Captions {
    pub views: f32,
    pub check: f32,
    /// The longer of Save and Saved.
    pub save: f32,
    /// What is wrong with the file, and whether Save stands beside it.
    pub trouble: Option<(f32, bool)>,
    /// The way out of Focus, while it shows.
    pub exit: Option<f32>,
}

impl BarWidths {
    /// `end` is what the window buttons take at the right.
    pub(super) fn measure(text: Captions, end: f32) -> Self {
        let run = in_memory_run::EXECUTION_SLOT_WIDTH;
        let around = 2. * EDGE + 10. * GAP + 2. * 12. + end;
        let name = HOME + GAP + NAME_FRAME;
        let history = 2. * ICON + GAP + 1.;
        let views = text.views + 2. * CAPTION_ROOM + 2. + 4.;
        let exit = text.exit.map_or(0., |label| label + CAPTION_ROOM + GAP);
        let exit_icon = if exit > 0. { ICON + GAP } else { 0. };
        // Search, then Run or Stop.
        let right = ICON + run;
        // Trouble with the file takes its own room, never that of the name.
        let state = |save: f32| {
            text.trouble.map_or(save, |(words, saves)| {
                words_room(words) + if saves { save + GAP } else { 0. }
            })
        };
        let named =
            around + name + NAME_MIN + state(save_slot(text.save)) + history + views + right;
        // Two views, then Check.
        let icons = 2. * ICON + 8. + ICON;
        let slim = around + name + NAME_LEAST + state(ICON) + icons + right + exit_icon;
        let tools = text.check + CAPTION_ROOM + exit;
        let left = name + NAME_MIN + state(save_slot(text.save)) + history + 5. * GAP;
        // The middle is that of the window, so the window buttons count here.
        let side = left.max(right + tools + 5. * GAP + end);
        Self {
            centre: 2. * (side + EDGE + 12.) + views,
            full: named + tools,
            views: named + ICON + exit,
            icons: slim + history,
            slim,
        }
    }

    pub(super) fn detail(self, width: f32) -> Detail {
        if width >= self.full {
            Detail::Full
        } else if width >= self.views {
            Detail::Views
        } else if width >= self.icons {
            Detail::Icons
        } else if width >= self.slim {
            Detail::Slim
        } else {
            Detail::Tiny
        }
    }
}

/// Save, Saved and the like share one place, so what follows stays put.
pub(super) fn save_slot(caption: f32) -> f32 {
    caption + 22.
}

/// Words about the file with their insets. Longer ones are cut.
fn words_room(caption: f32) -> f32 {
    (caption + 20.).min(WORDS_MAX)
}

/// How the narrowest bar shows the state of the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum StateRoom {
    /// The mark on the name, the notice and the bar about the file remain.
    #[default]
    None,
    /// Save, and a sign with the words for a screen reader and on hover.
    Icons,
    Words,
}

/// Narrowest window that shows Search beside a readable start of the name.
pub(super) fn has_search(width: f32, exit: bool) -> bool {
    width >= 340. + if exit { ICON + GAP } else { 0. }
}

/// Everything on the narrowest bar without the state of the file.
const TINY: f32 = 396.;

pub(super) fn state_room(width: f32, text: Captions) -> StateRoom {
    let exit = text.exit.map_or(0., |_| ICON + GAP);
    let (words, icons) = text.trouble.map_or((0., ICON), |(words, saves)| {
        let save = if saves { ICON + GAP } else { 0. };
        (words_room(words) + save, ICON + save)
    });
    // Everything else on the narrowest bar, with the shortest name.
    let rest = TINY + exit;
    if width >= rest + words.max(ICON) {
        StateRoom::Words
    } else if width >= rest + icons {
        StateRoom::Icons
    } else {
        StateRoom::None
    }
}

/// The latest message, shown once over the Canvas.
#[derive(Default)]
pub(super) struct Toast {
    seen: Option<(u64, SharedString, bool)>,
    pub(super) hidden: bool,
}

/// Two masks of one size, one over the other. The colour of the wing belongs
/// to the logo alone.
pub(super) fn bird(side: f32, theme: Theme) -> Div {
    let part = |icon: Icon, ink| icon.glyph(ink).absolute().inset_0().size(px(side));
    div()
        .relative()
        .flex_none()
        .size(px(side))
        .child(part(Icon::MarkBody, theme.ink))
        .child(part(Icon::MarkWing, theme.wing))
}

impl Studio {
    /// Show a new message once. News leaves by itself; a problem stays until
    /// it is closed or replaced.
    pub(super) fn track_notice(&mut self, cx: &mut Context<Self>) {
        let now = (self.notice_epoch, self.status_text(), self.error);
        if self.toast.seen.as_ref() == Some(&now) {
            return;
        }
        let first = self.toast.seen.is_none();
        self.toast = Toast {
            // The first frame has news only when opening failed.
            hidden: first && !self.error,
            seen: Some(now.clone()),
        };
        if !self.error && !self.toast.hidden {
            cx.spawn(async move |studio, cx| {
                cx.background_executor().timer(NOTICE_TIME).await;
                let _ = studio.update(cx, |s, cx| {
                    if s.toast.seen.as_ref() == Some(&now) {
                        s.toast.hidden = true;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn notice_view(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let text = self.status_text();
        if self.has_open_notice()
            || self.toast.hidden
            || text.trim().is_empty()
            || shell.layout.drawer.is_some()
        {
            return None;
        }
        if let Notice::Heard(text) = &self.status {
            let heard = div()
                .id("studio-heard")
                .debug_selector(|| "studio-heard".into())
                .role(Role::Status)
                .aria_label(text.clone())
                .absolute()
                .bottom_0()
                .left_0()
                .size(px(1.));
            return Some(library::polite(heard).into_any_element());
        }
        let close = self.locale.label(Msg::Source("Close", "Đóng"));
        let canvas = shell.layout.canvas;
        let error = self.error;
        let (icon, tone) = if error {
            (Icon::Warning, theme.danger)
        } else {
            (Icon::Info, theme.muted)
        };
        let room = (canvas.w as f32 - 2. * NOTICE_INSET).max(0.);
        Some(
            div()
                .absolute()
                .left(px(canvas.x as f32 + NOTICE_INSET))
                .w(px(room))
                .bottom(px(shell.layout.below_canvas() as f32
                    + shell.canvas_bar()
                    + NOTICE_INSET))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("studio-status")
                        .debug_selector(|| "studio-status".into())
                        .role(if error { Role::Alert } else { Role::Status })
                        .aria_label(text.clone())
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .max_w(px(room.min(520.)))
                        .min_h(px(shell.control() + 8.))
                        .pl_3()
                        .pr_1()
                        .rounded(px(metrics::CARD_RADIUS))
                        .border_1()
                        .border_color(rgb(if error { theme.danger } else { theme.border }))
                        .bg(rgb(theme.workspace))
                        .shadow_md()
                        .text_size(px(shell.font))
                        .line_height(px(shell.line))
                        .child(icon.glyph(tone).flex_none())
                        .child(
                            div()
                                .id("status-message")
                                .debug_selector(|| "status-message".into())
                                .flex_1()
                                .min_w_0()
                                .py_1()
                                .line_clamp(3)
                                .tooltip(rail::status_tip(theme, &text))
                                .child(text),
                        )
                        .when(self.in_memory.is_none(), |toast| {
                            toast.child(
                                button(theme, "studio-status-close")
                                    .debug_selector(|| "studio-status-close".into())
                                    .size(px(28.))
                                    .flex_none()
                                    .justify_center()
                                    .aria_label(close)
                                    .tooltip(tip(theme, close))
                                    .child(Icon::Close.glyph(theme.muted))
                                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.toast.hidden = true;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    /// The way to Home, in one column with the panel button below it.
    fn bar_home(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let name = self.locale.label(Msg::Source("Home", "Trang chủ"));
        let home = button(theme, "designer-home")
            .debug_selector(|| "designer-home".into())
            .h(px(shell.control()))
            .w(px(TOGGLE))
            .ml(px(TOGGLE_INSET))
            .justify_center()
            .aria_label(name)
            .child(Icon::Home.glyph(theme.ink).size(px(20.)));
        if self.in_memory.is_some() && !self.can_leave_run() {
            let reason = self.locale.label(STOP_FIRST);
            return home
                .tooltip(tip(theme, reason))
                .aria_description(reason)
                .tab_stop(false)
                .cursor_default();
        }
        let home = home
            .tooltip(tip(theme, name))
            .on_click(cx.listener(|this, _, w, c| this.open_home(w, c)));
        self.follow_inline_press(home, |s, w, c| s.open_home(w, c), cx)
    }

    /// The workflow name opens the one menu of the bar.
    fn bar_document(&self, shell: &Shell, compact: bool, theme: Theme, cx: &Context<Self>) -> Div {
        let open = self.menu == Some(Menu::File);
        let label = self.document_label();
        let menu_name = self.locale.label(WORKFLOW_MENU);
        let dirty = self.has_unsaved(cx);
        let dot = |dot: Div| {
            dot.flex_none()
                .size(px(6.))
                .rounded_full()
                .when(dirty, |dot| {
                    dot.debug_selector(|| "active-document-dirty".into())
                        .bg(rgb(theme.ink))
                })
        };
        let tip_label = label.clone();
        let tooltip = move |_: &mut Window, cx: &mut App| -> gpui::AnyView {
            cx.new(|_| rail::RailTip::document_title(tip_label.clone(), theme))
                .into()
        };
        let trigger = button(theme, "file-trigger")
            .debug_selector(|| "file-trigger".into())
            .h(px(shell.control()))
            .key_context("FileTrigger")
            .track_focus(&self.file_trigger)
            .aria_label(menu_name)
            .aria_expanded(open)
            .when(open, |d| d.bg(rgb(theme.selection)))
            .active(move |d| d.bg(rgb(theme.selection)))
            .on_click(cx.listener(|this, _, w, c| this.open_menu(Menu::File, w, c)));
        let trigger = if compact {
            trigger
                .relative()
                .w(px(MENU_ICON))
                .justify_center()
                .aria_description(label)
                .when(!self.blocked(cx), |d| d.tooltip(tooltip))
                .child(Icon::File.glyph(theme.ink))
                .when(dirty, |d| {
                    d.child(dot(div().absolute().top(px(2.)).right(px(2.))))
                })
        } else {
            let name = div()
                .id("active-document")
                .debug_selector(|| "active-document".into())
                .role(Role::Label)
                .aria_label(label)
                .when(!self.blocked(cx), |name| name.tooltip(tooltip))
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(6.))
                .pl_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .debug_selector(|| "active-document-title".into())
                        .min_w_0()
                        .truncate()
                        .child(self.bar_title()),
                )
                // The place stays, so an edit never moves what follows.
                .child(dot(div().mr_2()));
            trigger
                .flex_initial()
                .min_w(px(NAME_LEAST + NAME_FRAME))
                .max_w(px(if shell.centred { 480. } else { 280. }))
                .child(name)
                .child(
                    div()
                        .flex_none()
                        .pr_2()
                        .child(Icon::Expanded.glyph(theme.muted).size(px(ARROW))),
                )
        };
        div()
            .relative()
            .flex()
            .min_w_0()
            .child(self.follow_inline_press(trigger, |s, w, c| s.open_menu(Menu::File, w, c), cx))
            .when(open, |d| {
                d.child(self.choice_menu(Menu::File, shell, theme, cx))
            })
    }

    /// What is wrong with the open file, in a few words for the bar.
    pub(super) fn file_trouble(&self) -> Option<&'static str> {
        let text = if self.excel_session_warning().is_some() {
            Msg::Source("Excel not closed", "Excel chưa đóng")
        } else if let Some(conflict) = self.disk_conflict_state() {
            conflict
        } else if self.document.editable().is_none() {
            Msg::ReadOnly
        } else {
            return None;
        };
        Some(self.locale.label(text))
    }

    /// A value in an open field counts: Save takes it along.
    pub(super) fn has_unsaved(&self, cx: &App) -> bool {
        self.document
            .editable()
            .is_some_and(|d| d.is_dirty() || d.path().is_none())
            || self.inline_changed(cx)
    }

    /// Save, quiet while there is nothing to save, and what is wrong with the
    /// file, in words.
    fn bar_saved(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let warning = self.excel_session_warning();
        let full_state = self.document_status();
        let trouble = self.file_trouble();
        let can_save = self.document.editable().is_some();
        let named = shell.detail >= Detail::Views;
        let room = if shell.detail > Detail::Tiny {
            StateRoom::Words
        } else {
            shell.state
        };
        let ink = if self.document.editable().is_none() {
            theme.muted
        } else {
            theme.warning
        };
        div()
            .id("studio-document-status")
            .debug_selector(move || {
                if warning.is_some() {
                    "excel-session-open-warning".into()
                } else {
                    "studio-document-status".into()
                }
            })
            .role(Role::Status)
            .aria_label(full_state.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(GAP))
            .when(named, |place| place.min_w(px(shell.save_slot)))
            .when(can_save && room > StateRoom::None, |place| {
                let saved = !self.has_unsaved(cx) && trouble.is_none();
                let caption = named.then(|| locale.label(if saved { SAVED } else { SAVE }));
                let icon = if saved { Icon::Check } else { Icon::Save };
                place.child(
                    self.bar_command((Cmd::Save, icon, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+S")
                        .when_some(caption, |save, caption| {
                            save.w(px(shell.save_slot)).gap(px(6.)).child(caption)
                        }),
                )
            })
            .when(trouble.is_some() && room == StateRoom::Icons, |place| {
                place.child(
                    div()
                        .id("studio-document-trouble")
                        .debug_selector(|| "studio-document-trouble".into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(ICON))
                        .tooltip(rail::status_tip(theme, &full_state))
                        .child(Icon::Warning.glyph(ink)),
                )
            })
            .when_some(
                trouble.filter(|_| room == StateRoom::Words),
                |place, words| {
                    place.child(
                        div()
                            .id("studio-document-words")
                            .debug_selector(|| "studio-document-words".into())
                            .min_w_0()
                            .max_w(px(WORDS_MAX))
                            .truncate()
                            .px(px(10.))
                            .text_size(px(shell.caption))
                            .text_color(rgb(ink))
                            .tooltip(rail::status_tip(theme, &full_state))
                            .child(words),
                    )
                },
            )
    }

    /// An icon or a named command on the bar. It says why it is unavailable.
    fn bar_command(
        &self,
        (cmd, icon, caption): (Cmd, Icon, Option<&'static str>),
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = cmd.label(self.locale);
        let reason = self.bar_reason(cmd, cx);
        let text = format!("{label} {}", reason.unwrap_or(cmd.shortcut()));
        // Save stands in the place of the state of the file, so it tells both,
        // and Check says how much there is to fix.
        let state = match cmd {
            Cmd::Save => Some(self.document_status().to_string()),
            Cmd::Test => self.check_words(),
            _ => None,
        };
        let state = state.map(|state| format!("{} · {state}", text.trim_end()));
        // Save with nothing to save stays a command: it also says "Saved".
        let idle = cmd == Cmd::Save && !self.has_unsaved(cx);
        let dim = (reason.is_some() || idle) && !self.run_is_brief();
        let ink = if dim { theme.muted } else { theme.ink };
        let id = cmd.id();
        button(theme, id)
            .debug_selector(move || id.into())
            .h(px(shell.control()))
            .flex_none()
            .justify_center()
            .aria_label(text.trim_end().to_owned())
            .map(|d| match state {
                Some(state) => d.tooltip(rail::status_tip(theme, &state)),
                None => d.tooltip(tip(theme, text.trim_end())),
            })
            .text_color(rgb(ink))
            .child(icon.glyph(ink).when(dim, |glyph| glyph.opacity(0.55)))
            .when_some(caption, |d, caption| {
                d.px(px(10.)).gap(px(6.)).child(caption)
            })
            .when(caption.is_none(), |d| d.w(px(ICON)))
            .when(reason.is_some(), |d| d.tab_stop(false).cursor_default())
            .when(reason.is_none(), |d| {
                d.on_click(cx.listener(move |this, _, w, c| {
                    if this.reason(cmd).is_none() {
                        this.execute(cmd, w, c)
                    }
                }))
            })
    }

    fn bar_reason(&self, cmd: Cmd, cx: &App) -> Option<&'static str> {
        if self.in_memory.is_some() {
            Some(self.locale.label(Msg::Source(
                "Close Run before editing",
                "Đóng lượt chạy trước khi sửa",
            )))
        } else if self.form_holds(cx) {
            Some(self.locale.label(Msg::Source(
                "Finish the step in the right panel first",
                "Hoàn tất bước ở khung bên phải trước",
            )))
        } else {
            self.reason(cmd)
        }
    }

    /// Flowchart and Steps: the two ways to look at one workflow.
    /// What acts on it stands at the right.
    fn bar_views(
        &self,
        shell: &Shell,
        icon_width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let named = shell.detail >= Detail::Views;
        let running = self.in_memory.is_some();
        let brief = self.run_is_brief();
        let view = self.document.editable().map(|d| d.view);
        let shape =
            |id: &'static str, name: &'static str, icon: Icon, selected: bool, enabled: bool| {
                let ink = if selected { theme.ink } else { theme.muted };
                let over = if selected {
                    theme.workspace
                } else {
                    theme.hover
                };
                button_base(theme, id)
                    .hover(move |d| d.bg(rgb(over)))
                    .debug_selector(move || id.into())
                    .role(Role::Tab)
                    .aria_label(name)
                    .aria_selected(selected)
                    .h(px(shell.control() - 4.))
                    .flex_none()
                    .justify_center()
                    .text_color(rgb(ink))
                    .child(icon.glyph(ink))
                    .when(named, |d| d.px(px(9.)).gap(px(6.)).child(name))
                    .when(!named, |d| d.w(px(icon_width)))
                    .when(!enabled && !selected && !brief, |d| d.opacity(0.65))
                    .when(selected, |d| {
                        d.bg(rgb(theme.workspace))
                            .shadow_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!enabled, |d| d.tab_stop(false).cursor_default())
            };
        let design = |cmd: Cmd, own: View, icon, id| {
            let name = cmd.label(locale);
            let selected = view == Some(own)
                && !self
                    .variables
                    .as_ref()
                    .is_some_and(|form| form.overview.is_some());
            let back = running && self.can_leave_run();
            let reason = if running {
                (!back).then(|| locale.label(STOP_FIRST))
            } else {
                self.reason(cmd)
            };
            let hint = reason.unwrap_or(cmd.shortcut());
            let mut text = format!("{name} {hint}").trim_end().to_owned();
            if reason.is_none() && !running {
                text.push_str(locale.label(Msg::StepNavigation));
            }
            shape(id, name, icon, selected, reason.is_none())
                .tooltip(tip(theme, &text))
                .when(cmd == Cmd::Steps, |tab| {
                    tab.track_focus(&self.steps_focus)
                        .aria_keyshortcuts("Alt+3")
                })
                .when(reason.is_none(), |tab| {
                    let go = move |this: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                        if this.in_memory.is_some() {
                            this.leave_run(w, c);
                        }
                        if this.in_memory.is_some() {
                            return;
                        }
                        if this.reason(cmd).is_none() {
                            this.execute(cmd, w, c);
                        }
                    };
                    tab.key_context("ActivateChoice")
                        .on_click(cx.listener(move |this, _, w, c| go(this, w, c)))
                        .on_action(
                            cx.listener(move |this, _: &ActivateChoice, w, c| go(this, w, c)),
                        )
                })
        };
        div()
            .id("designer-canvas-view-tabs")
            .debug_selector(|| "designer-canvas-view-tabs".into())
            .role(Role::TabList)
            .aria_label(locale.label(Msg::Source("Workflow view", "Chế độ xem quy trình")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.border))
            .when(self.document.editable().is_some(), |tabs| {
                tabs.child(design(
                    Cmd::Flowchart,
                    View::Flowchart,
                    Icon::Workflow,
                    "designer-canvas-flowchart",
                ))
                .child(design(
                    Cmd::Steps,
                    View::Steps,
                    Icon::Steps,
                    "designer-canvas-steps",
                ))
            })
    }

    /// Run, and beside it an arrow with the other ways to run.
    fn bar_run(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Div {
        let run = self.bar_run_all(shell, theme, cx);
        let split = div().relative().flex().flex_none().gap(px(1.));
        // Where the bar has no room for it, the keys and the search have them.
        if shell.detail == Detail::Tiny {
            return split.child(run);
        }
        let label = self.locale.label(RUN_MENU);
        let open = self.menu == Some(Menu::Run);
        let ready = self.can_open_in_memory(cx);
        let arrow = button_base(theme, "run-menu-trigger")
            .debug_selector(|| "run-menu-trigger".into())
            .key_context("RunMenuTrigger")
            .track_focus(&self.run_menu_trigger)
            .h(px(shell.control()))
            .w(px(in_memory_run::RUN_ARROW))
            .flex_none()
            .justify_center()
            .rounded_l_none()
            .aria_label(label)
            .aria_expanded(open)
            .bg(rgb(if open { theme.run_pressed() } else { theme.run }))
            .child(Icon::Expanded.glyph(theme.on_run).size(px(ARROW)));
        let arrow = if ready || open {
            let arrow = arrow
                .tooltip(tip(theme, label))
                .hover(move |d| d.bg(rgb(theme.run_hover)))
                .active(move |d| d.bg(rgb(theme.run_pressed())))
                .on_click(cx.listener(|s, _, w, c| {
                    if s.can_open_in_memory(c) && !s.stop_was_just_here(c) {
                        s.open_menu(Menu::Run, w, c);
                    }
                }));
            self.follow_inline_press(arrow, |s, w, c| s.open_menu(Menu::Run, w, c), cx)
        } else {
            arrow
                .tab_stop(false)
                .cursor_default()
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .when(self.in_memory.is_some(), |arrow| arrow.opacity(0.55))
        };
        let waits = self.form_holds(cx) && self.in_memory.is_none();
        split
            .child(run.rounded_r_none())
            .child(arrow.when(waits, |arrow| arrow.opacity(0.55)))
            .when(open, |d| {
                d.child(self.choice_menu(Menu::Run, shell, theme, cx))
            })
    }

    fn bar_run_all(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let label = self
            .locale
            .label(Msg::Source("Run in memory", "Chạy trong bộ nhớ"));
        let caption = self.locale.label(Msg::Source("Run", "Chạy"));
        let pin = DraftPin::current(self).map(Rc::new);
        let paint = pin.as_ref().map_or_else(
            || "runtime-v1-run-readonly".to_owned(),
            |pin| {
                format!(
                    "runtime-v1-run-{:p}-{}-{:?}",
                    Rc::as_ptr(&pin.session),
                    pin.revision,
                    pin.orientation
                )
            },
        );
        let run = button_base(theme, paint)
            .debug_selector(|| "runtime-v1-run".into())
            .track_focus(&self.runtime_run_trigger)
            .h(px(shell.control()))
            .aria_label(label)
            .aria_keyshortcuts("Control+F5")
            .tooltip(tip(theme, &format!("{label} · Ctrl+F5")))
            .hover(move |d| d.bg(rgb(theme.run_hover)))
            .active(move |d| d.bg(rgb(theme.run_pressed())))
            .bg(rgb(theme.run))
            .text_color(rgb(theme.on_run))
            .font_weight(FontWeight::SEMIBOLD)
            .w(px(if shell.detail == Detail::Tiny {
                in_memory_run::TINY_SLOT_WIDTH
            } else {
                in_memory_run::EXECUTION_SLOT_WIDTH - in_memory_run::RUN_ARROW - 1.
            }))
            .flex_none()
            .justify_center()
            .gap(px(6.))
            .child(Icon::Start.glyph(theme.on_run))
            .when(shell.detail > Detail::Tiny, |run| run.child(caption))
            // A step is being filled in, and a run waits for it.
            .when(self.form_holds(cx), |run| run.opacity(0.55));
        let run = self.follow_inline_press(
            run,
            |s, w, c| {
                if w.is_window_active()
                    && s.runtime_run_trigger.is_rendered(w)
                    && !s.stop_was_just_here(c)
                {
                    w.focus(&s.runtime_run_trigger, c);
                    s.run_in_memory(None, w, c);
                }
            },
            cx,
        );
        let Some(pin) = pin.filter(|_| self.can_open_in_memory(cx)) else {
            return run
                .tab_stop(false)
                .cursor_default()
                // The keyboard stays where it is.
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .when(self.in_memory.is_some(), |run| run.opacity(0.55));
        };
        let click = pin.clone();
        run.on_click(cx.listener(move |s, _, w, c| {
            if w.is_window_active()
                && click.matches(s)
                && s.can_open_in_memory(c)
                && !s.stop_was_just_here(c)
                && s.runtime_run_trigger.is_rendered(w)
            {
                w.focus(&s.runtime_run_trigger, c);
                s.run_in_memory(Some(&click), w, c);
            }
        }))
        .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
            let key = &e.keystroke;
            if key.modifiers == gpui::Modifiers::default() && matches!(&*key.key, "enter" | "space")
            {
                w.prevent_default();
                c.stop_propagation();
                // A key held from the dialog that has just closed asks nothing.
                if !e.is_held && !s.stop_was_just_here(c) {
                    s.run_in_memory(Some(&pin), w, c);
                }
            }
        }))
    }

    /// Shown only in Focus, as its one visible way out.
    fn bar_exit_focus(
        &self,
        shell: &Shell,
        icon_width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self
            .locale
            .label(Msg::Source("Exit Focus Mode", "Thoát chế độ tập trung"));
        let caption = self
            .locale
            .label(Msg::Source("Exit Focus", "Thoát tập trung"));
        let named = shell.detail >= Detail::Views;
        button(theme, "view.focus")
            .debug_selector(|| "view.focus".into())
            .key_context("FocusTrigger")
            .track_focus(&self.focus_trigger)
            .aria_label(label)
            .aria_keyshortcuts("Control+Alt+F")
            .tooltip(tip(theme, &format!("{label} · Ctrl+Alt+F")))
            .aria_toggled(Toggled::True)
            .h(px(shell.control()))
            .flex_none()
            .justify_center()
            .bg(rgb(theme.selection))
            .child(Icon::Reduce.glyph(theme.ink))
            .when(named, |d| {
                d.px(px(10.)).gap(px(6.)).child(
                    div()
                        .debug_selector(|| "studio-title-focus-label".into())
                        .child(caption),
                )
            })
            .when(!named, |d| d.w(px(icon_width)))
            // A press here first saves an open field, then acts.
            .when(!self.blocked(cx) || self.editing_inline(), |d| {
                d.on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(|this, _, w, c| this.toggle_focus(w, c)))
            })
            .when(self.blocked(cx), |d| d.tab_stop(false).cursor_default())
    }

    pub(super) fn shell_bar(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let detail = shell.detail;
        let running = self.in_memory.is_some();
        let named = detail >= Detail::Views;
        let search = locale.label(Msg::SearchCommands);
        // A run keeps the draft still. These covers also keep the keyboard
        // where it was when a covered control is pressed.
        let cover = |id: &'static str| {
            div()
                .id(id)
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, w, c| {
                    w.prevent_default();
                    c.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, |_, w, c| {
                    w.prevent_default();
                    c.stop_propagation();
                })
        };
        let tiny = detail == Detail::Tiny;
        let focus = shell.layout.focus;
        let gap = if tiny { TINY_GAP } else { GAP };
        // Budget the title before flex layout. The views, Check and Run keep
        // their own room, and the framed window reserves space for its buttons.
        let focus_room = if focus { ICON + TINY_GAP } else { 0. };
        let title_min = NAME_LEAST
            + NAME_FRAME
            + 2. * TINY_EDGE
            + 4. * TINY_GAP
            + GAP
            + 3. * ICON
            + VIEW_FRAME
            + in_memory_run::TINY_SLOT_WIDTH
            + focus_room;
        let compact = tiny
            && shell.bar_end > 0.
            && self.document.editable().is_some()
            && (self.last_width as f32 - shell.bar_end) < title_min;
        let icon_width = match (compact, focus) {
            (true, true) => 24.,
            (true, false) => 28.,
            (false, _) => ICON,
        };
        let edge = if tiny { TINY_EDGE } else { EDGE };
        // The native button reserve already includes clearance at the separator.
        let right_edge = if compact && focus { 0. } else { edge };
        let own_frame = self.own_frame;
        // On our own title bar whatever acts covers the area that drags.
        let acts = move |group: Div| {
            if own_frame { group.occlude() } else { group }
        };
        let document = acts(div())
            .debug_selector(|| "designer-toolbar-document".into())
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(gap))
            .child(self.bar_document(shell, compact, theme, cx))
            .child(self.bar_saved(shell, theme, cx))
            .when(detail > Detail::Slim, |left| {
                left.child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(metrics::RAIL_GLYPH))
                        .bg(rgb(theme.border)),
                )
                .child(
                    self.bar_command((Cmd::Undo, Icon::Undo, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+Z"),
                )
                .child(
                    self.bar_command((Cmd::RedoIfEdit, Icon::Redo, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+Shift+Z"),
                )
            })
            .when(running, |left| {
                left.child(cover("runtime-v1-readonly-filebar-scrim"))
            });
        let full = detail == Detail::Full;
        let tools = div()
            .debug_selector(|| "designer-toolbar-tools".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            // Search reaches every command, so it is the last tool to go.
            .when(detail > Detail::Tiny || shell.search, |tools| {
                tools.child(
                    button(theme, "search-commands")
                        .debug_selector(|| "search-commands".into())
                        .h(px(shell.control()))
                        .w(px(ICON))
                        .justify_center()
                        .key_context("SearchTrigger")
                        .track_focus(&self.search_trigger)
                        .aria_label(search)
                        .aria_keyshortcuts("Control+K")
                        .tooltip(tip(theme, &format!("{search} Ctrl+K")))
                        .child(Icon::Search.glyph(theme.ink))
                        .on_click(|_, w, c| w.dispatch_action(Box::new(SearchCommands), c)),
                )
            })
            .child(
                self.bar_command(
                    (Cmd::Test, Icon::Check, full.then(|| locale.label(CHECK))),
                    shell,
                    theme,
                    cx,
                )
                .track_focus(&self.test_trigger)
                .when(compact, |check| check.w(px(icon_width)))
                .relative()
                .children(self.check_badge(theme)),
            )
            .when(running, |tools| {
                // Keep Search and Check's measured space so a tick never
                // moves the view tabs or Stop. These commands are locked.
                let clock = self.toolbar_run_time().filter(|_| detail > Detail::Tiny);
                let cover = cover("runtime-v1-toolbar-authoring-scrim");
                let status = self
                    .in_memory
                    .as_ref()
                    .and_then(|p| p.execution_status(self));
                tools.child(cover.when_some(clock, |cover, time| {
                    let label = locale.label(Msg::Source("Time so far", "Đã chạy"));
                    cover
                        .debug_selector(|| "toolbar-run-time".into())
                        .role(Role::Label)
                        .aria_label(format!("{label} {time}"))
                        .bg(rgb(theme.titlebar))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(6.))
                        .pr_1()
                        .text_size(px(shell.caption))
                        .text_color(rgb(theme.muted))
                        .when_some(
                            status.filter(|_| full && self.run_on_page()),
                            |d, status| {
                                d.child(div().min_w_0().truncate().child(status.label(locale)))
                            },
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.ink))
                                .child(time),
                        )
                }))
            });
        // At a stop the way on stands where Run was.
        let words = detail >= Detail::Views;
        let ways = self.stepping_buttons((shell.control(), words, shell.centred), theme, cx);
        let (tools, ways) = match ways {
            Some(ways) => (None, Some(ways)),
            None => (Some(tools), None),
        };
        let stop = self.toolbar_stop_control((shell.control(), detail == Detail::Tiny), theme, cx);
        div()
            .id("studio-document-titlebar")
            .debug_selector(|| "studio-document-titlebar".into())
            .role(Role::Group)
            .aria_label(locale.label(Msg::Source("Workflow", "Quy trình")))
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(shell.layout.chrome.tabs as f32))
            .relative()
            .pl(px(edge))
            .pr(px(right_edge))
            .gap(px(if named { 12. } else { gap }))
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .children(self.bar_drag_area())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .min_w_0()
                    .gap(px(gap))
                    // The way Home stays open while results are read.
                    .when(detail > Detail::Tiny, |left| {
                        left.child(
                            acts(div())
                                .flex_none()
                                .child(self.bar_home(shell, theme, cx)),
                        )
                    })
                    .child(document),
            )
            .child(
                acts(div())
                    .flex_none()
                    .child(self.bar_views(shell, icon_width, theme, cx)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    // With room to spare the views stay in the middle.
                    .when(shell.centred, |right| right.flex_1())
                    .when(!shell.centred, |right| right.flex_none())
                    .child(
                        acts(div())
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(gap))
                            // Not on the part around it, which would then be
                            // wider than the other end of the bar.
                            .mr(px(shell.bar_end))
                            .when(shell.layout.focus, |right| {
                                right.child(self.bar_exit_focus(shell, icon_width, theme, cx))
                            })
                            .children(tools)
                            .children(ways)
                            // One slot: Run, or Stop while a run is going on.
                            .when(
                                self.document.editable().is_some() && stop.is_none(),
                                |right| right.child(self.bar_run(shell, theme, cx).ml(px(4.))),
                            )
                            .children(stop.map(|stop| div().flex_none().ml(px(4.)).child(stop))),
                    ),
            )
    }
}

pub(super) const DATA_HINT: Msg = Msg::Source(
    "Every table and value of this workflow, where it comes from and which steps use it. Results shows what the last run gave.",
    "Mọi bảng và giá trị của quy trình, đến từ đâu và bước nào dùng. Kết quả cho xem lượt chạy gần nhất.",
);
pub(super) const CHECK: Msg = Msg::Source("Check", "Kiểm tra");
pub(super) const SAVED: Msg = Msg::Source("Saved", "Đã lưu");
pub(super) const SAVE: Msg = Msg::Source("Save", "Lưu");
pub(super) const RUN_MENU: Msg = Msg::Source("More ways to run", "Cách chạy khác");
pub(super) const WORKFLOW_MENU: Msg = Msg::Source("Workflow menu", "Trình đơn quy trình");

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};

    fn draw(test: &mut VisualTestContext) {
        test.run_until_parked();
        // The frame uses the height measured on the first draw.
        for _ in 0..2 {
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    }

    #[gpui::test]
    fn tiny_framed_header_keeps_the_workflow_menu_clear_of_the_view_tabs(app: &mut TestAppContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        for (locale, dark, name) in [
            (Locale::En, false, "Clean and review the imported rows"),
            (Locale::Vi, true, "Chuẩn bị và kiểm tra các hàng đã nhập"),
        ] {
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_accessibility_activation();
            test.simulate_resize(size(px(352.), px(320.)));
            studio.update_in(test, |s, w, c| {
                s.own_frame = true;
                s.locale = locale;
                s.apply_theme(dark, c);
                let doc = WorkflowDocument::new(Id::new("tiny-framed-header").unwrap(), 0, vec![])
                    .unwrap();
                let draft = Draft::from_template(WorkflowDraft::new(name, EditorSession::new(doc)));
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                w.activate_window();
                w.focus(&s.file_trigger, c);
                c.notify();
            });
            draw(test);

            let assert_row = |test: &mut VisualTestContext, focus| {
                assert!(test.debug_bounds("active-document-title").is_none());
                let file = test.debug_bounds("file-trigger").unwrap();
                let dot = test.debug_bounds("active-document-dirty").unwrap();
                let drag = test.debug_bounds("window-drag").unwrap();
                assert!(file.contains(&dot.center()));
                assert!(drag.contains(&file.center()) && drag.right() == px(352.));
                let mut row = vec!["file-trigger", "designer-canvas-view-tabs"];
                if focus {
                    row.push("view.focus");
                }
                row.extend([
                    Cmd::Test.id(),
                    "runtime-v1-run",
                    "window-separator",
                    "window-minimize",
                    "window-maximize",
                    "window-close",
                ]);
                let row: Vec<_> = row
                    .iter()
                    .map(|id| test.debug_bounds(id).unwrap_or_else(|| panic!("{id}")))
                    .collect();
                assert!(
                    row.windows(2).all(|pair| pair[0].right() <= pair[1].left()),
                    "{row:?}"
                );
                assert_eq!(row.last().unwrap().right(), px(352.));
                file
            };
            let file = assert_row(test, false);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.file_trigger.is_focused(w));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = s.document_label();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Button"
                        && aria["label"] == locale.label(WORKFLOW_MENU)
                        && aria["description"] == label.as_str()
                        && aria["on_action"]
                            .as_array()
                            .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
                }));
            });

            test.simulate_keystrokes("enter");
            draw(test);
            assert!(test.debug_bounds("file-menu").is_some());
            test.simulate_keystrokes("escape");
            draw(test);
            test.update(|w, c| assert!(studio.read(c).file_trigger.is_focused(w)));
            test.simulate_click(file.center(), Default::default());
            draw(test);
            assert!(test.debug_bounds("file-menu").is_some());
            test.simulate_keystrokes("escape");
            draw(test);

            studio.update_in(test, Studio::toggle_focus);
            draw(test);
            assert_row(test, true);

            test.simulate_resize(size(px(800.), px(600.)));
            draw(test);
            let title = test.debug_bounds("active-document-title").unwrap();
            assert!(title.size.width >= px(NAME_LEAST));
        }
    }
}
