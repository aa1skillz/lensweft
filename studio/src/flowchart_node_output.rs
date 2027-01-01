//! Authored output destinations on native Flowchart cards (R4-03).
//! No evaluation or provider authority is consulted, and no value of a run.
use super::*;
use crate::style::Family;

/// The kind of value typed into a step, never the value itself. A path is only
/// a request: "chosen" is kept for the file a user confirms in Run setup. It is
/// told by the name of its file, never by the folders before it.
fn literal_source(input: &lensweft_editor::Input, locale: Locale) -> Option<String> {
    use lensweft_editor::Input;
    if let Input::FilePath(path) = input
        && let Some(name) = file_name(path.as_ref())
    {
        return Some(name.to_owned());
    }
    literal_kind(input, locale)
}

/// The kind of value alone, for a screen reader: it says no name of a file.
fn literal_kind(input: &lensweft_editor::Input, locale: Locale) -> Option<String> {
    use lensweft_editor::Input;
    let kind = match input {
        Input::Variable(_) => return None,
        Input::Text(text) if text.is_empty() => return None,
        Input::Text(_) => Msg::Source("Typed text", "Văn bản đã nhập"),
        Input::FilePath(_) => Msg::Source("File path", "Đường dẫn tệp"),
        Input::FilePathList(_) => Msg::Source("File paths", "Các đường dẫn tệp"),
        Input::FolderPath(_) => Msg::Source("Folder path", "Đường dẫn thư mục"),
        Input::Date(_) => Msg::Source("Chosen date", "Ngày đã chọn"),
        _ => Msg::Source("Typed value", "Giá trị đã nhập"),
    };
    Some(locale.label(kind).to_owned())
}

/// The name at the end of a path of Windows or of this program.
pub(super) fn file_name(path: &str) -> Option<&str> {
    let name = path.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then_some(name)
}

/// What a step uses and the results it names.
pub(super) struct Named {
    pub(super) sources: Option<String>,
    /// What the step does with them, when it says so.
    pub(super) what: Option<String>,
    /// The step reads another table than the one that the step before it gives.
    pub(super) from_afar: bool,
    pub(super) results: Vec<(String, lensweft_editor::Scalar)>,
}

impl Named {
    pub(super) fn caption(&self) -> String {
        let results: Vec<_> = self.results.iter().map(|(name, _)| name.as_str()).collect();
        let results = results.join(" · ");
        match self.goes_in() {
            Some(sources) => format!("{sources} → {results}"),
            None => results,
        }
    }

    /// The tables and what is done with them, for a place with room for both.
    pub(super) fn goes_in(&self) -> Option<String> {
        match (&self.sources, &self.what) {
            (Some(sources), Some(what)) => Some(format!("{sources} · {what}")),
            (Some(one), None) | (None, Some(one)) => Some(one.clone()),
            (None, None) => None,
        }
    }

    /// The file of a table that has its name.
    fn file(&self) -> Option<&String> {
        match (&self.sources, &self.what, self.results.as_slice()) {
            (Some(file), None, [(name, _)]) if is_named_after(name, file) => Some(file),
            _ => None,
        }
    }

    /// Two files of one kind often differ at the end of their names only.
    pub(super) fn cut_in_the_middle(&self) -> bool {
        self.file().is_some()
    }

    /// The line on a card. The lines between the cards name the tables, so a
    /// step that says what it does names its table only when it is not the one
    /// that comes in from above.
    pub(super) fn line(&self) -> String {
        match &self.what {
            Some(what) if !self.from_afar => what.clone(),
            Some(_) => self.goes_in().unwrap_or_default(),
            // The line below the card says the name of the table. Twice the same
            // name leaves room for neither.
            None => self.file().cloned().unwrap_or_else(|| self.caption()),
        }
    }
}

/// "Orders" from orders.csv.
fn is_named_after(name: &str, file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(stem, _)| stem.trim().to_lowercase() == name.trim().to_lowercase())
}

/// What the canvas asks of every step in every frame.
#[derive(Default)]
struct Known {
    named: Option<Option<Rc<Named>>>,
    words: Option<Rc<(String, Option<String>)>>,
}

/// Gives what is known of a step of this draft, as long as nothing changed.
fn with_known<T>(
    draft: &Draft,
    node: &Node,
    locale: Locale,
    look: impl FnOnce(&mut Known) -> T,
) -> T {
    struct Steps {
        draft: Rc<()>,
        revision: u64,
        locale: Locale,
        steps: HashMap<Id, Known>,
    }
    thread_local! {
        static LAST: RefCell<Option<Steps>> = const { RefCell::new(None) };
    }
    let revision = draft.document().revision();
    LAST.with_borrow_mut(|last| {
        let same = last.take().filter(|known| {
            Rc::ptr_eq(&known.draft, &draft.debugger_draft)
                && (known.revision, known.locale) == (revision, locale)
        });
        let known = last.insert(same.unwrap_or_else(|| Steps {
            draft: draft.debugger_draft.clone(),
            revision,
            locale,
            steps: HashMap::new(),
        }));
        look(known.steps.entry(node.id().clone()).or_default())
    })
}

