//! Explicit, effect-free draft test. The editor is out of the focus tree while
//! this screen owns the snapshot. Closing it drops the task and all results.
use super::*;
use lensweft_editor::Id;
use lensweft_runtime::simulation::{
    Diagnostic, Location, Outcome, Plan, Problem, Simulation, Status,
};
use lensweft_wait::StopSignal;
use std::time::Duration;

#[path = "draft_help.rs"]
mod help;

pub(super) struct Panel {
    workflow: Id,
    revision: u64,
    state: State,
    selected: Option<usize>,
    primary: FocusHandle,
    back: FocusHandle,
    condition: FocusHandle,
    help: FocusHandle,
    guide: Option<help::Guide>,
    scroll: ScrollHandle,
}

enum State {
    Blocked(Vec<Diagnostic>),
    Ready(Plan),
    Started {
        test: Simulation,
        stop: StopSignal,
        _ticker: gpui::Task<()>,
    },
}

enum Choice {
    Primary,
    Back,
    Condition,
}

fn context(location: &Location, locale: Locale) -> String {
    let (status, step) = match location {
        Location::Main => return locale.label(["Main", "Luồng chính"]).into(),
        Location::Active(step) => (locale.label(["On path", "Nhánh được chọn"]), step),
        Location::Inactive(step) => (locale.label(["Inactive", "Nhánh không được chọn"]), step),
    };
    let arm = match step.branch {
        Branch::Then => locale.label(["Then", "Thì"]),
        Branch::Else => locale.label(["Else", "Ngược lại"]),
    };
    format!("{status} · If {} / {arm}", step.parent.as_str())
}

fn problem_summary(problems: &[Diagnostic], locale: Locale) -> String {
    let label = match problems.last().map(|d| &d.problem) {
        Some(Problem::TooManyNodes(_) | Problem::TooMuchText(_)) => {
            locale.label(["Check incomplete · Problems", "Kiểm tra chưa hết · Vấn đề"])
        }
        _ => locale.label(["Problems", "Vấn đề"]),
    };
    format!("{label} · {}", problems.len())
}

fn issue(problem: &Problem, locale: Locale) -> (Option<&Id>, String) {
    let (id, message) = match problem {
        Problem::Empty => (
            None,
            locale.label([
                "Add a Log step to test this draft.",
                "Thêm bước Log để thử bản nháp.",
            ]),
        ),
        Problem::Blank(id) => (
            Some(id),
            locale.label([
                "Enter a Log message in Properties.",
                "Nhập thông báo Log trong Thuộc tính.",
            ]),
        ),
        Problem::BlankInput(id, field) => (Some(id), file_form::required(*field, locale)),
        Problem::Unsupported(id, action) => {
            let reason = locale.label([
                "Unavailable in simulation. Use only literal Log and If steps in both branches.",
                "Không thể mô phỏng. Chỉ dùng Log và If với giá trị cố định ở cả hai nhánh.",
            ]);
            return (Some(id), format!("{action} · {reason}"));
        }
        Problem::TooManyNodes(id) => (
            Some(id),
            locale.label([
                "Reduce the draft to 64 steps across both branches.",
                "Giảm bản nháp xuống tối đa 64 bước tính cả hai nhánh.",
            ]),
        ),
        Problem::TooMuchText(id) => (
            Some(id),
            locale.label([
                "Shorten Log messages to 8192 bytes total.",
                "Rút ngắn các thông báo Log xuống tổng cộng 8192 byte.",
            ]),
        ),
    };
    (id, message.to_owned())
}

impl Panel {
    // A running test exposes progress, never a navigation target. Stopping
    // makes only the completed prefix available for inspection.
    fn rows(&self) -> usize {
        match &self.state {
            State::Blocked(problems)
                if !matches!(problems.first().map(|d| &d.problem), Some(Problem::Empty)) =>
            {
                problems.len()
            }
            State::Started { test, .. } if test.status() != Status::Running => test.results().len(),
            _ => 0,
        }
    }

