//! Native Studio owner of an admitted effect-free Runtime V1 visit.
use super::*;
use crate::catalog::Msg;
use gpui::Modifiers;
use lensweft_editor::{Scalar, Scope};
use lensweft_runtime::{
    run_control::{RunIdentity, StopProgress},
    runtime_v1::{self, Phase, Request, RunReport, StepUpdate, Value},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::{num::NonZeroU64, sync::mpsc, time::Duration};

pub(super) struct Panel {
    pin: DraftPin,
    origin: FocusHandle,
    launch: FocusHandle,
    stop: FocusHandle,
    back: FocusHandle,
    controls: run_results::Controls,
    inputs: Vec<(Id, String, Entity<TextInput>)>,
    unsupported_inputs: bool,
    active: Option<Active>,
}

impl Panel {
    pub(super) fn current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
    }
}

struct Active {
    visit: in_memory_run_visit::RunVisit,
    receipt: in_memory_run_visit::Receipt,
    workflow: Id,
    revision: u64,
    identity: RunIdentity,
    latest: Option<StepUpdate>,
    requested_stop: bool,
    disconnected: bool,
    report: Option<RunReport>,
}

impl Studio {
    pub(super) fn can_open_in_memory(&self, c: &App) -> bool {
        self.in_memory.is_none()
            && !self.blocked(c)
            && self.document.editable().is_some()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.smart_layout_preview.is_none()
    }

    pub(super) fn open_in_memory(
        &mut self,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.can_open_in_memory(c)
            || view_pin.is_some_and(|pin| !pin.matches(self))
        {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let draft = self.document.editable().expect("checked editable draft");
        // Discover the actual referenced declarations, not every declared input.
        // This is a presentation hint only: the coordinator still exclusively
        // admits the operation, its bindings, limits and both syntactic arms.
        let mut references = std::collections::HashSet::new();
        let mut pending: Vec<_> = draft.document().body().iter().collect();
        while let Some(node) = pending.pop() {
            match node {
                lensweft_editor::Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => {
                    for value in action.bindings().inputs.values() {
                        if let lensweft_editor::Input::Variable(id) = value {
                            references.insert(id.clone());
                        }
                    }
                }
                lensweft_editor::Node::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    pending.extend(then_body);
                    pending.extend(else_body);
                }
                _ => {}
            }
        }
        let referenced: Vec<_> = draft
            .document()
            .variables()
            .iter()
            .filter(|v| v.scope == Scope::Input && references.contains(&v.id))
            .collect();
        // The initial host supports a small explicit set of Text controls.
        // Unused declarations (including unsupported kinds) are never submitted.
        let unsupported_inputs =
            referenced.len() > 4 || referenced.iter().any(|v| v.ty != Scalar::Text);
        let theme = self.theme();
        let label = self.locale.label(Msg::Source(
            "Text input for this run",
            "Văn bản đầu vào của lượt chạy",
        ));
        let inputs: Vec<_> = if unsupported_inputs {
            Vec::new()
        } else {
            referenced
                .into_iter()
                .map(|var| {
                    (
                        var.id.clone(),
                        var.name.clone(),
                        c.new(|cx| TextInput::new(theme, "", label, cx)),
                    )
                })
                .collect()
        };
        let launch = c.focus_handle().tab_stop(true);
        let back = c.focus_handle().tab_stop(true);
        let focused = inputs
            .first()
            .map(|(_, _, input)| input.focus_handle(c))
            .unwrap_or_else(|| {
                if unsupported_inputs {
                    back.clone()
                } else {
                    launch.clone()
                }
            });
        self.in_memory = Some(Panel {
            pin,
            origin: w.focused(c).unwrap_or_else(|| self.focus.clone()),
            launch,
            stop: c.focus_handle().tab_stop(true),
            back,
            controls: run_results::Controls::new(c),
            inputs,
            unsupported_inputs,
            active: None,
        });
        w.focus(&focused, c);
        c.notify();
    }

