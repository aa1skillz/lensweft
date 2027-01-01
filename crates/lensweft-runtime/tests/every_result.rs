//! Every action of the catalog that gives a result, added to a workflow with a
//! new value of its own for each result: one edit, one Undo, a file that opens
//! again and nothing for Check to say.
mod steps;

use lensweft_catalog::{resolve, Kind, Role, ENTRIES};
use lensweft_editor::workflow::WorkflowDraft;
use lensweft_editor::{Action, Bindings, Command, Node, Variable};
use lensweft_runtime::runtime_v1::Failure;
use steps::{add, chained, id, needs, open, ready, refused, workflow};

/// The inputs that are missing in an empty workflow, by the step that gives them.
const NEEDS: [(&str, u32, &[&str]); 15] = [
    ("browser.extract_table", 1, &["open_browser"]),
    ("browser.get_text", 1, &["open_browser"]),
    ("csv.write", 1, &["made_table"]),
    ("data.lookup", 1, &["made_record", "made_table"]),
    ("data.map_columns", 1, &["made_record", "made_table"]),
    ("excel.create_file", 1, &["made_table"]),
    ("excel.list_sheets", 1, &["open_workbook"]),
    ("excel.read_range", 1, &["open_workbook"]),
    ("list.contains", 1, &["made_list"]),
    ("list.get", 1, &["made_list"]),
    ("list.length", 1, &["made_list"]),
    ("list.reverse", 1, &["made_list"]),
    ("list.slice", 1, &["made_list"]),
    ("text.format", 1, &["made_record"]),
    ("text.join", 1, &["made_list"]),
];

/// The editor takes these, and Check says that a run cannot do them yet.
const NO_RUN_YET: [(&str, u32); 29] = [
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
    ("word.open", 1),
];

#[test]
fn legacy_consumers_can_use_tables_and_records_made_by_steps() {
    let draft = add(&workflow(vec![]), "csv.read", 1, "table_source").unwrap();
    let draft = add(&draft, "file.info", 1, "record_source").unwrap();
    let legacy = ready();
    for (action, expected) in [
        ("csv.write", &["table_source_table"][..]),
        ("data.lookup", &["record_source_info", "table_source_table"]),
        (
            "data.map_columns",
            &["record_source_info", "table_source_table"],
        ),
        ("excel.create_file", &["table_source_table"]),
        ("text.format", &["record_source_info"]),
    ] {
        let old = add(&legacy, action, 1, "consume")
            .unwrap()
            .to_bytes()
            .unwrap();
        assert_eq!(
            open(&old).to_bytes().unwrap(),
            old,
            "{action} Workflow Inputs"
        );
        let after = add(&draft, action, 1, "consume").unwrap_or_else(|| panic!("{action}"));
        assert_eq!(needs(&after, "consume"), expected, "{action}");
        if action == "excel.create_file" {
            let document = after.editor().document();
            let Some(Node::Action {
                action: Action::Catalog(step),
                ..
            }) = document.body().last()
            else {
                panic!("Excel Create File step");
            };
            Action::excel_create_file_v1(step.bindings().clone(), document.variables()).unwrap();
        }
        let bytes = after.to_bytes().unwrap();
        assert_eq!(open(&bytes).to_bytes().unwrap(), bytes, "{action}");
        let mut wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        wire["body"].as_array_mut().unwrap().rotate_right(1);
        assert!(
            !matches!(
                lensweft_editor::workflow::decode(&serde_json::to_vec(&wire).unwrap()),
                Ok(lensweft_editor::workflow::OpenedWorkflow::Editable(_))
            ),
            "{action} read a future result"
        );
    }
}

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

/// The saved step can have the settings that a new one could: the same ones
/// change nothing, and a new value can take each of its results.
fn change(draft: &WorkflowDraft, step: &str, name: &str) {
    let bytes = draft.to_bytes().unwrap();
    let document = draft.editor().document();
    let saved = document.body().iter().find_map(|node| match node {
        Node::Action { id, action } if id.as_str() == step => Some(action.clone()),
        _ => None,
    });
    let saved = saved.unwrap_or_else(|| panic!("{name} is there"));
    let Action::Catalog(settings) = &saved else {
        panic!("{name} is in the catalog");
    };
    let command = |bindings: &Bindings, variables| Command::ChangeAction {
        workflow: document.id().clone(),
        revision: document.revision(),
        node_id: id(step),
        action: Action::catalog(saved.id(), saved.version(), bindings.clone()).unwrap(),
        variables,
    };
    let mut bindings = settings.bindings().clone();
    let same = command(&bindings, vec![]);
    let mut others = vec![];
    for to in bindings.outputs.values_mut() {
        let value = document.variables().iter().find(|value| value.id == *to);
        let other = Variable {
            id: id(&format!("other_{}", others.len())),
            name: format!("Other {}", others.len()),
            ..value.unwrap().clone()
        };
        *to = other.id.clone();
        others.push(other);
    }
    let changed = command(&bindings, others);

    let mut there = open(&bytes);
    there
        .dispatch(same)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(there.editor().undo_depth(), 0, "{name}");
    there
        .dispatch(changed)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(there.editor().undo_depth(), 1, "{name}");
    let other = there.to_bytes().unwrap();
    assert_eq!(open(&other).to_bytes().unwrap(), other, "{name}");
    there.dispatch(Command::Undo).unwrap();
    assert_eq!(there.editor().document().variables(), document.variables());
    assert!(
        there.editor().document().body() == document.body(),
        "{name}"
    );
}

#[test]
fn every_action_with_a_result_can_make_its_own_value() {
    let empty = workflow(vec![]);
    let ready = chained();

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
        change(&after, "step", &name);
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
