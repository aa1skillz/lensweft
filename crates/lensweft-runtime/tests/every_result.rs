//! Every action of the catalog that gives a result, added to a workflow with a
//! new value of its own for each result: one edit, one Undo, a file that opens
//! again and nothing for Check to say.
use std::collections::BTreeMap;

use lensweft_catalog::{resolve, Choices, Field, FieldType, Kind, Role, ENTRIES};
use lensweft_editor::workflow::{
    decode, ConfirmTimeoutMillis, DurationLiteral, FilePathList, JsonLiteral, OpenedWorkflow,
    PdfPageList, RequestInputTimeoutMillis, WorkflowDraft,
};
use lensweft_editor::{
    result_type, Action, Bindings, BrowserLocator, Command, Date, EditorSession, Id, Input,
    InsertionSlot, Node, Scalar, Scope, TargetRef, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{check, Failure};

/// Whatever stands before the step in the second try: what gives a value that
/// nobody can type in, and the inputs of the workflow.
const MADE: [(&str, &str); 3] = [
    ("made_list", "text.split"),
    ("open_workbook", "excel.create"),
    ("open_browser", "browser.launch"),
];
const GIVEN: [(&str, Scalar); 2] = [
    ("given_table", Scalar::DataTable),
    ("given_record", Scalar::Record),
];

/// The inputs that are missing in an empty workflow, by what gives them. Where
/// it is `given`, the step takes no value that another step made.
const NEEDS: [(&str, u32, &[&str]); 15] = [
    ("browser.extract_table", 1, &["open_browser"]),
    ("browser.get_text", 1, &["open_browser"]),
    ("csv.write", 1, &["given_table"]),
    ("data.lookup", 1, &["given_record", "given_table"]),
    ("data.map_columns", 1, &["given_record", "given_table"]),
    ("excel.create_file", 1, &["given_table"]),
    ("excel.list_sheets", 1, &["open_workbook"]),
    ("excel.read_range", 1, &["open_workbook"]),
    ("list.contains", 1, &["made_list"]),
    ("list.get", 1, &["made_list"]),
    ("list.length", 1, &["made_list"]),
    ("list.reverse", 1, &["made_list"]),
    ("list.slice", 1, &["made_list"]),
    ("text.format", 1, &["given_record"]),
    ("text.join", 1, &["made_list"]),
];

/// The editor takes these, and Check says that a run cannot do them yet.
const NO_RUN_YET: [(&str, u32); 31] = [
    ("browser.extract_table", 1),
    ("browser.get_text", 1),
    ("browser.launch", 1),
    ("clipboard.read", 1),
    ("csv.write", 1),
    ("data.extract_json", 1),
    ("data.lookup", 1),
    ("data.map_columns", 1),
    ("excel.create", 1),
    ("excel.create_file", 1),
    ("excel.list_sheets", 1),
    ("excel.open", 1),
    ("excel.read_range", 1),
    ("file.checksum", 1),
    ("file.copy", 1),
    ("file.mkdir", 1),
    ("file.move", 1),
    ("file.rename", 2),
    ("file.unzip", 1),
    ("file.write_text", 1),
    ("file.zip", 1),
    ("pdf.extract_pages", 1),
    ("pdf.merge", 1),
    ("pdf.split", 1),
    ("system.choose_file", 1),
    ("system.choose_folder", 1),
    ("system.environment", 1),
    ("system.request_input", 2),
    ("system.session", 1),
    ("text.format", 1),
    ("word.open", 1),
];

/// Steps on tables, a formula and a script. Their own commands have always
/// written the step and its new values as one edit.
const OWN_COMMAND: [(&str, u32); 16] = [
    ("data.deduplicate", 1),
    ("data.filter", 1),
    ("data.filter", 2),
    ("data.group", 1),
    ("data.group", 2),
    ("data.join", 1),
    ("data.join", 2),
    ("data.join", 3),
    ("data.lookup", 2),
    ("data.map_columns", 2),
    ("data.sort", 1),
    ("data.sort", 2),
    ("data.validate", 1),
    ("script.javascript", 2),
    ("script.python", 2),
    ("var.set", 3),
];

/// Only in the catalog: the editor has no way to write them, new value or not.
const NOT_OFFERED: [(&str, u32); 45] = [
    ("browser.download", 1),
    ("browser.evaluate_js", 1),
    ("browser.exists", 1),
    ("browser.get_attribute", 1),
    ("browser.get_value", 1),
    ("browser.is_enabled", 1),
    ("browser.is_visible", 1),
    ("browser.new_tab", 1),
    ("browser.screenshot", 1),
    ("date.now", 1),
    ("desktop.find", 1),
    ("desktop.find_window", 1),
    ("desktop.get_text", 1),
    ("desktop.launch", 1),
    ("desktop.wait", 1),
    ("excel.add_sheet", 1),
    ("excel.copy_sheet", 1),
    ("excel.export_pdf", 1),
    ("excel.find_last_row", 1),
    ("excel.read_cell", 1),
    ("excel.read_cell", 2),
    ("excel.save", 1),
    ("file.delete", 1),
    ("file.rename", 1),
    ("http.download", 1),
    ("http.request", 1),
    ("image.capture_region", 1),
    ("image.capture_window", 1),
    ("image.exists", 1),
    ("image.find", 1),
    ("image.find_all", 1),
    ("image.pixel", 1),
    ("image.wait", 1),
    ("process.status", 1),
    ("process.wait", 1),
    ("queue.enqueue", 1),
    ("queue.enqueue_many", 1),
    ("queue.get_item", 1),
    ("queue.list_items", 1),
    ("script.javascript", 1),
    ("script.python", 1),
    ("system.confirm", 1),
    ("system.request_input", 1),
    ("word.export_pdf", 1),
    ("word.save", 1),
];

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn workflow(given: Vec<Variable>) -> WorkflowDraft {
    let document = WorkflowDocument::with_variables(id("flow"), 1, vec![], given).unwrap();
    WorkflowDraft::new("Every result", EditorSession::new(document))
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    match decode(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("the file must stay editable"),
    }
}

/// What a person could type for this input. The right one is found by trying.
fn typed(action: &str, field: &Field) -> Vec<Input> {
    let text = |texts: &[&str]| -> Vec<_> {
        let literal = |text: &&str| Input::Text((*text).into());
        texts.iter().map(literal).collect()
    };
    let day = || Input::Date(Date::from_wire("2026-01-31").unwrap());
    let path = |end: &str| Input::FilePath(format!("C:\\data\\{}.{end}", field.key));
    if let Choices::Known(known) = field.choices {
        return text(known);
    }
    match field.ty {
        FieldType::Text => match field.key {
            "collision" => text(&["fail"]),
            "unit" => text(&["day"]),
            "format" => text(&["YYYY-MM-DD", "yyyy-MM-dd"]),
            "host" => text(&["api.example.com"]),
            "path" if action.starts_with("http.") => text(&["/orders"]),
            "path" => text(&["/a"]),
            "range" => text(&["A1:B2"]),
            "pad" => text(&["0"]),
            _ => text(&["some text"]),
        },
        FieldType::Any => text(&["a"]).into_iter().chain([day()]).collect(),
        FieldType::Boolean => vec![Input::Boolean(true)],
        FieldType::Integer => vec![Input::Integer(1)],
        FieldType::Date => vec![day()],
        FieldType::FilePath => vec![path("csv"), path("xlsx")],
        FieldType::FolderPath => vec![Input::FolderPath("C:\\data".into())],
        FieldType::Duration => vec![Input::Duration(match action {
            "system.confirm" => {
                DurationLiteral::from_confirm_timeout(ConfirmTimeoutMillis::new(5_000).unwrap())
            }
            _ => DurationLiteral::from_request_input_timeout(
                RequestInputTimeoutMillis::new(5_000).unwrap(),
            ),
        })],
        FieldType::List => {
            let files = ["C:\\data\\a.pdf", "C:\\data\\b.pdf"].map(String::from);
            vec![
                Input::PdfPageList(PdfPageList::new(vec![1, 2]).unwrap()),
                Input::FilePathList(FilePathList::new(files.into()).unwrap()),
            ]
        }
        FieldType::JSON => [
            r#"{"a":1}"#,
            r#"{"pieces":[{"kind":"typed","text":"a"}]}"#,
            r#"{"schema_version":1,"fields":[{"key":"note","label":"Note","type":"Text","required":true}]}"#,
            r#"{"list":"/orders","columns":[{"name":"ID","path":"/id","type":"text"}],"max_rows":10}"#,
        ]
        .map(|text| Input::Json(JsonLiteral::parse(text).unwrap()))
        .into(),
        FieldType::TargetRef => {
            let total = BrowserLocator::TestId("total".into());
            let origin = "https://example.com".into();
            let target = TargetRef::new(origin, "main".into(), None, total);
            vec![Input::TargetRef(target.unwrap())]
        }
        _ => vec![],
    }
}

/// A new value for each result, named after the step.
fn results(
    action: &str,
    version: u32,
    fields: &[Field],
    step: &str,
) -> Option<BTreeMap<String, Variable>> {
    let result = |field: &Field| {
        // A result of any type has the type of what goes in: Text here.
        let any = (field.ty == FieldType::Any).then_some(Scalar::Text);
        let value = Variable {
            id: id(&format!("{step}_{}", field.key)),
            name: format!("{} of {step}", field.key),
            ty: result_type(action, version, field.key).or(any)?,
            scope: Scope::Local,
        };
        Some((field.key.to_owned(), value))
    };
    let results = fields.iter().filter(|field| field.role == Role::Output);
    results.map(result).collect()
}

/// The step at the end of the workflow, in the first way that the editor takes
/// and, where there is one, that Check has nothing to say about.
fn add(draft: &WorkflowDraft, action: &str, version: u32, step: &str) -> Option<WorkflowDraft> {
    let Kind::Action(entry) = &resolve(action, Some(version)).ok()?.kind else {
        return None;
    };
    let new = results(action, version, entry.fields, step)?;
    let bytes = draft.to_bytes().unwrap();
    let document = draft.editor().document();
    let inputs = entry.fields.iter();
    let inputs: Vec<_> = inputs
        // The editor asks for "read only" too, though the catalog does not.
        .filter(|field| field.role != Role::Output && (field.required || field.key == "read_only"))
        .collect();
    let ways: Vec<Vec<Input>> = inputs
        .iter()
        .map(|field| {
            let typed = match field.role {
                Role::Input => typed(action, field),
                _ => vec![],
            };
            let known = document.variables().iter();
            let known = known.map(|value| Input::Variable(value.id.clone()));
            typed.into_iter().chain(known).collect()
        })
        .collect();
    let mut taken = None;
    for way in 0..ways.iter().map(Vec::len).product() {
        let mut rest = way;
        let mut bindings = Bindings::default();
        for (field, ways) in inputs.iter().zip(&ways) {
            let value = ways[rest % ways.len()].clone();
            bindings.inputs.insert(field.key.into(), value);
            rest /= ways.len();
        }
        for (key, value) in &new {
            bindings.outputs.insert(key.clone(), value.id.clone());
        }
        let made = if (action, version) == ("system.request_input", 2) {
            let known: Vec<_> = new.values().cloned().collect();
            Action::request_input_v2(bindings, &known)
        } else {
            Action::catalog(action, version, bindings)
        };
        let Ok(made) = made else { continue };
        let mut next = open(&bytes);
        let added = next.dispatch(Command::InsertActionWithLocals {
            slot: InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: vec![],
                left: document.body().last().map(|node| node.id().clone()),
                right: None,
            },
            node_id: id(step),
            action: made,
            variables: new.values().cloned().collect(),
        });
        if added.is_ok() {
            if refused(&next, step).is_empty() {
                return Some(next);
            }
            taken.get_or_insert(next);
        }
    }
    taken
}

