//! The one bar above the workbench, and the message that appears over the
//! Canvas. Presentation only: every control runs an existing command.
use super::*;
use crate::catalog::Msg;
use commands::tip;
use palette::Command as Cmd;
use std::time::Duration;

const NOTICE_TIME: Duration = Duration::from_secs(6);
const GAP: f32 = 4.;
/// The ends of the bar stand above the edges of the sheets.
const EDGE: f32 = crate::workbench::m::GUTTER as f32;
const NOTICE_INSET: f32 = 12.;
/// Glyph, gap, both insets and borders around a caption.
const CAPTION_ROOM: f32 = metrics::GLYPH + 6. + 18. + 2.;
const ICON: f32 = 34.;
const STOP_FIRST: Msg = Msg::Source(
    "Stop the run before editing",
    "Dừng lượt chạy trước khi sửa",
);
const MARK: f32 = 20.;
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
    /// The views and Save are named; Data and Check are icons.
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
    pub data: f32,
    pub check: f32,
    /// The longer of Save and Saved.
    pub save: f32,
    /// What is wrong with the file, and whether Save stands beside it.
    pub trouble: Option<(f32, bool)>,
    /// The way out of Focus, while it shows.
    pub exit: Option<f32>,
    /// The two buttons for the panels, on Flowchart and Steps only.
    pub panels: bool,
}

