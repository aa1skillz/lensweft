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
const MARK: f32 = 20.;
/// Holds every saved state, so the controls beside it stay where they are.
const TITLE_MIN: f32 = 160.;

/// How much of the bar is spelled out. Every step keeps the same commands or
/// leaves them one key or one menu away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Detail {
    /// Views, File, Search, Check and Run. The rest stays in Search and on its keys.
    Tiny,
    Icons,
    /// The views are named; Data and Check are icons.
    Views,
    Full,
}

/// Widths measured from the actual text, one per level.
#[derive(Clone, Copy, Debug)]
pub(super) struct BarWidths {
    pub full: f32,
    pub views: f32,
    pub icons: f32,
}

impl BarWidths {
    /// `views`, `data`, `check` and `file` are measured caption widths.
    pub(super) fn measure(views: f32, data: f32, check: f32, file: f32, exit: Option<f32>) -> Self {
        let exit = exit.map_or(0., |label| label + CAPTION_ROOM + GAP);
        let run = in_memory_run::EXECUTION_SLOT_WIDTH;
        let around = 2. * EDGE + 9. * GAP + 2. * 12.;
        let left = MARK + GAP + TITLE_MIN + 2. * ICON;
        let named = views + 3. * (CAPTION_ROOM - metrics::GLYPH - 6. + 10.) + 6. + 4.;
        let right = 2. * ICON + run;
        Self {
            full: around
                + left
                + file
                + 20.
                + named
                + right
                + data
                + check
                + 2. * CAPTION_ROOM
                + exit,
            views: around + left + file + 20. + named + right + 2. * ICON + exit,
            icons: around + left + 5. * ICON + 10. + right + ICON - TITLE_MIN
                + 72.
                + if exit > 0. { ICON + GAP } else { 0. },
        }
    }

    pub(super) fn detail(self, width: f32) -> Detail {
        if width >= self.full {
            Detail::Full
        } else if width >= self.views {
            Detail::Views
        } else if width >= self.icons {
            Detail::Icons
        } else {
            Detail::Tiny
        }
    }
}

/// Narrowest window that shows Search beside a readable start of the name.
pub(super) fn has_search(width: f32, exit: bool) -> bool {
    width >= 340. + if exit { ICON + GAP } else { 0. }
}

/// The latest message, shown once over the Canvas.
#[derive(Default)]
pub(super) struct Toast {
    seen: Option<(u64, SharedString, bool)>,
    hidden: bool,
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