/// What Check says about the step or the whole workflow.
fn refused(draft: &WorkflowDraft, step: &str) -> Vec<Failure> {
    let found = check(draft.editor().document(), &[], true).into_iter();
    let ours = found.filter(|found| found.node.as_ref().is_none_or(|node| *node == id(step)));
    ours.map(|found| found.failure).collect()
}

/// What gives the inputs of the step that nobody typed.
fn needs(draft: &WorkflowDraft, step: &str) -> Vec<String> {
    let steps = draft.editor().document().body().iter();
    let mut steps = steps.filter(|node| *node.id() == id(step));
    let Some(Node::Action {
        action: Action::Catalog(node),
        ..
    }) = steps.next()
    else {
        panic!("{step} is there");
    };
    let inputs = node.bindings().inputs.values();
    let mut needs: Vec<String> = inputs
        .filter_map(|input| match input {
            Input::Variable(value) => Some(value.as_str().to_owned()),
            _ => None,
        })
        .map(|value| {
            let made = MADE.iter().find(|(step, _)| value.starts_with(step));
            made.map_or(value.clone(), |(step, _)| (*step).to_owned())
        })
        .collect();
    needs.sort();
    needs
}

#[test]
fn every_action_with_a_result_can_make_its_own_value() {
    let empty = workflow(vec![]);
    let given = GIVEN.map(|(name, ty)| Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Input,
    });
    let mut ready = workflow(given.into());
    for (step, action) in MADE {
        ready = add(&ready, action, 1, step).unwrap_or_else(|| panic!("{action}"));
    }

    let (mut needed, mut no_run, mut elsewhere) = (vec![], vec![], vec![]);
    let mut made = 0;
    let versions = ENTRIES
        .iter()
        .flat_map(|entry| (1..=9).map(|v| (entry.id, v)));
    for (action, version) in versions {
        let Ok(entry) = resolve(action, Some(version)) else {
            continue;
        };
        let Kind::Action(entry) = &entry.kind else {
            continue;
        };
        let results = entry.fields.iter();
        let results = results.filter(|field| field.role == Role::Output).count();
        if results == 0 {
            continue;
        }
        let name = format!("{action} version {version}");
        let (before, mut after) = match add(&empty, action, version, "step") {
            Some(after) => (&empty, after),
            None => match add(&ready, action, version, "step") {
                Some(after) => {
                    needed.push((action, version, needs(&after, "step")));
                    (&ready, after)
                }
                None => {
                    elsewhere.push((action, version));
                    continue;
                }
            },
        };
        made += 1;
        match refused(&after, "step")[..] {
            [] => {}
            [Failure::UnsupportedAction] => no_run.push((action, version)),
            ref other => panic!("Check refuses {name}: {other:?}"),
        }

        // The file keeps the step and its values, and it opens as it was.
        let bytes = after.to_bytes().unwrap();
        assert_eq!(open(&bytes).to_bytes().unwrap(), bytes, "{name}");
        // One Undo takes back all of it.
        let document = |draft: &WorkflowDraft| {
            let document = draft.editor().document();
            (document.body().to_vec(), document.variables().to_vec())
        };
        let (body, values) = document(before);
        let now = document(&after);
        assert_eq!(now.0.len(), body.len() + 1, "{name}");
        assert_eq!(now.1.len(), values.len() + results, "{name}");
        assert_eq!(after.editor().undo_depth(), 1, "{name}");
        after.dispatch(Command::Undo).unwrap();
        assert!(document(&after) == (body, values), "{name}");
    }

    let expected = NEEDS.map(|(action, version, needs)| {
        let needs = needs.iter().map(|need| (*need).to_owned()).collect();
        (action, version, needs)
    });
    assert_eq!(needed, expected);
    assert_eq!(no_run, NO_RUN_YET);
    // A new action is made here too, or somebody writes down why it is not.
    let mut known: Vec<_> = OWN_COMMAND.into_iter().chain(NOT_OFFERED).collect();
    known.sort();
    assert_eq!(elsewhere, known);
    assert_eq!(made, 87);
}
