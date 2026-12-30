use super::*;
use crate::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Command, InsertionSlot, PriorTextTarget, Scope, Variable,
};
use std::collections::BTreeMap;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn setting() -> ScriptSetting {
    ScriptSetting {
        code: "return { total: 1, rows: input.orders }".into(),
        inputs: vec![Given {
            name: "orders".into(),
            variable: id("orders"),
            ty: Scalar::DataTable,
        }],
        results: vec![
            Returned {
                name: "total".into(),
                ty: Scalar::Integer,
                columns: vec![],
            },
            Returned {
                name: "rows".into(),
                ty: Scalar::DataTable,
                columns: vec!["Mã đơn".into(), "Số tiền".into()],
            },
        ],
        seconds: DEFAULT_SECONDS,
    }
}

fn bindings(setting: &ScriptSetting, to: &[(&str, &str)]) -> Bindings {
    let outputs = to.iter().map(|(name, to)| ((*name).to_owned(), id(to)));
    Bindings {
        inputs: BTreeMap::from([("script".into(), Input::Json(setting.setting().unwrap()))]),
        outputs: outputs.collect(),
    }
}

#[test]
fn a_script_is_saved_and_read_back_the_same() {
    let script = setting();
    assert!(script.is_valid());
    let saved = script.setting().unwrap();
    assert_eq!(ScriptSetting::from_setting(&saved), Some(script));
    for (ty, name) in TYPES {
        assert_eq!((tag(ty), tagged(&json!(name))), (name, Some(ty)));
    }
    assert!(!can_pass(Scalar::FilePath) && !can_pass(Scalar::Record));
}

#[test]
fn only_a_script_that_a_step_can_run_is_read() {
    let refused = |change: &dyn Fn(&mut ScriptSetting)| {
        let mut script = setting();
        change(&mut script);
        assert!(!script.is_valid());
        let saved = script.setting().unwrap();
        assert_eq!(ScriptSetting::from_setting(&saved), None);
    };
    refused(&|s| s.code = " \n".into());
    refused(&|s| s.code = "x".repeat(MAX_CODE_BYTES + 1));
    refused(&|s| s.seconds = 0);
    refused(&|s| s.seconds = MAX_SECONDS + 1);
    refused(&|s| s.results.clear());
    refused(&|s| s.results[1].name = "total".into());
    refused(&|s| s.results[0].columns = vec!["A".into()]);
    refused(&|s| s.results[1].columns = vec!["A".into(), "A".into()]);
    refused(&|s| s.results[1].columns = vec![" ".into()]);
    for name in ["", "1a", "a b", "a-b", "__proto__", "đơn"] {
        refused(&|s| s.inputs[0].name = name.into());
    }
    refused(&|s| {
        let one = s.inputs[0].clone();
        let named = |at| Given {
            name: format!("i{at}"),
            ..one.clone()
        };
        s.inputs = (0..=MAX_NAMES).map(named).collect();
    });
    for wire in [
        json!({"code":"x","inputs":[],"results":[{"name":"a","type":"Text"}]}),
        json!({"code":"x","inputs":[],"results":[{"name":"a","type":"FilePath"}],"seconds":1}),
        json!({"code":"x","inputs":[],"results":[{"name":"a","type":"Text","columns":[]}],"seconds":1}),
        json!({"code":"x","inputs":[],"results":[{"name":"a","type":"Text"}],"seconds":1,"files":true}),
    ] {
        let wire = JsonLiteral::from_projected(wire).unwrap();
        assert_eq!(ScriptSetting::from_setting(&wire), None);
    }
}

#[test]
fn every_result_has_a_variable_of_its_own() {
    let script = setting();
    let fits = |to: &[(&str, &str)]| script_step(&bindings(&script, to)).is_some();
    assert!(fits(&[("total", "n"), ("rows", "t")]));
    assert!(!fits(&[("total", "n")]));
    assert!(!fits(&[("total", "n"), ("rows", "n")]));
    assert!(!fits(&[("total", "n"), ("rows", "orders")]));
    assert!(!fits(&[("total", "n"), ("other", "t")]));
    assert!(!fits(&[("total", "n"), ("rows", "t"), ("more", "m")]));
}

fn file(variables: Value, body: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"demo","name":"Script","revision":3,
        "variables":variables,"resources":[],"subflows":[],
        "layout":{"positions":{}},"body":body
    }))
    .unwrap()
}

fn step(node: &str, script: &ScriptSetting, outputs: Value) -> Value {
    json!({"id":node,"kind":"action","action":"script.javascript","version":2,
        "inputs":{"script":{"kind":"literal","value":{
            "type":"JSON","value":script.setting().unwrap().as_value()}}},
        "outputs":outputs})
}

fn open(wire: &[u8]) -> Option<WorkflowDraft> {
    match decode(wire) {
        Ok(OpenedWorkflow::Editable(draft)) => Some(draft),
        _ => None,
    }
}