    fn target(&self, locale: Locale) -> Option<&Id> {
        let index = self.selected?;
        match &self.state {
            State::Blocked(problems) => issue(&problems.get(index)?.problem, locale).0,
            State::Started { test, .. } if test.status() != Status::Running => {
                Some(&test.results().get(index)?.id)
            }
            _ => None,
        }
    }

    fn selected_problem(&self) -> Option<&Diagnostic> {
        let State::Blocked(problems) = &self.state else {
            return None;
        };
        problems.get(self.selected?)
    }

    fn controlling_if(&self) -> Option<&Id> {
        match &self.selected_problem()?.location {
            Location::Main => None,
            Location::Active(step) | Location::Inactive(step) => Some(&step.parent),
        }
    }

    fn repair_field(
        &self,
        draft: &Draft,
    ) -> Option<(&'static Entry, &'static lensweft_catalog::Field)> {
        let Problem::BlankInput(id, missing) = &self.selected_problem()?.problem else {
            return None;
        };
        let Node::Action {
            id: selected,
            action,
        } = draft.selected_node()?
        else {
            return None;
        };
        if id != selected {
            return None;
        }
        let entry = binding_entry(action)?;
        let field = entry
            .fields()
            .find(|f| f.role == lensweft_catalog::Role::Input && f.key == missing.key())?;
        Some((entry, field))
    }

    fn row(
        &self,
        index: usize,
        id: &Id,
        icon: Icon,
        text: String,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> impl IntoElement {
        let selected = self.selected == Some(index);
        let label = format!("{}   {}", index + 1, id.as_str());
        div()
            .id(("test-row", index))
            .debug_selector(move || format!("test-row-{index}"))
            .border_t_1()
            .border_color(rgb(theme.border))
            .p_2()
            .when(self.rows() > 0, |row| {
                row.role(Role::ListBoxOption)
                    .aria_label(format!("{label} · {text}"))
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.aria_active_descendant().bg(rgb(theme.selection))
                    })
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.hover)))
                    .on_click(cx.listener(move |studio, _, w, c| {
                        if let Some(panel) = &mut studio.test_panel
                            && index < panel.rows()
                        {
                            panel.selected = Some(index);
                            studio.test_action(Choice::Primary, w, c);
                        }
                    }))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .text_color(rgb(if selected { theme.accent } else { theme.muted }))
                    .child(icon.glyph(theme.muted))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(self.rows() > 0, |row| {
                        row.child(Icon::Right.glyph(theme.muted))
                    }),
            )
            .child(div().mt_1().child(text))
    }
}

