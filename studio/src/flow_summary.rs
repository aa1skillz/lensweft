//! R4-07: document-level Properties when no authored step is selected.
//! Counts and declarations come from the current authored workflow, not a
//! catalog census, simulated values, or a retained execution report.
use super::*;
use lensweft_editor::Scope;

#[derive(Debug, PartialEq, Eq)]
struct SummaryCounts {
    actions: usize,
    branches: usize,
    inputs: usize,
    outputs: usize,
    locals: usize,
}
fn counts(draft: &Draft) -> SummaryCounts {
    let mut result = SummaryCounts {
        actions: 0,
        branches: 0,
        inputs: 0,
        outputs: 0,
        locals: 0,
    };
    let mut pending: Vec<_> = draft.document().body().iter().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::Action { .. } | Node::Call { .. } => result.actions += 1,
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
            } => {
                result.branches += 1;
                pending.extend(then_body);
                pending.extend(else_body);
            }
        }
    }
    for variable in draft.document().variables() {
        match variable.scope {
            Scope::Input => result.inputs += 1,
            Scope::Output => result.outputs += 1,
            Scope::Local => result.locals += 1,
        }
    }
    result
}
impl Studio {
    fn current_flow_summary(&self, pin: &DraftPin, w: &Window, c: &App) -> bool {
        w.is_window_active()
            && self.flow_summary_focus.is_rendered(w)
            && pin.matches(self)
            && !self.blocked(c)
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.in_memory.is_none()
            && self.show_panel(Panel::Properties, w)
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.selected_node().is_none())
    }
    fn edit_flow_contract(&mut self, pin: &DraftPin, w: &mut Window, c: &mut Context<Self>) {
        if self.current_flow_summary(pin, w, c) && self.flow_summary_focus.is_focused(w) {
            self.open_variables(w, c);
        }
    }
    pub(super) fn flow_summary(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Div {
        const MAX_ROWS: usize = 24;
        let locale = self.locale;
        let title = locale.label(Msg::Source(
            "Workflow inputs and results",
            "Đầu vào và kết quả của quy trình",
        ));
        let summary = counts(draft);
        let name = draft.workflow_draft().name().to_owned();
        let count_text = format!(
            "{}: {} · {}: {}",
            locale.label(Msg::Source("Actions", "Hành động")),
            summary.actions,
            locale.label(Msg::Source("Conditions", "Điều kiện")),
            summary.branches
        );
        let local_count = format!(
            "{}: {}",
            locale.label(Msg::Source("Local variables", "Biến cục bộ")),
            summary.locals
        );
        let edit = locale.label(Msg::Source(
            "Edit inputs and variables",
            "Sửa đầu vào và biến",
        ));
        let edit_pin = DraftPin::for_draft(&self.document_session, draft);
        let key = DraftPin::for_draft(&self.document_session, draft);
        let press = DraftPin::for_draft(&self.document_session, draft);
        let edit_id = ElementId::from(format!(
            "r4-flow-contract-edit-{:p}-{}",
            Rc::as_ptr(&self.document_session),
            draft.document().revision()
        ));
        div().p_3().child(
            div().id("r4-flow-summary").debug_selector(||"r4-flow-summary".into())
                .role(Role::Group).aria_label(title).flex().flex_col().gap_2().min_w_0()
                .child(div().id("r4-flow-summary-name").debug_selector(||"r4-flow-summary-name".into())
                    .role(Role::Heading).aria_level(2).aria_label(name.clone()).font_weight(FontWeight::SEMIBOLD)
                    .min_w_0().flex().items_start().gap_2().child(Icon::Properties.glyph(theme.accent).flex_none()).child(div().min_w_0().flex_1().whitespace_normal().child(name)))
                .child(div().id("r4-flow-summary-counts").debug_selector(||"r4-flow-summary-counts".into())
                    .role(Role::Status).aria_label(count_text.clone()).flex().flex_col().gap_1()
                    .text_size(px(metrics::CAPTION)).child(count_text).child(local_count))
                // Current signed host has no retained last-run projection after
                // the Runtime visit closes. Never invent a result or open a
                // new run when a user expects to inspect a previous one.
                .child(button(theme,edit_id).debug_selector(||"r4-edit-flow-contract".into())
                    .track_focus(&self.flow_summary_focus).key_context("ActivateChoice")
                    .aria_label(edit).px_2().min_w_0().child(div().min_w_0().truncate().child(edit))
                    .on_mouse_down(MouseButton::Left,cx.listener(move|s,_,w,c|{
                        if !s.current_flow_summary(&press,w,c){w.prevent_default();c.stop_propagation();}
                    }))
                    .on_action(cx.listener(move|s,_:&ActivateChoice,w,c|s.edit_flow_contract(&key,w,c)))
                    .on_click(cx.listener(move|s,_,w,c|s.edit_flow_contract(&edit_pin,w,c))))
                .child(div().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).whitespace_normal()
                    .child(locale.label(Msg::Source("Manage workflow inputs and local variables. Results below are read only.","Quản lý đầu vào và biến cục bộ. Kết quả bên dưới chỉ xem."))))
                .children([(Scope::Input,summary.inputs,Msg::Source("Workflow inputs","Đầu vào quy trình")),
                    (Scope::Output,summary.outputs,Msg::Source("Workflow results","Kết quả của quy trình"))].into_iter().map(|(scope,total,label)|{
                        let heading=format!("{} ({total})",locale.label(label));
                        div().flex().flex_col().gap_1().min_w_0()
                            .child(div().id(("r4-flow-summary-scope",scope as usize))
                                .debug_selector(move||if scope==Scope::Input{"r4-flow-inputs".into()}else{"r4-flow-outputs".into()})
                                .role(Role::Heading).aria_level(3).aria_label(heading.clone()).font_weight(FontWeight::SEMIBOLD).child(heading))
                            .when(total==0,|d|d.child(div().text_color(rgb(theme.muted)).text_size(px(metrics::CAPTION))
                                .child(locale.label(Msg::Source("None yet","Chưa có")))))
                            .children(draft.document().variables().iter().filter(move|v|v.scope==scope).take(MAX_ROWS).map(move|v|{
                                let kind=variables::type_label(v.ty);
                                let full=format!("{} · {kind} · {}",v.name,v.id.as_str());
                                div().id(format!("r4-flow-variable-{}",v.id.as_str()))
                                    .role(Role::Label).aria_label(full.clone()).min_w_0().flex().flex_col()
                                    .gap_1().py_1().border_b_1().border_color(rgb(theme.border))
                                    .child(div().flex().items_center().gap_2().min_w_0()
                                        .child(div().flex_1().min_w_0().truncate().child(v.name.clone()))
                                        .child(div().flex_none().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).child(kind)))
                                    .when(v.name != v.id.as_str(), |row| row.child(div().min_w_0().truncate().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).child(v.id.as_str().to_owned())))
                                    .tooltip(commands::tip(theme,&full))
                            }))
                            .when(total>MAX_ROWS,|d|d.child(div().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).child(format!("{}: {}",locale.label(Msg::Source("More","Thêm")),total-MAX_ROWS))))
                    }))
                .child(div().text_color(rgb(theme.muted)).text_size(px(metrics::CAPTION)).child(locale.label(Msg::SelectStep)))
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
    fn r4_empty_properties_shows_exact_authored_contract_and_opens_existing_variables(
        cx: &mut TestAppContext,
    ) {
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
                assert_eq!(
                    counts(d),
                    SummaryCounts {
                        actions: 2,
                        branches: 1,
                        inputs: 1,
                        outputs: 1,
                        locals: 1
                    }
                );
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
            assert!(
                test.debug_bounds("r4-flow-inputs").is_some()
                    && test.debug_bounds("r4-flow-outputs").is_some()
            );
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let names = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter_map(|n| n["aria"]["label"].as_str())
                    .collect::<Vec<_>>();
                assert!(names.contains(&"Flow contract fixture"));
                assert!(names.iter().any(|n| n.contains("Request")
                    && n.contains("Text")
                    && n.contains("input_text")));
            });
            let scroll = test.debug_bounds("properties-scroll").unwrap();
            let distance = studio.read_with(test, |s, _| s.binding_scroll.scroll.max_offset().y);
            if distance > px(0.) {
                test.simulate_event(gpui::ScrollEvent {
                    position: scroll.center(),
                    modifiers: gpui::Modifiers::default(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), -distance)),
                    ..Default::default()
                });
                draw(test);
            }
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|n| {
                    n["aria"]["label"].as_str().is_some_and(|label| {
                        label.contains("Response")
                            && label.contains("Record")
                            && label.contains("output_record")
                    })
                }));
            });
            if distance > px(0.) {
                test.simulate_event(gpui::ScrollEvent {
                    position: scroll.center(),
                    modifiers: gpui::Modifiers::default(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), distance)),
                    ..Default::default()
                });
                draw(test);
            }
            let edit = test
                .debug_bounds("r4-edit-flow-contract")
                .expect("real existing Variables entry");
            test.simulate_click(edit.center(), gpui::Modifiers::default());
            draw(test);
            assert!(studio.read_with(test, |s, _| s.variables.is_some() && s.property.is_none()));
            test.simulate_keystrokes("escape");
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.flow_summary_focus.is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
