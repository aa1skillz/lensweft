//! Properties when no step is chosen: the workflow in four rows and what to do
//! next. Everything here is from the workflow and its last run.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::Scope;

type Act = fn(&mut Studio, &mut Window, &mut Context<Studio>);

/// Every step, also those in loops and conditions.
fn steps(draft: &Draft) -> usize {
    let mut pending: Vec<_> = draft.document().body().iter().collect();
    let mut found = 0;
    while let Some(node) = pending.pop() {
        found += 1;
        match node {
            Node::Action { .. } | Node::Control { .. } | Node::Call { .. } => {}
            Node::ForEach { body, .. } => pending.extend(body),
            Node::Try {
                body, catch_body, ..
            } => pending.extend(body.iter().chain(catch_body)),
            Node::If {
                then_body,
                else_body,
                ..
            }
            | Node::IfV2 {
                then_body,
                else_body,
                ..
            } => pending.extend(then_body.iter().chain(else_body)),
        }
    }
    found
}

impl Studio {
    fn current_flow_summary(&self, pin: &DraftPin, w: &Window, c: &App) -> bool {
        w.is_window_active()
            && self.flow_summary_focus.is_rendered(w)
            && pin.matches(self)
            && !self.blocked(c)
            && self.can_open_in_memory(c)
            && self.show_panel(Panel::Properties, w)
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.selected_node().is_none())
    }

    /// Without a chosen step the head of Properties names the workflow.
    pub(super) fn flow_title(&self, _: &Draft, theme: Theme) -> Div {
        let title = self.document.title();
        let name = title.strip_suffix(".lwflow").unwrap_or(&title).to_owned();
        let none = self
            .locale
            .label(Msg::Source("No step chosen", "Chưa chọn bước nào"));
        div()
            .min_w_0()
            .child(
                div()
                    .id("r4-flow-summary-name")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(name.clone())
                    .line_clamp(2)
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(metrics::CAPTION_LINE))
                    .text_color(rgb(theme.muted))
                    .child(none),
            )
    }

    /// What the workflow is, and the one thing to do next.
    pub(super) fn flow_summary(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let title = self.document.title();
        let name = title.strip_suffix(".lwflow").unwrap_or(&title).to_owned();
        let document = draft.document();
        let steps = steps(draft);
        let files = in_memory_run::files::Files::of(draft, document, locale, cx);
        let asks = { document.variables().iter() }
            .filter(|one| {
                one.scope == Scope::Input
                    && !files.covers(&one.id)
                    && document.saved_value(&one.id).is_none()
            })
            .map(|one| one.name.clone());
        let nothing = |names: Vec<String>| match names.is_empty() {
            true => say("Nothing", "Không có").to_owned(),
            false => names.join(", "),
        };
        let last = match &self.results {
            // Without the list of runs nothing can be said, so nothing is.
            None => self.last_run_told().or_else(|| {
                let never = say("Not run yet", "Chưa chạy").to_owned();
                self.no_run_told().is_none().then_some(never)
            }),
            Some(last) if self.last_run_is_old() => Some(format!(
                "{}. {}",
                last.heading(locale),
                say("The steps changed since", "Các bước đã đổi sau đó")
            )),
            Some(last) => Some(last.heading(locale)),
        };
        let row = |label, value: String| step_summary::Row {
            table: None,
            ink: None,
            label,
            tip: Some(value.clone().into()),
            value: value.into(),
            icon: None,
            two_lines: false,
        };
        let mut rows = vec![
            row(Msg::Source("Steps", "Các bước"), steps.to_string()),
            row(
                Msg::Source("Files it reads", "Tệp cần đọc"),
                nothing(files.asked()),
            ),
            row(
                Msg::Source("Asks for", "Hỏi khi chạy"),
                nothing(asks.collect()),
            ),
        ];
        rows.extend(last.map(|last| step_summary::Row {
            two_lines: true,
            ..row(Msg::Source("Last run", "Lần chạy cuối"), last)
        }));
        // Run stays on the bar and is not here a second time.
        let (next, press_next) = if steps == 0 {
            let go: Act = |s, w, c| s.execute(palette::Command::Insert, w, c);
            (
                say("Add the first step.", "Thêm bước đầu tiên."),
                Some((say("Add a step", "Thêm bước"), Icon::Plus, go)),
            )
        } else if self.results.is_some() {
            (
                say(
                    "What the last run gave is in Results, below the workflow.",
                    "Kết quả lượt chạy gần nhất nằm trong Kết quả, bên dưới quy trình.",
                ),
                None,
            )
        } else {
            (
                say(
                    "Press Run to see what comes out.",
                    "Nhấn Chạy để xem kết quả.",
                ),
                None,
            )
        };
        let parts = Parts::new(theme, Density::Compact);
        // Both act only on the workflow that they were painted for.
        let press = |id: &'static str, kind, words: &'static str, icon, act: Act| {
            let pin = DraftPin::for_draft(&self.document_session, draft);
            let go = Rc::new(move |s: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                if s.current_flow_summary(&pin, w, c) {
                    act(s, w, c);
                }
            });
            let key = go.clone();
            parts
                .action(id, kind, words)
                .debug_selector(move || id.into())
                .key_context("ActivateChoice")
                .gap(px(6.))
                .child(parts.action_icon(kind, icon))
                .child(words)
                .on_click(cx.listener(move |s, _, w, c| go(s, w, c)))
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key(s, w, c)))
        };
        let heading = |id: &'static str, words: String, level| {
            div()
                .id(id)
                .role(Role::Heading)
                .aria_level(level)
                .aria_label(words.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_normal()
                .child(words)
        };
        let quiet = |words| {
            div()
                .text_color(rgb(theme.muted))
                .whitespace_normal()
                .child(words)
        };
        div().px_3().pb_3().child(
            div()
                .id("r4-flow-summary")
                .debug_selector(|| "r4-flow-summary".into())
                .role(Role::Group)
                .aria_label(name.clone())
                .flex()
                .flex_col()
                .gap_3()
                .min_w_0()
                .child(step_summary::rows(rows, locale, theme, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(heading(
                            "flow-next-title",
                            say("Next", "Việc tiếp theo").to_owned(),
                            3,
                        ))
                        .child(
                            quiet(next)
                                .id("flow-next-words")
                                .role(Role::Note)
                                .aria_label(next),
                        ),
                )
                .children(press_next.map(|(words, icon, go)| {
                    press("flow-next", Button::Secondary, words, icon, go)
                        .track_focus(&self.flow_summary_focus)
                })),
        )
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{
        EditorSession, Scalar, Variable, WorkflowDocument, workflow::WorkflowDraft,
    };
    fn fixture() -> Draft {
        let id = |s: &str| Id::new(s).unwrap();
        let log = |s| Node::Action {
            id: id(s),
            action: Action::Log {
                message: "synthetic".into(),
            },
        };
        let doc = WorkflowDocument::with_variables(
            id("flow_contract"),
            1,
            vec![Node::If {
                id: id("guard"),
                condition: false,
                then_body: vec![log("one")],
                else_body: vec![log("two")],
            }],
            vec![
                Variable {
                    id: id("input_text"),
                    name: "Request".into(),
                    ty: Scalar::Text,
                    scope: Scope::Input,
                },
                Variable {
                    id: id("output_record"),
                    name: "Response".into(),
                    ty: Scalar::Record,
                    scope: Scope::Output,
                },
                Variable {
                    id: id("local_flag"),
                    name: "Flag".into(),
                    ty: Scalar::Boolean,
                    scope: Scope::Local,
                },
            ],
        )
        .unwrap();
        Draft::new(WorkflowDraft::new(
            "Flow contract fixture",
            EditorSession::new(doc),
        ))
    }
    #[gpui::test]
    fn properties_without_a_step_say_what_to_do_next(cx: &mut TestAppContext) {
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(640.), px(480.))),
        ] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, c);
                w.activate_window();
                s.document.editable_mut().unwrap().selected = None;
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                let d = s.document.editable().unwrap();
                assert_eq!(steps(d), 3);
                (d.workflow_bytes(), d.editor().history_state())
            });
            let draw = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, c| {
                        w.simulate_next_frame(c);
                        w.refresh();
                        w.draw(c).clear(c);
                    });
                }
            };
            draw(test);
            assert!(test.debug_bounds("r4-flow-summary").is_some());
            // No label breaks, so all rows are equally high.
            let one = test.debug_bounds("step-summary-Steps").unwrap().size.height;
            for label in ["Files it reads", "Asks for", "Last run"] {
                let selector: &'static str = format!("step-summary-{label}").leak();
                let row = test.debug_bounds(selector).expect(selector);
                assert_eq!(row.size.height, one, "{label}");
            }
            let said = test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap().values();
                nodes
                    .filter_map(|n| Some(n["aria"]["label"].as_str()?.to_owned()))
                    .collect::<Vec<_>>()
            });
            let words = match locale {
                Locale::Vi => [
                    "Các bước: 3",
                    "Hỏi khi chạy: Request",
                    "Nhấn Chạy để xem kết quả.",
                    "Lần chạy cuối: Chưa chạy",
                ],
                _ => [
                    "Steps: 3",
                    "Asks for: Request",
                    "Press Run to see what comes out.",
                    "Last run: Not run yet",
                ],
            };
            for words in words.into_iter().chain(["Flow contract fixture"]) {
                assert!(said.iter().any(|one| one == words), "{words}: {said:?}");
            }
            assert!(
                test.debug_bounds("flow-next").is_none(),
                "Run is on the bar"
            );
            assert!(test.debug_bounds("flow-data").is_none());
            let data = test.debug_bounds("data-tab").unwrap().center();
            // Without room for the panel it is a button on the canvas.
            let tabs = test.debug_bounds("left-panel-tabs");
            assert!(tabs.is_none_or(|tabs| tabs.contains(&data)));
            test.simulate_click(data, gpui::Modifiers::default());
            draw(test);
            let canvas = test.debug_bounds("designer-scroll").unwrap();
            let panel = test.debug_bounds("data-page").unwrap();
            assert!(tabs.is_none() || panel.right() <= canvas.left());
            assert!(test.debug_bounds("lower-bar").is_none());
            studio.read_with(test, |s, _| {
                assert!(s.data_open());
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    /// An empty workflow has one thing to do: its first step.
    #[gpui::test]
    fn an_empty_workflow_offers_its_first_step(cx: &mut TestAppContext) {
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        studio.update_in(test, |s, w, c| {
            let doc =
                WorkflowDocument::with_variables(Id::new("empty").unwrap(), 1, vec![], vec![]);
            let draft = Draft::new(WorkflowDraft::new(
                "Empty",
                EditorSession::new(doc.unwrap()),
            ));
            s.replace_document(Document::Editable(Box::new(draft)), "Empty", w, c);
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        for _ in 0..3 {
            test.run_until_parked();
            test.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
        let next = test.debug_bounds("flow-next").unwrap().center();
        test.simulate_click(next, gpui::Modifiers::default());
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.picker.is_some()));
    }
}