fn variables() -> Value {
    json!([
        {"id":"day","name":"Day","type":"Date","scope":"input"},
        {"id":"orders","name":"Orders","type":"DataTable","scope":"local"},
        {"id":"n","name":"Total","type":"Integer","scope":"local"},
        {"id":"yes","name":"Any","type":"Boolean","scope":"local"},
        {"id":"rows","name":"Rows","type":"DataTable","scope":"output"},
        {"id":"file","name":"File","type":"FilePath","scope":"input"}
    ])
}

fn first() -> Value {
    let mut script = setting();
    script.inputs = vec![Given {
        name: "day".into(),
        variable: id("day"),
        ty: Scalar::Date,
    }];
    script.results[0].name = "orders".into();
    script.results[0].ty = Scalar::DataTable;
    script.results[1].name = "any".into();
    script.results[1].ty = Scalar::Boolean;
    script.results[1].columns.clear();
    step("first", &script, json!({"orders":"orders","any":"yes"}))
}

fn second() -> Value {
    step("second", &setting(), json!({"total":"n","rows":"rows"}))
}

#[test]
fn a_workflow_with_scripts_opens_and_saves_the_same() {
    let wire = file(variables(), json!([first(), second()]));
    let draft = open(&wire).expect("two scripts");
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved, serde_json::from_slice::<Value>(&wire).unwrap());
}

#[test]
fn a_script_gets_only_what_is_there_with_its_type() {
    // The table comes after the script that wants it.
    assert!(open(&file(variables(), json!([second(), first()]))).is_none());
    // The type in the setting is not the type of the variable.
    let mut wrong = second();
    wrong["inputs"]["script"]["value"]["value"]["inputs"][0]["type"] = json!("Text");
    assert!(open(&file(variables(), json!([first(), wrong]))).is_none());
    // A result goes into a variable of its own type.
    let mut wrong = second();
    wrong["outputs"]["total"] = json!("yes");
    assert!(open(&file(variables(), json!([first(), wrong]))).is_none());
    // An input of the workflow is never written.
    let mut wrong = first();
    wrong["outputs"]["orders"] = json!("file");
    assert!(open(&file(variables(), json!([wrong]))).is_none());
}

#[test]
fn a_yes_or_no_of_a_script_decides_an_if() {
    let choice = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"yes"},"then":[],"else":[]});
    assert!(open(&file(variables(), json!([first(), choice.clone()]))).is_some());
    assert!(open(&file(variables(), json!([choice, first()]))).is_none());
}

#[test]
fn the_form_offers_what_a_script_can_get() {
    let draft = open(&file(variables(), json!([first(), second()]))).unwrap();
    let editor = draft.editor();
    let (workflow, revision) = (editor.document().id(), draft.editor().document().revision());
    let before = |node: &str| {
        let node = id(node);
        let target = PriorTextTarget::Saved {
            workflow,
            revision,
            node: &node,
        };
        let found = editor.sources_of_step(SCRIPT_STEP, target).unwrap();
        found
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(before("first"), ["day"]);
    assert_eq!(before("second"), ["day", "orders", "yes"]);
}

fn local(name: &str, ty: Scalar) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Local,
    }
}

#[test]
fn a_new_script_and_its_new_variables_are_one_edit() {
    check_one_edit(SCRIPT_STEP);
    check_one_edit(PYTHON_STEP);
}

