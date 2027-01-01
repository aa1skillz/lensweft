//! One step of any action of the catalog, as a person could fill it in. The
//! tests that go over the whole catalog share it, here and in Studio.
use std::collections::BTreeMap;

use lensweft_catalog::{resolve, Choices, Field, FieldType, Kind, Role};
use lensweft_editor::workflow::{
    decode, ConfirmTimeoutMillis, DurationLiteral, FilePathList, JsonLiteral, OpenedWorkflow,
    PdfPageList, RequestInputTimeoutMillis, WaitDurationMillis, WorkflowDraft,
};
use lensweft_editor::{
    result_type, Action, Bindings, BrowserLocator, Command, Date, EditorSession, Id, Input,
    InsertionSlot, Node, Scalar, Scope, TargetRef, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{check, Failure};

/// Earlier steps that provide references for the shared saved-form fixtures.
const MADE: [(&str, &str); 3] = [
    ("made_list", "text.split"),
    ("open_workbook", "excel.create"),
    ("open_browser", "browser.launch"),
];
const GIVEN: [(&str, Scalar); 2] = [
    ("given_table", Scalar::DataTable),
    ("given_record", Scalar::Record),
];
const CHAINED: [(&str, &str); 2] = [("made_table", "csv.read"), ("made_record", "file.info")];

pub fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

pub fn workflow(given: Vec<Variable>) -> WorkflowDraft {
    let document = WorkflowDocument::with_variables(id("flow"), 1, vec![], given).unwrap();
    WorkflowDraft::new("Every result", EditorSession::new(document))
}

pub fn open(bytes: &[u8]) -> WorkflowDraft {
    match decode(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("the file must stay editable"),
    }
}

/// What a person could type for this input. The right one is found by trying.
pub fn typed(action: &str, field: &Field) -> Vec<Input> {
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
            "url" => text(&["https://example.com/orders"]),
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
        FieldType::Duration => [
            DurationLiteral::from_confirm_timeout(ConfirmTimeoutMillis::new(5_000).unwrap()),
            DurationLiteral::from_request_input_timeout(
                RequestInputTimeoutMillis::new(5_000).unwrap(),
            ),
            DurationLiteral::from_millis(WaitDurationMillis::new(5_000).unwrap()),
            DurationLiteral::from_wire("5000").unwrap(),
        ]
        .map(Input::Duration)
        .into(),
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
pub fn results(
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
pub fn add(draft: &WorkflowDraft, action: &str, version: u32, step: &str) -> Option<WorkflowDraft> {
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
pub fn refused(draft: &WorkflowDraft, step: &str) -> Vec<Failure> {
    let found = check(draft.editor().document(), &[], true).into_iter();
    let ours = found.filter(|found| found.node.as_ref().is_none_or(|node| *node == id(step)));
    ours.map(|found| found.failure).collect()
}

/// What gives the inputs of the step that nobody typed.
pub fn needs(draft: &WorkflowDraft, step: &str) -> Vec<String> {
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
            let made = MADE
                .iter()
                .chain(&CHAINED)
                .find(|(step, _)| value.starts_with(step));
            made.map_or(value.clone(), |(step, _)| (*step).to_owned())
        })
        .collect();
    needs.sort();
    needs
}

/// A workflow with the original Workflow Inputs used by the saved forms.
pub fn ready() -> WorkflowDraft {
    let given = GIVEN.map(|(name, ty)| Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Input,
    });
    with_steps(given.into(), MADE)
}

/// A workflow whose structured inputs come entirely from earlier steps.
pub fn chained() -> WorkflowDraft {
    with_steps(vec![], MADE.into_iter().chain(CHAINED))
}

fn with_steps(
    given: Vec<Variable>,
    earlier: impl IntoIterator<Item = (&'static str, &'static str)>,
) -> WorkflowDraft {
    earlier
        .into_iter()
        .fold(workflow(given), |draft, (step, action)| {
            add(&draft, action, 1, step).unwrap_or_else(|| panic!("{action}"))
        })
}