impl Studio {
    pub(super) fn check_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        let state = match Plan::diagnose(draft.document(), &crate::model::SAMPLE_MESSAGES) {
            Ok(plan) => State::Ready(plan),
            Err(problem) => State::Blocked(problem),
        };
        self.cancel_navigation();
        self.cancel_resize();
        cx.stop_active_drag(window);
        let primary = cx.focus_handle().tab_stop(true);
        window.focus(&primary, cx);
        self.test_panel = Some(Panel {
            workflow,
            revision,
            selected: matches!(state, State::Blocked(_)).then_some(0),
            state,
            primary,
            back: cx.focus_handle().tab_stop(true),
            condition: cx.focus_handle().tab_stop(true),
            help: cx.focus_handle().tab_stop(true),
            guide: None,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    fn test_action(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut panel) = self.test_panel.take() else {
            return;
        };
        if matches!(choice, Choice::Condition) && panel.controlling_if().is_none() {
            self.test_panel = Some(panel);
            return;
        }
        let mut reveal = false;
        let mut repair = None;
        match panel.state {
            State::Ready(plan) if matches!(choice, Choice::Primary) => {
                let stop = StopSignal::default();
                let test = plan.start(&stop);
                let executor = cx.background_executor().clone();
                let ticker = cx.spawn(async move |this, cx| {
                    loop {
                        executor.timer(Duration::from_millis(300)).await;
                        let running = this.update(cx, |studio, cx| {
                            let Some(Panel {
                                state: State::Started { test, .. },
                                scroll,
                                ..
                            }) = &mut studio.test_panel
                            else {
                                return false;
                            };
                            // Stop may have unlocked inspection while this tick slept.
                            if test.status() != Status::Running {
                                return false;
                            }
                            let status = test.advance();
                            scroll.scroll_to_bottom();
                            cx.notify();
                            status == Status::Running
                        });
                        if !matches!(running, Ok(true)) {
                            break;
                        }
                    }
                });
                panel.state = State::Started {
                    test,
                    stop,
                    _ticker: ticker,
                };
                self.test_panel = Some(panel);
            }
            State::Started {
                ref mut test,
                ref stop,
                ..
            } if test.status() == Status::Running => {
                stop.stop();
                test.advance();
                self.test_panel = Some(panel);
            }
            _ => {
                let target = match choice {
                    Choice::Primary => panel.target(self.locale),
                    Choice::Condition => panel.controlling_if(),
                    Choice::Back => None,
                };
                if let Some(id) = target
                    && let Some(draft) = self.document.editable_mut()
                    && draft.document().id() == &panel.workflow
                    && draft.document().revision() == panel.revision
                {
                    draft.selected = Some(id.clone());
                    self.workbench.drawer = None;
                    reveal = true;
                    if matches!(choice, Choice::Primary) {
                        // Only a blank Log diagnostic opens the editor. A masked
                        // simulation result and the controlling If just navigate.
                        if matches!(
                            panel.selected_problem().map(|d| &d.problem),
                            Some(Problem::Blank(_))
                        ) && draft
                            .message_target()
                            .is_some_and(|(_, text)| text.trim().is_empty())
                        {
                            self.edit_message(window, cx);
                            return;
                        }
                        repair = panel.repair_field(draft);
                    }
                }
            }
        }
        if self.test_panel.is_none() {
            window.focus(&self.focus, cx);
            if let Some((entry, field)) = repair {
                self.edit_fields(
                    entry,
                    file_form::FormMode::Single(field),
                    self.focus.clone(),
                    window,
                    cx,
                );
                cx.notify();
                return;
            }
            cx.on_next_frame(window, move |this, w, c| {
                if reveal {
                    this.focus_selection(w, c);
                } else if this.test_trigger.is_rendered(w) {
                    w.focus(&this.test_trigger, c);
                }
            });
        }
        cx.notify();
    }

    fn test_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = &mut self.test_panel else {
            return;
        };
        if event.is_held {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "f1" if panel.selected_problem().is_some()
                && event.keystroke.modifiers == Default::default() =>
            {
                self.toggle_test_help(c);
            }
            "escape" if panel.guide.is_some() => self.toggle_test_help(c),
            _ if panel
                .guide
                .as_ref()
                .is_some_and(|guide| guide.scroll_key(key)) =>
            {
                c.notify()
            }
            "tab" => {
                let controls = [
                    Some(&panel.primary),
                    (!matches!(panel.state, State::Started { .. })).then_some(&panel.back),
                    panel.selected_problem().map(|_| &panel.help),
                    panel.controlling_if().map(|_| &panel.condition),
                ];
                let controls = controls.into_iter().flatten().collect::<Vec<_>>();
                let delta = if event.keystroke.modifiers.shift {
                    controls.len() - 1
                } else {
                    1
                };
                let next = controls
                    .iter()
                    .position(|h| h.is_focused(w))
                    .map_or(0, |i| (i + delta) % controls.len());
                w.focus(controls[next], c);
            }
            "escape" => self.test_action(Choice::Back, w, c),
            "left" if panel.controlling_if().is_some() => self.test_action(Choice::Condition, w, c),
            "down" | "up" | "home" | "end" if panel.rows() > 0 => {
                let last = panel.rows() - 1;
                let index = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => panel.selected.map_or(last, |i| i.saturating_sub(1)),
                    _ => panel.selected.map_or(0, |i| (i + 1).min(last)),
                };
                panel.selected = Some(index);
                panel.scroll.scroll_to_item(index);
                w.focus(&panel.primary, c);
                c.notify();
            }
            _ => return,
        }
        c.stop_propagation();
    }

    pub(super) fn test_view(
        &self,
        panel: &Panel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let l = self.locale;
        let (body_id, scroll) = match &panel.guide {
            Some(guide) => ("test-help-body", &guide.scroll),
            None => ("test-results", &panel.scroll),
        };
        let mut body = div()
            .id(body_id)
            .debug_selector(move || body_id.into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .when(panel.guide.is_none() && panel.rows() > 0, |body| {
                body.role(Role::ListBox)
                    .aria_label(l.label(["Inspect steps", "Xem các bước"]))
            });
        let mut running = false;
        let mut color = theme.accent;
        let mut summary = None;
        let (title, action) = match &panel.state {
            State::Blocked(problems) => {
                color = theme.danger;
                if let Some(guide) = &panel.guide {
                    summary = Some(guide.heading.clone());
                    body = body.child(guide.view(theme));
                } else {
                    summary = Some(problem_summary(problems, l));
                    for (i, diagnostic) in problems.iter().enumerate() {
                        let (id, message) = issue(&diagnostic.problem, l);
                        body = match id {
                            Some(id) => {
                                let text =
                                    format!("{} · {message}", context(&diagnostic.location, l));
                                body.child(panel.row(i, id, Icon::Info, text, theme, cx))
                            }
                            None => body.child(message),
                        };
                    }
                }
                (
                    l.label(["Test unavailable", "Không thể chạy thử"]),
                    l.label(["Edit draft", "Sửa bản nháp"]),
                )
            }
            State::Ready(plan) => {
                let revision = l.label(["Revision", "Phiên bản"]);
                let steps = l.label(["steps on this path", "bước trên nhánh sẽ chạy"]);
                let hint = l.label([
                    "All steps checked. For If, change the value in Properties to try the other branch.",
                    "Đã kiểm tra mọi bước. Với If, đổi giá trị trong Thuộc tính để thử nhánh kia.",
                ]);
                body = body
                    .child(format!(
                        "{revision} {}  ·  {} {steps}",
                        plan.revision(),
                        plan.count()
                    ))
                    .child(div().mt_3().child(hint));
                (
                    l.label(["Ready to simulate", "Sẵn sàng mô phỏng"]),
                    l.label(["Simulate", "Mô phỏng"]),
                )
            }
            State::Started { test, .. } => {
                let title = match test.status() {
                    Status::Running => {
                        running = true;
                        l.label(["Simulating…", "Đang mô phỏng…"])
                    }
                    Status::Complete => {
                        color = theme.success;
                        l.label(["Simulation complete", "Mô phỏng hoàn tất"])
                    }
                    Status::Stopped => l.label(["Simulation stopped", "Đã dừng mô phỏng"]),
                    Status::TimedOut => {
                        color = theme.danger;
                        l.label(["30 s limit reached", "Đã hết 30 giây"])
                    }
                };
                summary = Some(format!(
                    "{} {}  ·  {} / {}",
                    l.label(["Revision", "Phiên bản"]),
                    test.plan().revision(),
                    test.results().len(),
                    test.plan().count()
                ));
                for (i, step) in test.results().iter().enumerate() {
                    let (icon, text) = match &step.outcome {
                        Outcome::Message(Some(value)) => (Icon::Log, format!("Log  ·  {value}")),
                        Outcome::Message(None) => (
                            Icon::Log,
                            l.label([
                                "Log · Text hidden. Inspect in Properties.",
                                "Log · Đã ẩn nội dung. Xem trong Thuộc tính.",
                            ])
                            .into(),
                        ),
                        Outcome::Branch(true) => (
                            Icon::Branch,
                            l.label(["If True → Then", "If Đúng → Thì"]).into(),
                        ),
                        Outcome::Branch(false) => (
                            Icon::Branch,
                            l.label(["If False → Else", "If Sai → Ngược lại"]).into(),
                        ),
                    };
                    body = body.child(panel.row(i, &step.id, icon, text, theme, cx));
                }
                (
                    title,
                    if running {
                        l.label(["Stop", "Dừng"])
                    } else {
                        l.label(["Done", "Xong"])
                    },
                )
            }
        };
        let action = if matches!(
            panel.selected_problem().map(|d| &d.problem),
            Some(Problem::BlankInput(..))
        ) {
            l.label(["Edit field", "Sửa trường"])
        } else if panel.target(l).is_some() {
            l.label(["Show step", "Xem bước"])
        } else {
            action
        };
        let cancel = l.label(["Back", "Quay lại"]);
        div()
            .id("draft-test")
            .role(Role::Dialog)
            .aria_label(title)
            .size_full()
            .bg(rgb(theme.workspace))
            .flex()
            .justify_center()
            .p_4()
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(20.))
            .text_color(rgb(theme.ink))
            .on_key_down(cx.listener(Self::test_key))
            .child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .rounded(px(metrics::DIALOG_RADIUS))
                    .bg(rgb(theme.panel))
                    .flex()
                    .flex_col()
                    .p_4()
                    .gap_3()
                    .child(
                        div()
                            .text_color(rgb(color))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::HEADING))
                            .child(title),
                    )
                    .child(div().text_color(rgb(theme.muted)).child(l.label([
                        "Test only · In memory. No file access or log writes.",
                        "Chỉ chạy thử trong bộ nhớ. Không truy cập tệp hay ghi log.",
                    ])))
                    .when_some(summary, |view, label| {
                        view.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("test-summary")
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(rgb(theme.muted))
                                        .when(panel.guide.is_some(), |title| {
                                            title
                                                .role(Role::Heading)
                                                .aria_level(2)
                                                .aria_label(label.clone())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.ink))
                                                .truncate()
                                        })
                                        .child(label),
                                )
                                .when(panel.selected_problem().is_some(), |bar| {
                                    bar.child(panel.help_button(l, theme, cx))
                                }),
                        )
                    })
                    .child(body)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .mr_auto()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(if running {
                                        l.label(["Esc · Stop", "Esc · Dừng"])
                                    } else if panel.guide.is_some() {
                                        l.label(["↑ ↓ · Esc to list", "↑ ↓ · Esc về danh sách"])
                                    } else if panel.rows() > 0 {
                                        "↑ ↓ · Enter · Esc"
                                    } else {
                                        "Esc"
                                    }),
                            )
                            .when(!matches!(panel.state, State::Started { .. }), |bar| {
                                bar.child(
                                    button(theme, "test-back")
                                        .px_3()
                                        .aria_label(cancel)
                                        .track_focus(&panel.back)
                                        .child(cancel)
                                        .on_click(cx.listener(|s, _, w, c| {
                                            s.test_action(Choice::Back, w, c)
                                        })),
                                )
                            })
                            .when_some(panel.controlling_if(), |bar, id| {
                                let show = l.label(["Show controlling If", "Xem điều kiện If"]);
                                bar.child(
                                    button(theme, "test-condition")
                                        .debug_selector(|| "test-condition".into())
                                        .px_2()
                                        .aria_label(format!("{show} · {}", id.as_str()))
                                        .track_focus(&panel.condition)
                                        .child("← If")
                                        .on_click(cx.listener(|s, _, w, c| {
                                            s.test_action(Choice::Condition, w, c)
                                        })),
                                )
                            })
                            .child(
                                button_base(theme, "test-action")
                                    .px_3()
                                    .debug_selector(|| "test-action".into())
                                    .track_focus(&panel.primary)
                                    .aria_label(action)
                                    .bg(rgb(theme.accent))
                                    .text_color(rgb(theme.accent_on))
                                    .child(action)
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.test_action(Choice::Primary, w, c)
                                    })),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    #[gpui::test]
    fn draft_test_runs_and_stops_without_editing(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let original =
            studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
        for stop in [true, false] {
            cx.simulate_keystrokes("f5");
            press(cx, "f1");
            assert!(studio.read_with(cx, |s, _| matches!(
                s.test_panel.as_ref().unwrap().state,
                State::Ready(_)
            )));
            press(cx, if stop { "space" } else { "enter" });
            cx.run_until_parked();
            press(cx, "f1");
            assert!(studio.read_with(cx, |s, _| s.test_panel.as_ref().unwrap().guide.is_none()));
            for tick in 0..4 {
                cx.executor().advance_clock(Duration::from_millis(310));
                cx.run_until_parked();
                if tick == 0 && stop {
                    cx.simulate_keystrokes("escape");
                }
            }
            studio.read_with(cx, |s, _| {
                let State::Started { test, .. } = &s.test_panel.as_ref().unwrap().state else {
                    panic!()
                };
                if stop {
                    assert_eq!(test.status(), Status::Stopped);
                    assert_eq!(test.results().len(), 1);
                } else {
                    assert_eq!(test.status(), Status::Complete);
                    assert_eq!(test.results()[2].id.as_str(), "accepted");
                }
            });
            cx.simulate_keystrokes("end");
            if stop {
                cx.simulate_keystrokes("escape");
            } else {
                press(cx, "enter");
            }
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    draft.selected.as_ref().unwrap().as_str(),
                    if stop { "intake" } else { "accepted" }
                );
                assert_eq!(draft.document(), &original);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_test_stopped_prefix_click_reveals_only_completed_steps(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        studio.update(cx, |s, _| {
            s.locale = Locale::Vi;
            s.document.editable_mut().unwrap().selected = None;
        });
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_keystrokes("f5");
        press(cx, "enter");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(310));
        cx.run_until_parked();
        let row = cx.debug_bounds("test-row-0").unwrap();
        cx.simulate_click(row.center(), Default::default());
        cx.simulate_keystrokes("end");
        studio.read_with(cx, |s, _| {
            let panel = s.test_panel.as_ref().unwrap();
            assert_eq!(panel.rows(), 0);
            assert!(panel.selected.is_none());
        });
        press(cx, "escape");
        cx.run_until_parked();
        let list = cx.debug_bounds("test-results").unwrap();
        let action = cx.debug_bounds("test-action").unwrap();
        let row = cx.debug_bounds("test-row-0").unwrap();
        assert!(action.right() <= px(352.) && action.bottom() <= px(320.));
        assert!(list.contains(&row.center()) && list.bottom() <= action.top());
        assert!(cx.debug_bounds("test-row-1").is_none());
        cx.simulate_click(row.center(), Default::default());
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "intake");
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
    }

    #[gpui::test]
    fn draft_test_links_to_blocked_step_without_reading(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_keystrokes("ctrl-o");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/read-csv.lwflow");
        cx.simulate_path_prompt_response(|_| Some(vec![path]));
        cx.run_until_parked();
        studio.update(cx, |s, _| {
            s.document.editable_mut().unwrap().selected = None;
            s.locale = Locale::Vi;
        });
        cx.simulate_keystrokes("ctrl-k v a l i d a t e enter");
        assert!(studio.read_with(cx, |s, _| matches!(
            &s.test_panel.as_ref().unwrap().state,
            State::Blocked(problems) if matches!(problems.as_slice(), [Diagnostic { problem: Problem::Unsupported(_, "csv.read"), location: Location::Main }])
        )));
        press(cx, "enter");
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_paths());
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "read");
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
    }
}

#[cfg(test)]
#[path = "draft_inspection_test.rs"]
mod inspection_test;