fn check_one_edit(identity: (&'static str, u32)) {
    let base = |body| file(variables(), body);
    let mut draft = open(&base(json!([first()]))).unwrap();
    let before = draft.to_bytes().unwrap();
    let mut script = setting();
    script.results.truncate(2);
    let write =
        |draft: &WorkflowDraft, new: bool, variables: Vec<Variable>, to: &[(&str, &str)]| {
            let document = draft.editor().document();
            let slot = InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: Vec::new(),
                left: document.body().last().map(|node| node.id().clone()),
                right: None,
            };
            Command::WriteStep {
                step: identity,
                workflow: document.id().clone(),
                revision: document.revision(),
                slot: new.then_some(slot),
                node_id: id("fresh"),
                bindings: bindings(&script, to),
                variables,
            }
        };
    let to = [("total", "new-total"), ("rows", "new-rows")];
    let both = || {
        vec![
            local("new-total", Scalar::Integer),
            local("new-rows", Scalar::DataTable),
        ]
    };
    // A variable that nothing writes, one twice, one missing: nothing changes.
    let mut stray = both();
    stray.push(local("stray", Scalar::Text));
    let mut twice = both();
    twice.push(both().remove(0));
    for refused in [stray, twice, both().split_off(1)] {
        let command = write(&draft, true, refused, &to);
        assert!(draft.dispatch(command).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
    draft.dispatch(write(&draft, true, both(), &to)).unwrap();
    let count = |draft: &WorkflowDraft| draft.editor().document().variables().len();
    let had = count(&open(&before).unwrap());
    assert_eq!(count(&draft), had + 2);
    assert!(open(&draft.to_bytes().unwrap()).is_some());

    // The saved step takes one more new variable, and gives one back.
    let to = [("total", "new-total"), ("rows", "other-rows")];
    let other = vec![local("other-rows", Scalar::DataTable)];
    draft.dispatch(write(&draft, false, other, &to)).unwrap();
    assert_eq!(count(&draft), had + 3);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(count(&draft), had + 2);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(count(&draft), had);
    let document = |bytes: &[u8]| {
        let mut wire: Value = serde_json::from_slice(bytes).unwrap();
        wire["revision"] = 0.into();
        wire
    };
    assert_eq!(document(&draft.to_bytes().unwrap()), document(&before));
}

#[test]
fn copied_scripts_work_with_the_variables_of_the_copy() {
    check_copy(second());
    check_copy(python(
        second(),
        "output = {'total': 0, 'rows': input['orders']}",
    ));
}

fn check_copy(second: Value) {
    let mut draft = open(&file(variables(), json!([first(), second]))).unwrap();
    let steps = draft.copy_steps(&[], &[id("first"), id("second")]).unwrap();
    let fresh = |old: &str| id(&format!("copy-{old}"));
    let locals = steps.declares(draft.editor().document());
    let locals = locals.into_iter().map(|variable| {
        let copy = Variable {
            id: fresh(variable.id.as_str()),
            name: format!("{} copy", variable.name),
            ..variable.clone()
        };
        (variable.id.clone(), copy)
    });
    let locals = locals.collect();
    let document = draft.editor().document();
    let command = Command::InsertSteps {
        slot: InsertionSlot {
            workflow: document.id().clone(),
            revision: document.revision(),
            scope: Vec::new(),
            left: Some(id("second")),
            right: None,
        },
        nodes: ["first", "second"].map(|old| (id(old), fresh(old))).into(),
        locals,
        steps: Box::new(steps),
    };
    draft.dispatch(command).unwrap();
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let copy = &wire["body"][3];
    let orders = fresh("orders");
    assert_eq!(wire["body"][2]["outputs"]["orders"], orders.as_str());
    let given = &copy["inputs"]["script"]["value"]["value"]["inputs"][0];
    assert!(given.to_string().contains(orders.as_str()), "{given}");
    assert!(open(&draft.to_bytes().unwrap()).is_some());
}

fn python(mut node: Value, source: &str) -> Value {
    node["action"] = json!(PYTHON_STEP.0);
    node["inputs"]["script"]["value"]["value"]["code"] = json!(source);
    node
}

#[test]
fn python_source_without_results_is_specific_to_version_two() {
    let script = ScriptSetting {
        code: "# Đơn hàng\r\nraise Exception('never run on open')\r\n".into(),
        inputs: vec![],
        results: vec![],
        seconds: DEFAULT_SECONDS,
    };
    let bound = bindings(&script, &[]);
    assert_eq!(script_step(&bound), None);
    assert_eq!(script_step_for(PYTHON_STEP, &bound), Some(script.clone()));
    let node = python(step("sample", &script, json!({})), &script.code);
    let save = |node| file(json!([]), json!([node]));
    let wire = save(node.clone());
    let draft = open(&wire).unwrap();
    let saved = draft.to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap(),
        serde_json::from_slice::<Value>(&wire).unwrap()
    );
    assert!(open(&saved).is_some());
    for (action, version) in [SCRIPT_STEP, (PYTHON_STEP.0, 1), (PYTHON_STEP.0, 3)] {
        let mut wrong = node.clone();
        wrong["action"] = json!(action);
        wrong["version"] = json!(version);
        assert!(open(&save(wrong)).is_none());
    }
    for key in ["path", "grant", "interpreter"] {
        let mut wrong = node.clone();
        wrong["inputs"]["script"]["value"]["value"][key] = json!("extra");
        assert!(open(&save(wrong)).is_none());
    }
    let mut wrong = node;
    wrong["outputs"] = json!({"extra":"n"});
    assert!(open(&file(variables(), json!([wrong]))).is_none());
}

#[test]
fn python_checks_typed_references_and_publishes_results_in_order() {
    let first = python(first(), "output = {'orders': [], 'any': False}");
    let second = python(second(), "output = {'total': 0, 'rows': input['orders']}");
    let choice = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"yes"},"then":[],"else":[]});
    let wire = file(variables(), json!([first, second, choice]));
    let saved = open(&wire).unwrap().to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap(),
        serde_json::from_slice::<Value>(&wire).unwrap()
    );
    assert!(open(&file(variables(), json!([second, first]))).is_none());
    let mut wrong = second.clone();
    wrong["outputs"]["total"] = json!("yes");
    assert!(open(&file(variables(), json!([first, wrong]))).is_none());
    let mut wrong = second;
    wrong["inputs"]["script"]["value"]["value"]["inputs"][0]["type"] = json!("Text");
    assert!(open(&file(variables(), json!([first, wrong]))).is_none());
}