    fn bar_menu(
        &self,
        (menu, label, icon, id): (Menu, &'static str, Icon, &'static str),
        named: bool,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let open = self.menu == Some(menu);
        let (focus, context) = if menu == Menu::File {
            (&self.file_trigger, "FileTrigger")
        } else {
            (&self.view_trigger, "ViewTrigger")
        };
        let trigger = button(theme, id)
            .debug_selector(move || id.into())
            .h(px(shell.control()))
            .key_context(context)
            .track_focus(focus)
            .aria_label(label)
            .when(self.menu.is_none(), |d| d.tooltip(tip(theme, label)))
            .aria_expanded(open)
            .when(open, |d| d.bg(rgb(theme.selection)))
            .active(move |d| d.bg(rgb(theme.selection)))
            .when(named, |d| d.px(px(10.)).child(label))
            .when(!named, |d| {
                d.w(px(ICON)).justify_center().child(icon.glyph(theme.ink))
            })
            .on_click(cx.listener(move |this, _, w, c| this.open_menu(menu, w, c)));
        div()
            .relative()
            .flex_none()
            .child(self.follow_inline_press(trigger, move |s, w, c| s.open_menu(menu, w, c), cx))
            .when(open, |d| d.child(self.choice_menu(menu, shell, theme, cx)))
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
        let ink = if reason.is_some() {
            theme.muted
        } else {
            theme.ink
        };
        let id = cmd.id();
        button(theme, id)
            .debug_selector(move || id.into())
            .h(px(shell.control()))
            .flex_none()
            .justify_center()
            .aria_label(text.trim_end().to_owned())
            .tooltip(tip(theme, text.trim_end()))
            .text_color(rgb(ink))
            .child(
                icon.glyph(ink)
                    .when(reason.is_some(), |glyph| glyph.opacity(0.55)),
            )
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
                                .when(!enabled && !selected, |glyph| glyph.opacity(0.55)),
                        )
                    })
                    .when(!enabled && !selected && named, |d| d.opacity(0.7))
                    .when(selected, |d| {
                        d.bg(rgb(theme.workspace))
                            .shadow_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!enabled, |d| d.tab_stop(false).cursor_default())
            };
        let design = |cmd: Cmd, own: View, icon, id| {
            let name = cmd.label(locale);
            let selected = !running && view == Some(own);
            let back = running && self.can_leave_results();
            let reason = if running {
                (!back).then(|| {
                    locale.label(Msg::Source(
                        "Stop the run before editing",
                        "Dừng lượt chạy trước khi sửa",
                    ))
                })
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
                            this.leave_results(w, c);
                        }
                        if this.in_memory.is_none() && this.reason(cmd).is_none() {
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
        let results_hint = locale.label(if running {
            Msg::Source("This run and its results", "Lượt chạy này và kết quả")
        } else {
            Msg::Source(
                "Run the workflow to see its results",
                "Chạy quy trình để xem kết quả",
            )
        });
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
                .when(shell.detail > Detail::Tiny || running, |tabs| {
                    tabs.child(
                        shape(
                            "designer-canvas-results",
                            results,
                            Icon::Runs,
                            running,
                            running,
                        )
                        .aria_description(results_hint)
                        .tooltip(tip(theme, results_hint)),
                    )
                })
            })
    }

    /// The document name with its saved state beneath.
    fn bar_document(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let label = self.document_label();
        let full_state = self.document_status();
        let warning = self.excel_session_warning();
        let dirty = self.document.editable().is_some_and(Draft::is_dirty);
        let state = warning.unwrap_or_else(|| self.document_state());
        div()
            .id("active-document")
            .debug_selector(|| "active-document".into())
            .role(Role::Label)
            .aria_label(label.clone())
            .when(!self.blocked(cx), |name| {
                name.tooltip(move |_, cx| {
                    cx.new(|_| rail::RailTip::document_title(label.clone(), theme))
                        .into()
                })
            })
            .flex()
            .flex_col()
            .min_w_0()
            .max_w(px(280.))
            // Saving and editing change the words, never the place of File.
            .when(shell.detail > Detail::Icons, |name| {
                name.min_w(px(TITLE_MIN))
            })
            .px_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(6.))
                    .line_height(px(shell.line))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .debug_selector(|| "active-document-title".into())
                            .min_w_0()
                            .truncate()
                            .child(self.document.title()),
                    )
                    .when(dirty, |row| {
                        row.child(
                            div()
                                .debug_selector(|| "active-document-dirty".into())
                                .flex_none()
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgb(theme.muted)),
                        )
                    })
                    .when(!dirty, |row| row.child(div().flex_none().size(px(6.)))),
            )
            .child(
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
                    .min_w_0()
                    .truncate()
                    .text_size(px(shell.caption))
                    .line_height(px(shell.caption * 4. / 3.))
                    .text_color(rgb(if warning.is_some() {
                        theme.warning
                    } else {
                        theme.muted
                    }))
                    .tooltip(rail::status_tip(theme, &full_state))
                    .child(state),
            )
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
            .key_context("ActivateChoice")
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
                40.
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
                if w.is_window_active() && s.runtime_run_trigger.is_rendered(w) {
                    w.focus(&s.runtime_run_trigger, c);
                    s.run_in_memory(None, w, c);
                }
            },
            cx,
        );
        if self.bar_run_ready() {
            return run
                .on_click(cx.listener(|s, _, w, c| s.run_from_bar(w, c)))
                .on_action(cx.listener(|s, _: &ActivateChoice, w, c| s.run_from_bar(w, c)));
        }
        let Some(pin) = pin.filter(|_| self.can_open_in_memory(cx)) else {
            return run
                .tab_stop(false)
                .cursor_default()
                .when(self.in_memory.is_some(), |run| run.opacity(0.55));
        };
        let click = pin.clone();
        run.on_click(cx.listener(move |s, _, w, c| {
            if w.is_window_active()
                && click.matches(s)
                && s.can_open_in_memory(c)
                && s.runtime_run_trigger.is_rendered(w)
            {
                w.focus(&s.runtime_run_trigger, c);
                s.run_in_memory(Some(&click), w, c);
            }
        }))
        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
            s.run_in_memory(Some(&pin), w, c);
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
        let document = div()
            .debug_selector(|| "designer-toolbar-document".into())
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(gap))
            .when(detail > Detail::Tiny, |left| {
                left.child(
                    div()
                        .flex_none()
                        .child(Icon::Mark.glyph(crate::style::LOGO).size(px(MARK))),
                )
            })
            .child(self.bar_document(shell, theme, cx))
            .child(self.bar_menu(
                (
                    Menu::File,
                    locale.label(Msg::File),
                    Icon::File,
                    "file-trigger",
                ),
                named,
                shell,
                theme,
                cx,
            ))
            .when(detail > Detail::Tiny, |left| {
                left.child(
                    self.bar_command((Cmd::Save, Icon::Save, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+S"),
                )
                .child(
                    self.bar_command((Cmd::Undo, Icon::Undo, None), shell, theme, cx)
                        .aria_keyshortcuts("Control+Z"),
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
                    tools.child(self.bar_command(
                        (
                            Cmd::Variables,
                            Icon::Table,
                            full.then(|| locale.label(DATA)),
                        ),
                        shell,
                        theme,
                        cx,
                    ))
                },
            )
            .child(self.bar_menu(
                (Menu::View, locale.label(MORE), Icon::More, "view-trigger"),
                false,
                shell,
                theme,
                cx,
            ))
            .child(
                self.bar_command(
                    (Cmd::Test, Icon::Check, full.then(|| locale.label(CHECK))),
                    shell,
                    theme,
                    cx,
                )
                .track_focus(&self.test_trigger),
            )
            .when(running, |tools| {
                tools.child(cover("runtime-v1-toolbar-authoring-scrim"))
            });
        let chip = self.toolbar_runtime_chip(shell.wide_status, shell.control(), theme, cx);
        let stop = self.toolbar_stop_control(shell.control(), theme, cx);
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
            .px(px(if detail == Detail::Tiny { 6. } else { EDGE }))
            .gap(px(if named { 12. } else { gap }))
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .child(div().flex().flex_1().min_w_0().child(document))
            .child(self.bar_views(shell, theme, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(gap))
                    // With room to spare the views stay in the middle.
                    .when(full, |right| right.flex_1())
                    .when(!full, |right| right.flex_none())
                    .when(shell.layout.focus && !running, |right| {
                        right.child(self.bar_exit_focus(shell, theme, cx))
                    })
                    .child(tools)
                    .children(chip.map(|(element, _, _)| element))
                    // One slot: Run, or Stop while a run is going on.
                    .when(
                        self.document.editable().is_some() && stop.is_none(),
                        |right| right.child(self.bar_run(shell, theme, cx).ml(px(4.))),
                    )
                    .children(stop),
            )
    }

    fn document_state(&self) -> &'static str {
        self.locale.label(match self.document.editable() {
            None => Msg::ReadOnly,
            Some(draft) if draft.is_dirty() => Msg::UnsavedChanges,
            Some(draft) => self
                .disk_conflict_state()
                .unwrap_or(if draft.path().is_some() {
                    Msg::Source("Saved", "Đã lưu")
                } else {
                    Msg::Source("Not saved to a file yet", "Chưa lưu thành tệp")
                }),
        })
    }
}

pub(super) const DATA: Msg = Msg::Source("Data", "Dữ liệu");
pub(super) const CHECK: Msg = Msg::Source("Check", "Kiểm tra");
const MORE: Msg = Msg::Source("Panels and settings", "Bảng và cài đặt");
