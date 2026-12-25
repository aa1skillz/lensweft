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

/// What a step uses and the results it names.
pub(super) struct Named {
    pub(super) sources: Option<String>,
    pub(super) results: Vec<(String, lensweft_editor::Scalar)>,
}

impl Named {
    pub(super) fn caption(&self) -> String {
        let results: Vec<_> = self.results.iter().map(|(name, _)| name.as_str()).collect();
        let results = results.join(" · ");
        match &self.sources {
            Some(sources) => format!("{sources} → {results}"),
            None => results,
        }
    }
}

pub(super) fn named(draft: &Draft, node: &Node, locale: Locale) -> Option<Named> {
    let Node::Action {
        action: action @ Action::Catalog(step),
        ..
    } = node
    else {
        return None;
    };
    let bindings = step.bindings();
    let variables = draft.document().variables();
    let counts = file_form::name_counts(variables);
    let Some(entry) = crate::catalog::binding_entry(action) else {
        return table_step(bindings, |id| {
            let mut matches = variables.iter().filter(|v| &v.id == id);
            let v = matches.next()?;
            (matches.next().is_none() && v.ty == lensweft_editor::Scalar::DataTable)
                .then(|| file_form::variable_label(v, &counts))
        });
    };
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
        destinations.push((file_form::variable_label(v, &counts), v.ty));
    }
    if destinations.is_empty() || destinations.len() != bindings.outputs.len() {
        return None;
    }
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
    Some(Named {
        sources: (!sources.is_empty()).then(|| sources.join(" · ")),
        results: destinations,
    })
}

/// A step with a form of its own, such as Filter: the tables it reads and those
/// it gives, in the order of the form.
fn table_step(
    bindings: &lensweft_editor::Bindings,
    name: impl Fn(&lensweft_editor::Id) -> Option<String>,
) -> Option<Named> {
    let sources = ["table", "left", "right"].iter().filter_map(|key| {
        let lensweft_editor::Input::Variable(id) = bindings.inputs.get(*key)? else {
            return None;
        };
        name(id)
    });
    let sources: Vec<_> = sources.collect();
    let results = ["table", "valid", "errors", "duplicates", "unmatched"].iter();
    let results = results.filter_map(|key| name(bindings.outputs.get(*key)?));
    let results: Vec<_> = results
        .map(|name| (name, lensweft_editor::Scalar::DataTable))
        .collect();
    (!sources.is_empty() && !results.is_empty()).then(|| Named {
        sources: Some(sources.join(" · ")),
        results,
    })
}

/// What flows along the lines of one draft: the kind of value the step they
/// leave puts out first. A step that puts out nothing, and Start, stay neutral.
/// Worked out once per draw, because a step has several lines.
pub(super) struct Flows(std::collections::HashMap<lensweft_editor::Id, Family>);

impl Flows {
    pub(super) fn new<'a>(draft: &Draft, sources: impl Iterator<Item = &'a Node>) -> Self {
        let types: std::collections::HashMap<_, _> = draft
            .document()
            .variables()
            .iter()
            .map(|v| (&v.id, v.ty))
            .collect();
        Self(
            sources
                .map(|node| (node.id().clone(), family(node, |id| types.get(id).copied())))
                .collect(),
        )
    }

    pub(super) fn family(&self, source: crate::graph::Source<'_>) -> Family {
        source
            .and_then(|node| self.0.get(node.id()))
            .copied()
            .unwrap_or(Family::Neutral)
    }

    pub(super) fn ink(&self, source: crate::graph::Source<'_>, theme: Theme) -> u32 {
        theme.wire(self.family(source))
    }
}

fn family(
    node: &Node,
    ty: impl Fn(&lensweft_editor::Id) -> Option<lensweft_editor::Scalar>,
) -> Family {
    match node {
        Node::Action {
            action: action @ Action::Catalog(step),
            ..
        } => put_out(action.id(), action.version(), &step.bindings().outputs, ty),
        Node::Action { .. } | Node::Call { .. } => Family::Neutral,
        Node::If { .. } | Node::IfV2 { .. } | Node::ForEach { .. } | Node::Try { .. } => {
            Family::Logic
        }
    }
}

/// The first named output in the catalog's order. The catalog is asked, and not
/// the forms, because many steps have a form of their own.
fn put_out(
    id: &str,
    version: u32,
    outputs: &std::collections::BTreeMap<String, lensweft_editor::Id>,
    ty: impl Fn(&lensweft_editor::Id) -> Option<lensweft_editor::Scalar>,
) -> Family {
    let fields = match lensweft_catalog::resolve(id, Some(version)) {
        Ok(lensweft_catalog::Entry {
            kind: lensweft_catalog::Kind::Action(entry),
            ..
        }) => entry.fields,
        _ => &[],
    };
    fields
        .iter()
        .filter(|field| field.role == lensweft_catalog::Role::Output)
        .filter_map(|field| outputs.get(field.key))
        .chain(outputs.values())
        .find_map(ty)
        .map_or(Family::Neutral, |ty| variables::type_tile(ty).family)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use lensweft_editor::{
        Scalar,
        workflow::{OpenedWorkflow, decode},
    };
    use std::time::Duration;

    #[test]
    fn a_line_carries_what_the_step_it_leaves_puts_out() {
        let types = |id: &Id| {
            Some(match id.as_str() {
                "rows" => Scalar::DataTable,
                "day" => Scalar::Date,
                "path" => Scalar::FilePath,
                "words" => Scalar::Text,
                "done" => Scalar::Boolean,
                _ => return None,
            })
        };
        type Outputs = &'static [(&'static str, &'static str)];
        let cases: [(&str, Outputs, Family); 9] = [
            ("text.trim", &[("text", "words")], Family::Text),
            ("csv.read", &[("table", "rows")], Family::Table),
            ("excel.read_file", &[("table", "rows")], Family::Table),
            ("data.filter", &[("table", "rows")], Family::Table),
            ("date.parse", &[("date", "day")], Family::Number),
            ("file.exists", &[("exists", "done")], Family::Logic),
            // A name the catalog does not know still has a type.
            ("text.trim", &[("other", "path")], Family::File),
            // Nothing is named, or the name is gone: nothing is claimed to flow.
            ("text.trim", &[], Family::Neutral),
            ("text.trim", &[("text", "gone")], Family::Neutral),
        ];
        for (action, outputs, expected) in cases {
            let outputs = outputs
                .iter()
                .map(|(key, id)| ((*key).to_owned(), Id::new(id).unwrap()))
                .collect();
            assert_eq!(put_out(action, 1, &outputs, types), expected, "{action}");
        }
        let sample = Draft::sample();
        let nodes = sample.document().body();
        let flows = Flows::new(&sample, nodes.iter());
        assert_eq!(flows.family(None), Family::Neutral);
        assert_eq!(
            flows.family(Some(&nodes[0])),
            Family::Neutral,
            "a log message"
        );
        assert_eq!(flows.family(Some(&nodes[1])), Family::Logic, "a condition");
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