    fn close_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(panel) = self.in_memory.take() {
            if panel.pin.matches(self) {
                let pin = panel.pin;
                let origin = panel.origin;
                w.focus(&self.focus, c);
                c.on_next_frame(w, move |s, w, c| {
                    if pin.matches(s)
                        && s.in_memory.is_none()
                        && w.is_window_active()
                        && s.focus.is_focused(w)
                        && origin.is_rendered(w)
                    {
                        w.focus(&origin, c);
                    }
                });
            }
            c.notify();
        }
    }

    fn invoke_in_memory_action(
        &mut self,
        painted: &FocusHandle,
        stopping: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && if stopping {
                        &panel.stop == painted
                            && panel.active.as_ref().is_some_and(|active| {
                                active.report.is_none()
                                    && !active.requested_stop
                                    && !active.disconnected
                            })
                    } else {
                        &panel.launch == painted
                            && panel.active.is_none()
                            && !panel.unsupported_inputs
                    }
            });
        if valid {
            if stopping {
                self.stop_in_memory(w, c);
            } else {
                self.start_in_memory(w, c);
            }
        }
    }

    fn invoke_in_memory_back(
        &mut self,
        painted: &FocusHandle,
        results: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && if results {
                        &panel.controls.back == painted
                            && panel
                                .active
                                .as_ref()
                                .is_some_and(|active| active.report.is_some())
                    } else {
                        &panel.back == painted
                            && panel
                                .active
                                .as_ref()
                                .is_none_or(|active| active.report.is_none())
                    }
            });
        if valid {
            self.close_in_memory(w, c);
        }
    }

    fn start_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if panel.active.is_some()
            || panel.unsupported_inputs
            || !panel.pin.matches(self)
            || !w.is_window_active()
            || !panel.launch.is_rendered(w)
            || panel
                .inputs
                .iter()
                .any(|(_, _, input)| input.read(c).is_composing())
        {
            self.in_memory = Some(panel);
            return;
        }
        let draft = self.document.editable().expect("matching draft pin");
        let Ok(wire) = draft.portable_test_wire() else {
            self.in_memory = Some(panel);
            return;
        };
        let hash: [u8; 32] = Sha256::digest(&wire).into();
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        let Some(next) = self
            .in_memory_generation
            .checked_add(1)
            .and_then(NonZeroU64::new)
        else {
            self.in_memory = Some(panel);
            return;
        };
        let Some((visit, receipt, control)) = in_memory_run_visit::RunVisit::capture(self, next)
        else {
            self.in_memory = Some(panel);
            return;
        };
        let mut inputs = HashMap::new();
        for (id, _, input) in panel.inputs.drain(..) {
            inputs.insert(id, Value::Text(input.read(c).value().to_owned()));
        }
        self.in_memory_generation = next.get();
        panel.active = Some(Active {
            visit,
            receipt: receipt.clone(),
            workflow: workflow.clone(),
            revision,
            identity: RunIdentity {
                run: next,
                attempt: NonZeroU64::MIN,
                revision: hash,
            },
            latest: None,
            requested_stop: false,
            disconnected: false,
            report: None,
        });
        let stop = panel.stop.clone();
        self.in_memory = Some(panel);
        w.focus(&stop, c);
        c.notify();
        // The immutable wire and synthetic/user-provided values stay in memory.
        // The Runtime coordinator performs whole-document preflight before any step.
        let (events, observations) = mpsc::sync_channel(16);
        let (terminal, report) = mpsc::sync_channel(1);
        let deadline = Deadline::after(Duration::from_secs(2)).expect("valid fixed duration");
        let executor = c.background_executor().clone();
        executor
            .spawn(async move {
                let result = runtime_v1::run_observed(
                    Request {
                        workflow: &wire,
                        workflow_id: &workflow,
                        revision,
                        revision_hash: hash,
                        generation: next.get(),
                        inputs: &inputs,
                        control: &control,
                        deadline,
                    },
                    &events,
                );
                let _ = terminal.try_send(result);
            })
            .detach();
        c.spawn_in(w, async move |this, cx| {
            loop {
                let (completed, disconnected) = match report.try_recv() {
                    Ok(report) => (Some(report), false),
                    Err(mpsc::TryRecvError::Empty) => (None, false),
                    Err(mpsc::TryRecvError::Disconnected) => (None, true),
                };
                let updates: Vec<_> = observations.try_iter().take(16).collect();
                let continuing = this.update_in(cx, |s, w, c| {
                    s.apply_in_memory_observation(
                        &receipt,
                        next,
                        updates,
                        (completed, disconnected),
                        w,
                        c,
                    )
                });
                if !matches!(continuing, Ok(true)) {
                    break;
                }
                executor.timer(Duration::from_millis(16)).await;
            }
        })
        .detach();
    }

    fn apply_in_memory_observation(
        &mut self,
        receipt: &in_memory_run_visit::Receipt,
        generation: NonZeroU64,
        updates: Vec<StepUpdate>,
        terminal: (Option<RunReport>, bool),
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(mut panel) = self.in_memory.take() else {
            return false;
        };
        let Some(active) = panel.active.as_mut() else {
            self.in_memory = Some(panel);
            return false;
        };
        if !active.visit.accepts(self, receipt, generation) {
            // A retired task cannot close a newer modal.
            self.in_memory = Some(panel);
            return false;
        }
        let mut changed = false;
        let (completed, disconnected) = terminal;
        for update in updates {
            if update.workflow_id != active.workflow
                || update.revision != active.revision
                || update.generation != generation.get()
                || active
                    .latest
                    .as_ref()
                    .is_some_and(|last| update.ordinal <= last.ordinal)
            {
                continue;
            }
            active.latest = Some(update);
            changed = true;
        }
        if let Some(mut finished) = completed
            && finished.workflow_id == active.workflow
            && finished.revision == active.revision
            && finished.generation == generation.get()
            && active.visit.finish(self, receipt, generation)
        {
            // A Stop request cannot be followed by newly presented values.
            if active.requested_stop {
                finished.outputs.clear();
            }
            active.report = Some(finished);
            w.focus(&panel.controls.reading, c);
            changed = true;
        }
        if disconnected && active.report.is_none() {
            active.disconnected = true;
            w.focus(&panel.back, c);
            changed = true;
        }
        let keep_polling = active.report.is_none() && !active.disconnected;
        self.in_memory = Some(panel);
        if changed {
            c.notify();
        }
        keep_polling
    }

    fn stop_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if let Some(active) = panel.active.as_mut()
            && active
                .visit
                .request_stop(self, &active.receipt, active.identity.run)
        {
            active.requested_stop = true;
            w.focus(&panel.back, c);
            c.notify();
        }
        self.in_memory = Some(panel);
    }

    pub(super) fn in_memory_view(&self, panel: &Panel, c: &Context<Self>) -> AnyElement {
        let theme = self.theme();
        let l = self.locale;
        let msg = |en, vi| l.label(Msg::Source(en, vi));
        let title = msg("Run in memory", "Chạy trong bộ nhớ");
        if let Some(active) = &panel.active
            && let Some(report) = &active.report
        {
            let owner = c.entity().downgrade();
            let painted_back = panel.controls.back.clone();
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_3()
                .bg(rgb(theme.panel))
                .child(run_results::render_native_report(
                    run_results::NativeReport {
                        identity: active.identity,
                        report,
                        stop: if active.requested_stop {
                            StopProgress::Requested
                        } else {
                            StopProgress::Unrequested
                        },
                        outputs_visible: !active.requested_stop && panel.pin.matches(self),
                    },
                    &panel.controls,
                    (l, theme),
                    move |w, c| {
                        let _ = owner
                            .update(c, |s, c| s.invoke_in_memory_back(&painted_back, true, w, c));
                    },
                ))
                .into_any_element();
        }
        let active = panel.active.as_ref();
        let action = if active.is_some() {
            &panel.stop
        } else {
            &panel.launch
        };
        let action_label = if active.is_some() {
            msg("Stop", "Dừng")
        } else {
            msg("Run", "Chạy")
        };
        let info = if panel.unsupported_inputs {
            msg(
                "Run currently supports up to four referenced Text inputs. Check the input declarations.",
                "Lượt chạy hiện hỗ trợ tối đa bốn đầu vào Văn bản được tham chiếu. Hãy kiểm tra khai báo.",
            )
        } else if active.is_some_and(|a| a.disconnected) {
            msg(
                "No final report was received",
                "Chưa nhận được kết quả cuối",
            )
        } else if active.is_some_and(|a| a.requested_stop) {
            msg("Stop requested", "Đã yêu cầu dừng")
        } else if active.is_some() {
            msg(
                "Checking and running the captured draft",
                "Đang kiểm tra và chạy bản nháp đã chụp",
            )
        } else {
            msg(
                "Values stay in this run. This does not change the draft.",
                "Giá trị chỉ dùng trong lượt chạy này, không đổi bản nháp.",
            )
        };
        let input_focus: Vec<_> = panel
            .inputs
            .iter()
            .map(|(_, _, input)| input.focus_handle(c))
            .collect();
        let action_focus = action.clone();
        let back = panel.back.clone();
        let key_back = back.clone();
        let click_back = back.clone();
        let click_action = action.clone();
        let stopping = active.is_some();
        let enabled = !panel.unsupported_inputs
            && active.is_none_or(|a| !a.requested_stop && !a.disconnected);
        let container = settings::dialog_shell("runtime-v1-dialog", title, theme)
            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                if e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && e.keystroke.key == "escape"
                {
                    s.invoke_in_memory_back(&key_back, false, w, c);
                } else if e.keystroke.key == "tab"
                    && (e.keystroke.modifiers == Modifiers::default()
                        || e.keystroke.modifiers == Modifiers::shift())
                {
                    let order: Vec<_> = input_focus
                        .iter()
                        .chain(enabled.then_some(&action_focus))
                        .chain(Some(&key_back))
                        .filter(|focus| focus.is_rendered(w))
                        .collect();
                    if let Some(index) = order.iter().position(|focus| focus.is_focused(w)) {
                        let by = if e.keystroke.modifiers.shift {
                            order.len() - 1
                        } else {
                            1
                        };
                        w.focus(order[(index + by) % order.len()], c);
                    }
                } else if enabled
                    && action_focus.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    s.invoke_in_memory_action(&action_focus, stopping, w, c);
                } else if key_back.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    s.invoke_in_memory_back(&key_back, false, w, c);
                } else {
                    return;
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .text_size(px(metrics::HEADING))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().id("runtime-v1-status").role(Role::Status).child(info))
                    .children(panel.inputs.iter().map(|(id, name, input)| {
                        let stable = id.as_str().to_owned();
                        let selector = format!("runtime-v1-input-{stable}");
                        div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector.clone())
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(metrics::BODY))
                                    .child(format!("{name} · {stable}")),
                            )
                            .child(input.clone())
                    }))
                    .when_some(active.and_then(|a| a.latest.as_ref()), |body, update| {
                        let stable = update.event.node.as_str().to_owned();
                        let phase = match update.event.phase {
                            Phase::Started => msg("Executing", "Đang chạy"),
                            Phase::Completed => msg("Step completed", "Đã xong bước"),
                            Phase::Selected(_) => msg("Branch selected", "Đã chọn nhánh"),
                        };
                        body.child(
                            div()
                                .id("runtime-v1-current-step")
                                .role(Role::Status)
                                .child(format!("{phase} · {stable}")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                button(theme, (ElementId::from(&back), "runtime-v1-back"))
                                    .track_focus(&back)
                                    .px_3()
                                    .child(msg("Back", "Quay lại"))
                                    .on_click(c.listener(move |s, _, w, c| {
                                        s.invoke_in_memory_back(&click_back, false, w, c)
                                    })),
                            )
                            .when(enabled, |bar| {
                                bar.child(
                                    button(theme, (ElementId::from(action), "runtime-v1-submit"))
                                        .debug_selector(|| "runtime-v1-submit".into())
                                        .track_focus(action)
                                        .px_3()
                                        .child(action_label)
                                        .on_click(c.listener(move |s, _, w, c| {
                                            s.invoke_in_memory_action(&click_action, stopping, w, c)
                                        })),
                                )
                            }),
                    ),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_3()
            .bg(rgb(theme.panel))
            .child(container)
            .into_any_element()
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{
        Bindings, Command, EditorSession, Input, InsertionSlot, Variable, WorkflowDocument,
        workflow::WorkflowDraft,
    };

    #[gpui::test]
    fn studio_runtime_v1_runs_real_editor_authored_trim_then_replace_without_mutation(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |text: &str| Id::new(text).unwrap();
        let snapshot = |s: &Studio, _: &App| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.is_dirty(),
            )
        };
        let draw = |test: &mut VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(1024.), px(768.))
            });
            test.simulate_accessibility_activation();
            let output = |key| Variable {
                id: id(key),
                name: "Order label".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            };
            let doc = WorkflowDocument::with_variables(
                id("order_labels"),
                7,
                vec![],
                vec![output("normalized_label"), output("trimmed_label")],
            )
            .unwrap();
            // The fixture authors both steps through incumbent Editor commands,
            // not a hand-written workflow wire or a synthetic result.
            let mut authored = WorkflowDraft::new("Order labels", EditorSession::new(doc));
            for (node, left, name, fields, result) in [
                (
                    "trim_order",
                    None,
                    "text.trim",
                    vec![(
                        "text".to_owned(),
                        Input::Text("  Đơn/2026/08\u{2003}".into()),
                    )],
                    "trimmed_label",
                ),
                (
                    "replace_order",
                    Some("trim_order"),
                    "text.replace",
                    vec![
                        ("text".to_owned(), Input::Variable(id("trimmed_label"))),
                        ("from".to_owned(), Input::Text("/".into())),
                        ("to".to_owned(), Input::Text("-".into())),
                    ],
                    "normalized_label",
                ),
            ] {
                let doc = authored.editor().document();
                let slot = InsertionSlot {
                    workflow: doc.id().clone(),
                    revision: doc.revision(),
                    scope: vec![],
                    left: left.map(id),
                    right: None,
                };
                let action = Action::catalog(
                    name,
                    1,
                    Bindings {
                        inputs: fields.into_iter().collect(),
                        outputs: [("text".into(), id(result))].into(),
                    },
                )
                .unwrap();
                authored
                    .dispatch(Command::InsertAction {
                        slot,
                        node_id: id(node),
                        action,
                    })
                    .unwrap();
            }
            let wire = authored.to_bytes().unwrap();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                let mut draft = Draft::new(authored);
                draft.selected = Some(id("trim_order"));
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            let before = studio.read_with(test, snapshot);
            assert_eq!(before.0, wire);
            if locale == Locale::En {
                let hit = test.debug_bounds("runtime-v1-run").unwrap();
                test.simulate_click(hit.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("ctrl-f5");
            }
            draw(test);
            let (old_launch, old_back) = studio.read_with(test, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                (panel.launch.clone(), panel.back.clone())
            });
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test
                    .debug_bounds("run-results-output-normalized_label")
                    .is_some()
                {
                    break;
                }
            }
            assert!(
                test.debug_bounds("run-results-output-trimmed_label")
                    .is_some()
            );
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            test.update(|w, c| {
                let ax = w.debug_a11y_tree_json().unwrap();
                assert!(ax.contains("Đơn-2026-08") && ax.contains("Đơn/2026/08"));
                let s = studio.read(c);
                let report = s
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .report
                    .as_ref()
                    .unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert_eq!(
                    report
                        .events
                        .iter()
                        .map(|e| (e.node.as_str(), e.phase))
                        .collect::<Vec<_>>(),
                    [
                        ("trim_order", Phase::Started),
                        ("trim_order", Phase::Completed),
                        ("replace_order", Phase::Started),
                        ("replace_order", Phase::Completed)
                    ]
                );
                assert!(s.test_panel.is_none() && s.debugger.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(
                test.debug_bounds("run-results-output-trimmed_label")
                    .is_none()
            );
            assert!(test.debug_bounds("run-results-reading").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            studio.update_in(test, |s, w, c| {
                s.invoke_in_memory_action(&old_launch, false, w, c);
                s.invoke_in_memory_back(&old_back, false, w, c);
                assert!(
                    s.in_memory
                        .as_ref()
                        .is_some_and(|panel| panel.active.is_none())
                );
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }
    #[gpui::test]
    fn runtime_run_requests_only_exact_referenced_text_inputs_and_executes_them(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |v: &str| Id::new(v).unwrap();
        let vars: Vec<Variable> = [
            ("source", "Source", Scope::Input, Scalar::Text),
            ("replacement", "Replacement", Scope::Input, Scalar::Text),
            ("unused_flag", "Unrelated", Scope::Input, Scalar::Boolean),
            ("result", "Result", Scope::Output, Scalar::Text),
        ]
        .into_iter()
        .map(|(key, name, scope, ty)| Variable {
            id: id(key),
            name: name.into(),
            scope,
            ty,
        })
        .collect();
        for locale in [Locale::En, Locale::Vi] {
            let doc =
                WorkflowDocument::with_variables(id("runtime_inputs"), 0, vec![], vars.clone())
                    .unwrap();
            let mut authored = WorkflowDraft::new("Run with two inputs", EditorSession::new(doc));
            let doc = authored.editor().document();
            let slot = InsertionSlot {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                scope: vec![],
                left: None,
                right: None,
            };
            let action = Action::catalog(
                "text.replace",
                1,
                Bindings {
                    inputs: [
                        ("text".into(), Input::Variable(id("source"))),
                        ("from".into(), Input::Text("/".into())),
                        ("to".into(), Input::Variable(id("replacement"))),
                    ]
                    .into(),
                    outputs: [("text".into(), id("result"))].into(),
                },
            )
            .unwrap();
            authored
                .dispatch(Command::InsertAction {
                    slot,
                    node_id: id("replace"),
                    action,
                })
                .unwrap();
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(1024.), px(768.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(authored))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-input-source").is_some());
            assert!(test.debug_bounds("runtime-v1-input-replacement").is_some());
            assert!(test.debug_bounds("runtime-v1-input-unused_flag").is_none());
            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(p.inputs.len(), 2);
                assert!(p.inputs[0].2.focus_handle(c).is_focused(w));
            });
            test.simulate_input("Đơn/2026/08");
            test.simulate_keystrokes("tab");
            draw(test);
            test.update(|w, c| {
                assert!(
                    studio.read(c).in_memory.as_ref().unwrap().inputs[1]
                        .2
                        .focus_handle(c)
                        .is_focused(w)
                )
            });
            test.simulate_input("-");
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-output-result").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("run-results-output-result").is_some());
            test.update(|w, c| {
                assert!(w.debug_a11y_tree_json().unwrap().contains("Đơn-2026-08"));
                assert_eq!(snapshot(studio.read(c), c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("run-results-output-result").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }
}
