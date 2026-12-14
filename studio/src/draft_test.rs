//! Explicit, effect-free draft test. The editor is out of the focus tree while
//! this screen owns the snapshot. Closing it drops the task and all results.
use super::*;
use lensweft_editor::Id;
use lensweft_runtime::simulation::{Outcome, Plan, Problem, Simulation, Status};
use lensweft_wait::StopSignal;
use std::time::Duration;

pub(super) struct Panel {
    state: State,
    primary: FocusHandle,
    back: FocusHandle,
    scroll: ScrollHandle,
}

enum State {
    Blocked(Problem),
    Ready(Plan),
    Started {
        test: Simulation,
        stop: StopSignal,
        _ticker: gpui::Task<()>,
    },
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

impl Studio {
    pub(super) fn check_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let state = match Plan::validate(draft.document(), &crate::model::SAMPLE_MESSAGES) {
            Ok(plan) => State::Ready(plan),
            Err(problem) => State::Blocked(problem),
        };
        self.cancel_resize();
        cx.stop_active_drag(window);
        let primary = cx.focus_handle().tab_stop(true);
        window.focus(&primary, cx);
        self.test_panel = Some(Panel {
            state,
            primary,
            back: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    fn test_action(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut panel) = self.test_panel.take() else {
            return;
        };
        let mut reveal = false;
        match panel.state {
            State::Ready(plan) if !back => {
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
            State::Blocked(ref problem) if !back => {
                if let Some(id) = issue(problem, self.locale).0
                    && let Some(draft) = self.document.editable_mut()
                {
                    draft.selected = Some(id.clone());
                    reveal = true;
                }
            }
            _ => {}
        }
        if self.test_panel.is_none() {
            window.focus(&self.focus, cx);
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
        let Some(panel) = &self.test_panel else {
            return;
        };
        if event.is_held {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "tab" => {
                let single_button = matches!(panel.state, State::Started { .. });
                w.focus(
                    if single_button || panel.back.is_focused(w) {
                        &panel.primary
                    } else {
                        &panel.back
                    },
                    c,
                );
            }
            "escape" => self.test_action(true, w, c),
            "down" | "up" => {
                let delta = if key == "down" { -60. } else { 60. };
                let mut offset = panel.scroll.offset();
                offset.y += px(delta);
                panel.scroll.set_offset(offset);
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
        let mut body = div()
            .id("test-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&panel.scroll);
        let mut running = false;
        let mut color = theme.accent;
        let (title, action) = match &panel.state {
            State::Blocked(problem) => {
                let (id, message) = issue(problem, l);
                color = theme.danger;
                if let Some(id) = id {
                    body = body.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(id.as_str().to_owned()),
                    );
                }
                body = body.child(message);
                (
                    l.label(["Test unavailable", "Không thể chạy thử"]),
                    if id.is_some() {
                        l.label(["Show step", "Xem bước"])
                    } else {
                        l.label(["Edit draft", "Sửa bản nháp"])
                    },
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
                body = body.child(format!(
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
                    body = body.child(
                        div()
                            .mt_2()
                            .border_t_1()
                            .border_color(rgb(theme.border))
                            .pt_2()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .text_color(rgb(theme.muted))
                                    .child(icon.glyph(theme.muted))
                                    .child(format!("{}   {}", i + 1, step.id.as_str())),
                            )
                            .child(div().mt_1().child(text)),
                    );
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
                                    .text_color(rgb(theme.muted))
                                    .child(if running {
                                        l.label(["Esc · Stop", "Esc · Dừng"])
                                    } else {
                                        "↑ ↓ · Esc"
                                    }),
                            )
                            .when(!matches!(panel.state, State::Started { .. }), |bar| {
                                bar.child(
                                    button(theme, "test-back")
                                        .px_3()
                                        .aria_label(cancel)
                                        .track_focus(&panel.back)
                                        .child(cancel)
                                        .on_click(
                                            cx.listener(|s, _, w, c| s.test_action(true, w, c)),
                                        ),
                                )
                            })
                            .child(
                                button_base(theme, "test-action")
                                    .px_3()
                                    .track_focus(&panel.primary)
                                    .aria_label(action)
                                    .bg(rgb(theme.accent))
                                    .text_color(rgb(theme.accent_on))
                                    .child(action)
                                    .on_click(cx.listener(|s, _, w, c| s.test_action(false, w, c))),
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
            assert!(studio.read_with(cx, |s, _| matches!(
                s.test_panel.as_ref().unwrap().state,
                State::Ready(_)
            )));
            press(cx, if stop { "space" } else { "enter" });
            cx.run_until_parked();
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
            cx.simulate_keystrokes("escape");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document(), &original);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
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
            s.test_panel.as_ref().unwrap().state,
            State::Blocked(Problem::Unsupported(_, "csv.read"))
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