impl BarWidths {
    /// `end` is what the window buttons take at the right.
    pub(super) fn measure(text: Captions, end: f32) -> Self {
        let run = in_memory_run::EXECUTION_SLOT_WIDTH;
        let around = 2. * EDGE + 10. * GAP + 2. * 12. + end;
        let name = MARK + GAP + NAME_FRAME;
        let history = 2. * ICON;
        let views = text.views + 3. * (CAPTION_ROOM - metrics::GLYPH - 6. + 10.) + 6. + 4.;
        let exit = text.exit.map_or(0., |label| label + CAPTION_ROOM + GAP);
        let exit_icon = if exit > 0. { ICON + GAP } else { 0. };
        // A button for each panel at the two ends.
        let panel = if text.panels { ICON + GAP } else { 0. };
        // Search, then Run or Stop.
        let right = ICON + run + panel;
        // Trouble with the file takes its own room, never that of the name.
        let state = |save: f32| {
            text.trouble.map_or(save, |(words, saves)| {
                words_room(words) + if saves { save + GAP } else { 0. }
            })
        };
        let named = around
            + name
            + NAME_MIN
            + state(save_slot(text.save))
            + panel
            + history
            + views
            + right;
        let icons = 3. * ICON + 10. + 2. * ICON;
        let slim = around + name + NAME_LEAST + state(ICON) + icons + panel + right + exit_icon;
        let tools = text.data + text.check + 2. * CAPTION_ROOM + exit;
        let left = name + NAME_MIN + state(save_slot(text.save)) + panel + history + 5. * GAP;
        // The middle is that of the window, so the window buttons count here.
        let side = left.max(right + tools + 5. * GAP + end);
        Self {
            centre: 2. * (side + EDGE + 12.) + views,
            full: named + tools,
            views: named + 2. * ICON + exit,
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

/// Narrowest window that shows the buttons of the panels. Below it the keys and
/// Search open them.
pub(super) fn has_panels(width: f32, text: Captions) -> bool {
    let exit = text.exit.map_or(0., |_| ICON + GAP);
    // Save goes before them.
    let save = text.trouble.map_or(ICON, |(_, saves)| {
        ICON + if saves { ICON + GAP } else { 0. }
    });
    text.panels && width >= TINY + exit + save + 2. * (ICON + 2.)
}

pub(super) fn state_room(width: f32, text: Captions) -> StateRoom {
    let exit = text.exit.map_or(0., |_| ICON + GAP);
    let (words, icons) = text.trouble.map_or((0., ICON), |(words, saves)| {
        let save = if saves { ICON + GAP } else { 0. };
        (words_room(words) + save, ICON + save)
    });
    // Everything else on the narrowest bar, with the shortest name.
    let panels = if has_panels(width, text) {
        2. * (ICON + 2.)
    } else {
        0.
    };
    let rest = TINY + exit + panels;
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
    hidden: bool,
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

fn logo(theme: Theme) -> Div {
    bird(MARK, theme).debug_selector(|| "designer-logo".into())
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
        reserve: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let text = self.status_text();
        if self.toast.hidden || text.trim().is_empty() || shell.layout.drawer.is_some() {
            return None;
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
                .bottom(px(shell.layout.chrome.status as f32
                    + reserve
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
                ),
        )
    }

    /// The logo leads to Home. It takes no more room on the bar than itself;
    /// what can be pressed reaches a little further.
    fn bar_home(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let name = self.locale.label(Msg::Source("Home", "Trang chủ"));
        let home = button(theme, "designer-home")
            .debug_selector(|| "designer-home".into())
            .h(px(shell.control()))
            .w(px(MARK + 2. * GAP))
            .mx(px(-GAP))
            .justify_center()
            .aria_label(name)
            .child(logo(theme));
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
    fn bar_document(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Div {
        let open = self.menu == Some(Menu::File);
        let label = self.document_label();
        let menu_name = self.locale.label(WORKFLOW_MENU);
        // Save on the bar says it already. Without room for it a dot does.
        let dirty = shell.detail == Detail::Tiny
            && shell.state == StateRoom::None
            && (self.document.editable().is_some_and(Draft::is_dirty) || self.inline_changed(cx));
        let tip_label = label.clone();
        let name = div()
            .id("active-document")
            .debug_selector(|| "active-document".into())
            .role(Role::Label)
            .aria_label(label)
            .when(!self.blocked(cx), |name| {
                name.tooltip(move |_, cx| {
                    cx.new(|_| rail::RailTip::document_title(tip_label.clone(), theme))
                        .into()
                })
            })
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
            .child(
                div()
                    .flex_none()
                    .size(px(6.))
                    .mr_2()
                    .rounded_full()
                    .when(dirty, |dot| {
                        dot.debug_selector(|| "active-document-dirty".into())
                            .bg(rgb(theme.muted))
                    }),
            );
        let trigger = button(theme, "file-trigger")
            .debug_selector(|| "file-trigger".into())
            .h(px(shell.control()))
            .flex_initial()
            .min_w(px(NAME_LEAST + NAME_FRAME))
            .max_w(px(280.))
            .key_context("FileTrigger")
            .track_focus(&self.file_trigger)
            .aria_label(menu_name)
            .aria_expanded(open)
            .when(open, |d| d.bg(rgb(theme.selection)))
            .active(move |d| d.bg(rgb(theme.selection)))
            .child(name)
            .child(
                div()
                    .flex_none()
                    .pr_2()
                    .child(Icon::Expanded.glyph(theme.muted).size(px(ARROW))),
            )
            .on_click(cx.listener(|this, _, w, c| this.open_menu(Menu::File, w, c)));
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

    /// Save while there is something to save, and otherwise what is known about
    /// the file, in words.
    fn bar_saved(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let warning = self.excel_session_warning();
        let full_state = self.document_status();
        let trouble = self.file_trouble();
        let to_save = self.has_unsaved(cx);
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
            .when(to_save && room > StateRoom::None, |place| {
                let caption = named.then(|| locale.label(SAVE));
                place.child(
                    self.bar_command((Cmd::Save, Icon::Save, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+S")
                        .when_some(caption, |save, caption| {
                            save.w_auto().px(px(8.)).child(caption)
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
                // Saved is the quiet case and the first to go.
                trouble.map(|words| (words, ink)).or_else(|| {
                    (!to_save && shell.detail > Detail::Slim)
                        .then(|| (locale.label(SAVED), theme.muted))
                }),
                |place, (words, ink)| {
                    place.when(room == StateRoom::Words, |place| {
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
                    })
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
        let reason = self.bar_reason(cmd);
        let text = format!("{label} {}", reason.unwrap_or(cmd.shortcut()));
        // Save stands in the place of the state of the file, so it tells both,
        // and Check says how much there is to fix.
        let state = match cmd {
            Cmd::Save => Some(self.document_status().to_string()),
            Cmd::Test => self.check_words(),
            Cmd::Data if reason.is_none() => Some(
                self.locale
                    .label(Msg::Source(
                        "Every table and value of this workflow, where it comes from and which steps use it. Results shows what the last run gave.",
                        "Mọi bảng và giá trị của quy trình, đến từ đâu và bước nào dùng. Kết quả cho xem lượt chạy gần nhất.",
                    ))
                    .to_owned(),
            ),
            _ => None,
        };
        let state = state.map(|state| format!("{} · {state}", text.trim_end()));
        let dim = reason.is_some() && !self.run_is_brief();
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

    /// Opens and closes one panel from the same place on the bar.
    fn bar_panel(
        &self,
        panel: Panel,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let side = panel.side();
        let open =
            shell.layout.panel(side).mode == Mode::Docked || shell.layout.drawer == Some(side);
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
                Msg::Source("Show Properties panel", "Hiện bảng thuộc tính"),
                Msg::Source("Hide Properties panel", "Ẩn bảng thuộc tính"),
            )
        };
        let label = self.locale.label(if open { hide } else { show });
        let chosen = panel == Panel::Properties
            && !open
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.selected.is_some());
        let ink = if open { theme.ink } else { theme.muted };
        button(theme, id)
            .debug_selector(move || id.into())
            .track_focus(self.panel_button(side))
            // The keys that change a step do nothing from here.
            .key_context("ActivateChoice PanelHeader")
            .relative()
            .h(px(shell.control()))
            .w(px(ICON))
            .flex_none()
            .justify_center()
            .aria_label(label)
            .aria_expanded(open)
            .aria_keyshortcuts(keys)
            .tooltip(tip(theme, &format!("{label} {hint}")))
            .child(icon.glyph(ink))
            .when(chosen, |place| {
                place.child(
                    div()
                        .debug_selector(|| "r4-properties-selected-dot".into())
                        .absolute()
                        .top(px(5.))
                        .right(px(5.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(theme.accent)),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| s.toggle_panel(panel, w, c)))
            .on_click(cx.listener(move |s, _, w, c| s.toggle_panel(panel, w, c)))
    }

    fn bar_reason(&self, cmd: Cmd) -> Option<&'static str> {
        if self.in_memory.is_some() {
            Some(self.locale.label(Msg::Source(
                "Close Run before editing",
                "Đóng lượt chạy trước khi sửa",
            )))
        } else {
            self.reason(cmd)
        }
    }

    /// Flowchart, Steps and Results: the three ways to look at one workflow.
    fn bar_views(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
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
                    .when(named, |d| d.px(px(14.)).child(name))
                    .when(!named, |d| {
                        d.w(px(ICON)).child(
                            icon.glyph(ink)
                                .when(!enabled && !selected && !brief, |glyph| glyph.opacity(0.55)),
                        )
                    })
                    .when(!enabled && !selected && named && !brief, |d| d.opacity(0.7))
                    .when(selected, |d| {
                        d.bg(rgb(theme.workspace))
                            .shadow_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!enabled, |d| d.tab_stop(false).cursor_default())
            };
        let design = |cmd: Cmd, own: View, icon, id| {
            let name = cmd.label(locale);
            let page = if running {
                self.run_on_page()
            } else {
                self.page_open()
            };
            let selected = !page && view == Some(own);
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
                        this.leave_results(w, c);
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
        let results = locale.label(Msg::Source("Results", "Kết quả"));
        let waits = running && !self.can_leave_run();
        let new_results = !running && { self.results.as_ref() }.is_some_and(|last| !last.seen);
        let results_hint = locale.label(if waits {
            STOP_FIRST
        } else if new_results {
            Msg::Source(
                "New results of the last run",
                "Kết quả mới của lượt chạy gần nhất",
            )
        } else if self.results.is_some() {
            Msg::Source("What the last run gave", "Kết quả của lượt chạy gần nhất")
        } else if self.run_log.is_some() {
            Msg::Source("Earlier runs", "Lượt chạy trước")
        } else {
            Msg::Source(
                "Run the workflow to see its results",
                "Chạy quy trình để xem kết quả",
            )
        });
        let shows_results = self.results_open && (!running || self.run_on_page());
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
                    Icon::Canvas,
                    "designer-canvas-flowchart",
                ))
                .child(design(
                    Cmd::Steps,
                    View::Steps,
                    Icon::Steps,
                    "designer-canvas-steps",
                ))
                .child(
                    shape(
                        "designer-canvas-results",
                        results,
                        Icon::Runs,
                        shows_results,
                        !waits,
                    )
                    .aria_description(results_hint)
                    .relative()
                    .when(new_results, |tab| {
                        tab.child(
                            div()
                                .debug_selector(|| "results-new".into())
                                .absolute()
                                .top(px(4.))
                                .right(px(4.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgb(theme.accent)),
                        )
                    })
                    .tooltip(tip(theme, results_hint))
                    .key_context("ActivateChoice")
                    .on_click(cx.listener(|this, _, w, c| this.results_tab(w, c)))
                    .on_action(
                        cx.listener(|this, _: &ActivateChoice, w, c| this.results_tab(w, c)),
                    ),
                )
            })
    }

    fn bar_run(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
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
                in_memory_run::EXECUTION_SLOT_WIDTH
            }))
            .flex_none()
            .justify_center()
            .gap(px(6.))
            .child(Icon::Start.glyph(theme.on_run))
            .when(shell.detail > Detail::Tiny, |run| run.child(caption));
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
    fn bar_exit_focus(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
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
            .child(Icon::Close.glyph(theme.ink))
            .when(named, |d| {
                d.px(px(10.)).gap(px(6.)).child(
                    div()
                        .debug_selector(|| "studio-title-focus-label".into())
                        .child(caption),
                )
            })
            .when(!named, |d| d.w(px(ICON)))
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
        // The narrowest bar saves its room for the workflow name.
        let gap = if detail == Detail::Tiny { 2. } else { GAP };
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
            .child(self.bar_document(shell, theme, cx))
            .child(self.bar_saved(shell, theme, cx))
            .when(shell.panels, |left| {
                left.child(self.bar_panel(Panel::Actions, shell, theme, cx))
            })
            .when(detail > Detail::Slim, |left| {
                left.child(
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
            .when(
                detail > Detail::Tiny && self.document.editable().is_some(),
                |tools| {
                    tools.child(
                        self.bar_command(
                            (Cmd::Data, Icon::Table, full.then(|| locale.label(DATA))),
                            shell,
                            theme,
                            cx,
                        )
                        .when(self.data_open(), |data| {
                            data.bg(rgb(theme.selection)).aria_expanded(true)
                        }),
                    )
                },
            )
            .child(
                self.bar_command(
                    (Cmd::Test, Icon::Check, full.then(|| locale.label(CHECK))),
                    shell,
                    theme,
                    cx,
                )
                .track_focus(&self.test_trigger)
                .relative()
                .children(self.check_badge(theme)),
            )
            // Over the edge of its panel, as the other one is over the Actions.
            .when(shell.panels, |tools| {
                tools.child(self.bar_panel(Panel::Properties, shell, theme, cx))
            })
            .when(running, |tools| {
                tools.child(cover("runtime-v1-toolbar-authoring-scrim"))
            });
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
            .pl(px(if detail == Detail::Tiny { 6. } else { EDGE }))
            .pr(px(if detail == Detail::Tiny { 6. } else { EDGE }))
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
                    .child(self.bar_views(shell, theme, cx)),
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
                                right.child(self.bar_exit_focus(shell, theme, cx))
                            })
                            .child(tools)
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

pub(super) const DATA: Msg = super::data_page::TITLE;
pub(super) const CHECK: Msg = Msg::Source("Check", "Kiểm tra");
pub(super) const SAVE: Msg = Msg::Source("Save", "Lưu");
pub(super) const WORKFLOW_MENU: Msg = Msg::Source("Workflow menu", "Trình đơn quy trình");
pub(super) const SAVED: Msg = Msg::Source("Saved", "Đã lưu");
