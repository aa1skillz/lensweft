//! Authored output destinations on native Flowchart cards (R4-03).
//! No evaluation, provider authority or data values are consulted.
use super::*;
use crate::style::Family;

/// The kind of value typed into a step, never the value itself. A path is only
/// a request: "chosen" is kept for the file a user confirms in Run setup.
fn literal_source(input: &lensweft_editor::Input) -> Option<Msg> {
    use lensweft_editor::Input;
    Some(match input {
        Input::Variable(_) => return None,
        Input::Text(text) if text.is_empty() => return None,
        Input::Text(_) => Msg::Source("Typed text", "Văn bản đã nhập"),
        Input::FilePath(_) => Msg::Source("File path", "Đường dẫn tệp"),
        Input::FilePathList(_) => Msg::Source("File paths", "Các đường dẫn tệp"),
        Input::FolderPath(_) => Msg::Source("Folder path", "Đường dẫn thư mục"),
        Input::Date(_) => Msg::Source("Chosen date", "Ngày đã chọn"),
        _ => Msg::Source("Typed value", "Giá trị đã nhập"),
    })
}

pub(super) fn caption(draft: &Draft, node: &Node, locale: Locale) -> Option<String> {
    let Node::Action {
        action: action @ Action::Catalog(step),
        ..
    } = node
    else {
        return None;
    };
    let entry = crate::catalog::binding_entry(action)?;
    let bindings = step.bindings();
    let variables = draft.document().variables();
    let counts = file_form::name_counts(variables);
    let mut destinations = Vec::new();
    for field in entry
        .fields()
        .filter(|field| field.role == lensweft_catalog::Role::Output)
    {
        let Some(id) = bindings.outputs.get(field.key) else {
            continue;
        };
        let mut matches = variables.iter().filter(|v| &v.id == id);
        let v = matches.next()?;
        if matches.next().is_some() || v.validate_reference(field).is_err() {
            return None;
        }
        destinations.push(file_form::variable_label(v, &counts));
    }
    if destinations.is_empty() || destinations.len() != bindings.outputs.len() {
        return None;
    }
    let destination = destinations.join(" · ");
    // Show only authored references. Never inspect literal content or run values.
    let mut sources = Vec::new();
    for field in entry
        .fields()
        .filter(|field| field.role == lensweft_catalog::Role::Input)
    {
        if let Some(lensweft_editor::Input::Variable(id)) = bindings.inputs.get(field.key) {
            let mut matches = variables.iter().filter(|v| &v.id == id);
            let Some(variable) = matches.next() else {
                continue;
            };
            // The editor has already checked definite assignment on this draft.
            // validate_reference alone rejects produced text at arbitrary insertion sites.
            let produced_text = field.ty == lensweft_catalog::FieldType::Text
                && variable.ty == lensweft_editor::Scalar::Text
                && matches!(
                    variable.scope,
                    lensweft_editor::Scope::Local | lensweft_editor::Scope::Output
                );
            if matches.next().is_none()
                && (produced_text || variable.validate_reference(field).is_ok())
            {
                sources.push(file_form::variable_label(variable, &counts));
            }
        }
    }
    // Without a variable, name the kind of value typed into the step.
    if sources.is_empty() {
        let first = entry
            .fields()
            .filter(|field| field.role == lensweft_catalog::Role::Input)
            .find_map(|field| bindings.inputs.get(field.key))
            .and_then(literal_source);
        sources.extend(first.map(|kind| locale.label(kind).to_owned()));
    }
    Some(if sources.is_empty() {
        destination
    } else {
        format!("{} → {destination}", sources.join(" · "))
    })
}

/// What flows along the lines of one draft: the kind of value the step they
/// leave puts out first. A step that puts out nothing, and Start, stay neutral.
pub(super) struct Flows<'a>(std::collections::HashMap<&'a lensweft_editor::Id, Family>);

impl<'a> Flows<'a> {
    pub(super) fn new(draft: &'a Draft) -> Self {
        Self(
            draft
                .document()
                .variables()
                .iter()
                .map(|v| (&v.id, variables::type_tile(v.ty).family))
                .collect(),
        )
    }

    pub(super) fn family(&self, source: crate::graph::Source<'_>) -> Family {
        match source {
            Some(Node::If { .. } | Node::IfV2 { .. } | Node::ForEach { .. }) => Family::Logic,
            Some(Node::Action {
                action: action @ Action::Catalog(step),
                ..
            }) => crate::catalog::binding_entry(action)
                .into_iter()
                .flat_map(|entry| entry.fields())
                .filter(|field| field.role == lensweft_catalog::Role::Output)
                .find_map(|field| self.0.get(step.bindings().outputs.get(field.key)?))
                .copied()
                .unwrap_or(Family::Neutral),
            Some(Node::Action { .. }) | None => Family::Neutral,
        }
    }