/// The same as [`named`], worked out once for a draft that has not changed: a
/// canvas asks for every step in every frame.
pub(super) fn known(draft: &Draft, node: &Node, locale: Locale) -> Option<Rc<Named>> {
    if let Some(named) = with_known(draft, node, locale, |known| known.named.clone()) {
        return named;
    }
    let named = named(draft, node, locale).map(Rc::new);
    with_known(draft, node, locale, |known| {
        known.named = Some(named.clone())
    });
    named
}

/// The line of a step that follows from the workflow alone, also only once.
pub(super) fn known_words(
    draft: &Draft,
    node: &Node,
    locale: Locale,
    words: impl FnOnce() -> (String, Option<String>),
) -> Rc<(String, Option<String>)> {
    if let Some(words) = with_known(draft, node, locale, |known| known.words.clone()) {
        return words;
    }
    let words = Rc::new(words());
    with_known(draft, node, locale, |known| {
        known.words = Some(words.clone())
    });
    words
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
        let named = |id: &lensweft_editor::Id| {
            let mut matches = variables.iter().filter(|v| &v.id == id);
            let v = matches.next()?;
            (matches.next().is_none()).then(|| (v.ty, file_form::variable_label(v, &counts)))
        };
        let table = |id: &lensweft_editor::Id| {
            let (ty, name) = named(id)?;
            (ty == lensweft_editor::Scalar::DataTable).then_some(name)
        };
        let mut step_named = table_step(bindings, table)?;
        step_named.what = table_form::in_words(step, |id| Some(named(id)?.1), locale);
        step_named.from_afar = !reads_what_comes_in(draft, node);
        return Some(step_named);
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
            .and_then(|input| literal_source(input, locale));
        sources.extend(first);
    }
    Some(Named {
        sources: (!sources.is_empty()).then(|| sources.join(" · ")),
        what: None,
        from_afar: false,
        results: destinations,
    })
}

/// What goes into a step that names no result, such as Log message: the names
/// it uses, or the kind of value typed into it. First as shown on the card,
/// then as said aloud, which leaves out the name of a file.
pub(super) fn uses(draft: &Draft, node: &Node, locale: Locale) -> Option<(String, String)> {
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = node
    else {
        return None;
    };
    let variables = draft.document().variables();
    let counts = file_form::name_counts(variables);
    let inputs = || step.bindings().inputs.values();
    let names: Vec<_> = inputs()
        .filter_map(|input| {
            let lensweft_editor::Input::Variable(id) = input else {
                return None;
            };
            let variable = variables.iter().find(|variable| variable.id == *id)?;
            Some(file_form::variable_label(variable, &counts))
        })
        .collect();
    if names.is_empty() {
        return inputs()
            .find_map(|input| literal_source(input, locale).zip(literal_kind(input, locale)));
    }
    let names = names.join(" · ");
    Some((names.clone(), names))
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
        what: None,
        from_afar: false,
        results,
    })
}

/// Whether the one table of a step is the first one that the step right before
/// it gives. A step with two tables names them in what it does.
fn reads_what_comes_in(draft: &Draft, node: &Node) -> bool {
    let table = |node: &Node, key: &str| match node {
        Node::Action {
            action: Action::Catalog(step),
            ..
        } => match step.bindings().inputs.get(key) {
            Some(lensweft_editor::Input::Variable(id)) => Some(id.clone()),
            _ => None,
        },
        _ => None,
    };
    let Some(source) = table(node, "table") else {
        return true;
    };
    let before = draft
        .root()
        .locate(node.id())
        .and_then(|(sequence, at)| sequence.nodes.get(at.checked_sub(1)?));
    matches!(before, Some(Node::Action { action: Action::Catalog(step), .. })
        if step.bindings().outputs.get("table") == Some(&source))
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
        Node::Control { .. }
        | Node::If { .. }
        | Node::IfV2 { .. }
        | Node::ForEach { .. }
        | Node::Try { .. } => Family::Logic,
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
    fn a_step_without_a_result_says_what_it_uses() {
        let wire = serde_json::json!({"schema_version":1,"workflow_id":"uses","name":"Synthetic",
            "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"who","name":"Customer","type":"Text","scope":"input"}],
            "body":[
                {"id":"named","kind":"action","action":"system.log","version":1,
                    "inputs":{"message":{"kind":"variable","id":"who"}},"outputs":{}},
                {"id":"typed","kind":"action","action":"system.log","version":1,
                    "inputs":{"message":{"kind":"literal",
                        "value":{"type":"Text","value":"private words"}}},"outputs":{}}]});
        let Ok(OpenedWorkflow::Editable(workflow)) = decode(&serde_json::to_vec(&wire).unwrap())
        else {
            panic!("synthetic workflow")
        };
        let draft = Draft::new(workflow);
        let said: Vec<_> = (draft.root().nodes.iter())
            .map(|node| uses(&draft, node, Locale::En))
            .collect();
        assert!(matches!(&said[0], Some((shown, aloud)) if shown == "Customer" && aloud == shown));
        assert!((said[1].as_ref()).is_none_or(|(shown, _)| shown == "Typed text"));
        let path = lensweft_editor::Input::FilePath("C:\\Private\\orders.xlsx".into());
        assert_eq!(
            literal_source(&path, Locale::En).as_deref(),
            Some("orders.xlsx")
        );
        assert_eq!(
            literal_kind(&path, Locale::En).as_deref(),
            Some("File path")
        );
    }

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