    pub(super) fn ink(&self, source: crate::graph::Source<'_>, theme: Theme) -> u32 {
        theme.wire(self.family(source))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use std::time::Duration;

    #[test]
    fn a_line_carries_what_the_step_it_leaves_puts_out() {
        let fixture = serde_json::json!({
            "schema_version":1,"workflow_id":"flows","name":"Flows","revision":1,
            "variables":[
                {"id":"raw","name":"Raw","type":"Text","scope":"input"},
                {"id":"clean","name":"Clean","type":"Text","scope":"local"},
                {"id":"count","name":"Count","type":"Integer","scope":"local"}
            ],
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "body":[
                {"kind":"action","id":"trim","action":"text.trim","version":1,
                    "inputs":{"text":{"kind":"variable","id":"raw"}},"outputs":{"text":"clean"}},
                {"kind":"action","id":"unbound","action":"text.trim","version":1,
                    "inputs":{"text":{"kind":"variable","id":"raw"}},"outputs":{}}
            ]
        });
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("editable")
        };
        let typed = Draft::new(workflow);
        let sample = Draft::sample();
        let of = |draft: &Draft, id: &str| {
            let graph = crate::graph::Graph::new(draft.root(), draft.editor().orientation());
            let flows = Flows::new(draft);
            let left = graph
                .segments
                .iter()
                .filter(|line| line.source.is_some_and(|node| node.id().as_str() == id));
            left.map(|line| flows.family(line.source))
                .collect::<Vec<_>>()
        };
        assert_eq!(of(&typed, "trim"), [Family::Text]);
        // Nothing is bound, so nothing is claimed to flow.
        assert_eq!(of(&typed, "unbound"), [Family::Neutral]);
        assert_eq!(Flows::new(&typed).family(None), Family::Neutral);
        // Fork, two arms, their first gaps, the join and the line after it.
        let fork = of(&sample, "intake_valid");
        assert!(fork.len() >= 5 && fork.iter().all(|family| *family == Family::Logic));
        assert_eq!(of(&sample, "accepted"), [Family::Neutral; 2]);
    }

    #[gpui::test]
    fn r4_flowcard_authored_destination_ellipsizes_and_full_tip_preserves_identity(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let name = "Trimmed customer reference for the next workflow configuration";
        let fixture = serde_json::json!({
            "schema_version":1,"workflow_id":"typed-destination-flow","name":"Trim","revision":7,
            "variables":[
                {"id":"dest","name":name,"type":"Text","scope":"local"},
                {"id":"out","name":name,"type":"Text","scope":"output"}
            ],
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "body":[{"kind":"action","id":"trimmed","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"private fixture literal"}}},
                "outputs":{"text":"out"}}]
        });
        for (locale, width, height, reference) in [
            (Locale::En, 1080., 620., false),
            (Locale::Vi, 640., 430., false),
            (Locale::En, 1440., 900., true),
        ] {
            let mut fixture = fixture.clone();
            if reference {
                fixture["variables"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!({
                        "id":"source","name":"Raw code","type":"Text","scope":"output"
                    }));
                fixture["body"][0]["inputs"]["text"] =
                    serde_json::json!({"kind":"variable","id":"source"});
                let mut producer = fixture["body"][0].clone();
                producer["id"] = serde_json::json!("prepare");
                producer["inputs"]["text"] = serde_json::json!({"kind":"literal","value":{"type":"Text","value":"private fixture literal"}});
                producer["outputs"]["text"] = serde_json::json!("source");
                fixture["body"].as_array_mut().unwrap().insert(0, producer);
            }
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("editable fixture");
            };
            let node_id = Id::new("trimmed").unwrap();
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            let before = studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(node_id.clone());
                let before = (draft.workflow_bytes(), draft.editor().history_state());
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
                w.activate_window();
                before
            });
            test.simulate_keystrokes("alt-1 ctrl-0");
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let detail = test
                .debug_bounds("flowchart-node-output-trimmed")
                .expect("mounted authored destination");
            let control = studio.read_with(test, |s, _| {
                s.canvas_controls.borrow()["node-trimmed"].clone()
            });
            let card = control.bounds.get();
            assert!(detail.size.width > px(0.) && detail.size.width < card.size.width);
            assert!(detail.left() >= card.left() && detail.right() <= card.right());
            assert!(detail.size.height <= px(20.));
            let typed = format!(
                "{} → ",
                locale.label(Msg::Source("Typed text", "Văn bản đã nhập"))
            );
            let prefix = if reference { "Raw code → " } else { &typed };
            let expected = format!("{prefix}{name} · out");
            let title = test.debug_bounds("flowchart-title-trimmed").unwrap();
            assert!(detail.top() >= title.bottom());
            assert_eq!(detail.left(), title.left());
            test.update(|w, c| w.focus(&control.focus, c));
            test.simulate_accessibility_activation();
            test.simulate_mouse_move(detail.center(), None, Default::default());
            test.run_until_parked();
            test.executor().advance_clock(Duration::from_millis(600));
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let tip = test
                .debug_bounds("flowchart-node-output-tip")
                .expect("full authored destination tip");
            assert!(tip.left() >= px(0.) && tip.right() <= px(width));
            assert!(tip.top() >= px(0.) && tip.bottom() <= px(height));
            test.update(|w, c| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for role in ["Button", "Tooltip"] {
                    assert!(
                        nodes.values().any(|n| {
                            n["aria"]["role"] == role
                                && n["aria"]["label"].as_str().is_some_and(|label| {
                                    label.contains(&expected)
                                        && !label.contains(
                                            locale.label(Msg::Source("Destination", "Đích")),
                                        )
                                        && !label.contains("private fixture literal")
                                })
                        }),
                        "{role}: {expected}"
                    );
                }
                let draft = studio.read(c).document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&node_id));
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
                assert!(control.focus.is_focused(w));
            });
        }
    }
}
