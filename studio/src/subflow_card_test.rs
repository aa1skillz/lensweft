use super::*;
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

fn draft(wire: Value) -> Draft {
    match decode(&serde_json::to_vec(&wire).unwrap()).unwrap() {
        OpenedWorkflow::Editable(workflow) => Draft::new(workflow),
        OpenedWorkflow::ReadOnly(why) => panic!("{:?}", why.reason()),
    }
}

fn read(id: &str, path: Value, table: &str) -> Value {
    json!({"id":id,"kind":"action","action":"csv.read","version":1,
        "inputs":{"path":path},"outputs":{"table":table}})
}

fn file(path: &str) -> Value {
    json!({"kind":"literal","value":{"type":"FilePath","value":path}})
}

fn web(id: &str, host: &str, out: &str) -> Value {
    let text = |text: &str| json!({"kind":"literal","value":{"type":"Text","value":text}});
    json!({"id":id,"kind":"action","action":"http.request","version":2,
        "inputs":{"host":text(host),"path":text("/orders")},"outputs":{"text":out}})
}

fn call(id: &str, subflow: &str, inputs: Value, outputs: Value) -> Value {
    json!({"id":id,"kind":"call","version":1,"subflow":subflow,
        "inputs":inputs,"outputs":outputs})
}

fn variable(id: &str, name: &str, ty: &str, scope: &str) -> Value {
    json!({"id":id,"name":name,"type":ty,"scope":scope})
}

/// "Orders" asks a server twice and reads the file that its call names. "Use"
/// takes only the table of it.
fn fixture(given: Value) -> Draft {
    draft(json!({
        "schema_version":1,"workflow_id":"flow","name":"Month end","revision":1,
        "layout":{"positions":{}},"resources":[],
        "variables":[
            variable("chosen", "Chosen file", "FilePath", "input"),
            variable("table", "Orders", "DataTable", "local"),
            variable("answer", "Answer", "Text", "local"),
            variable("last", "Last answer", "Text", "output")
        ],
        "subflows":[
            {"id":"orders","name":"Get orders","layout":{"positions":{}},
                "variables":[
                    variable("path", "File", "FilePath", "input"),
                    variable("out", "Orders", "DataTable", "output"),
                    variable("text", "Answer", "Text", "output")],
                "body":[web("w1", "orders.example.invalid", "text"),
                    web("w2", "orders.example.invalid", "text"),
                    read("r1", json!({"kind":"variable","id":"path"}), "out")]},
            {"id":"use","name":"Use them","layout":{"positions":{}},
                "variables":[
                    variable("rows", "Rows", "DataTable", "input"),
                    variable("said", "Said", "Text", "output")],
                "body":[web("w3", "other.example.invalid", "said")]}
        ],
        "body":[
            call("first", "orders", json!({"path":given}),
                json!({"out":"table","text":"answer"})),
            call("second", "use", json!({"rows":{"kind":"variable","id":"table"}}),
                json!({"said":"last"}))
        ]
    }))
}

fn step<'a>(draft: &'a Draft, id: &str) -> &'a Node {
    draft.node(&Id::new(id).unwrap()).unwrap()
}

#[test]
fn a_card_names_only_what_its_steps_really_reach() {
    let host = Reached::Web("orders.example.invalid".into());
    // The file that the call names itself, and the server once.
    let known = fixture(file("C:\\Data\\december.csv"));
    let first = step(&known, "first");
    assert_eq!(
        reaches(known.document(), first),
        [host.clone(), Reached::File("december.csv".into())]
    );
    // Nobody knows yet which file the user will choose for the run.
    let asked = fixture(json!({"kind":"variable","id":"chosen"}));
    assert_eq!(reaches(asked.document(), step(&asked, "first")), [host]);
}

#[test]
fn a_name_stands_on_a_line_only_where_the_value_goes_on() {
    let draft = fixture(file("december.csv"));
    let data = CardData::for_draft(&RefCell::default(), &draft);
    let names = |id: &str| -> Vec<_> {
        { data.passed_on(step(&draft, id).id()).iter() }
            .map(|(_, name, ty)| (name.clone(), *ty))
            .collect()
    };
    // The answer is given too, but the next step does not use it.
    assert_eq!(names("first"), [("Orders".into(), Scalar::DataTable)]);
    // After the last step it is what the workflow gives.
    assert_eq!(names("second"), [("Last answer".into(), Scalar::Text)]);
}

#[test]
fn the_place_of_a_step_is_found_through_calls_in_calls() {
    let mut wire: Value = serde_json::from_slice(&fixture(file("a.csv")).workflow_bytes()).unwrap();
    let outer = json!({"id":"outer","name":"Both","layout":{"positions":{}},"variables":[
            variable("inner", "Inner", "DataTable", "local"),
            variable("words", "Words", "Text", "local")],
        "body":[web("w9", "x.example.invalid", "words"),
            call("deep", "orders", json!({"path":file("b.csv")}), json!({"out":"inner"}))]});
    wire["subflows"].as_array_mut().unwrap().push(outer);
    wire["body"] = json!([call("top", "outer", json!({}), json!({}))]);
    let draft = draft(wire);
    let document = draft.document();
    let place = |subflow: &str, step: &str| {
        let subflow = document.subflow(&Id::new(subflow).unwrap()).unwrap();
        subflow_steps::place_inside(document, &subflow.document, &Id::new(step).unwrap())
    };
    assert_eq!(place("orders", "r1"), Some(3));
    assert_eq!(place("outer", "r1"), Some(2), "the step that calls it");
    assert_eq!(place("use", "r1"), None);
    // And the file of the inner call is seen from the outer card.
    let reached = reaches(document, step(&draft, "top"));
    assert!(reached.contains(&Reached::File("b.csv".into())));
}

#[test]
fn changing_a_workflow_rebuilds_card_relationships_and_undo_restores_them() {
    let cache = RefCell::default();
    let mut draft = fixture(file("december.csv"));
    let first = Id::new("first").unwrap();
    let second = Id::new("second").unwrap();
    let table = Id::new("table").unwrap();
    let data = CardData::for_draft(&cache, &draft);
    assert_eq!(
        data.writers[&table].as_slice(),
        std::slice::from_ref(&first)
    );
    assert_eq!(data.passed_on(&first)[0].1, "Orders");
    assert!(Rc::ptr_eq(&data, &CardData::for_draft(&cache, &draft)));

    draft
        .edit_steps(lensweft_editor::Command::RenameVariable {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            variable: table.clone(),
            name: "Invoices".into(),
        })
        .unwrap();
    draft.selected = Some(first.clone());
    let target = draft.binding_target().unwrap();
    assert!(
        draft
            .set_call_inputs(
                &target,
                [(
                    Id::new("path").unwrap(),
                    Input::FilePath("january.csv".into())
                )]
                .into()
            )
            .unwrap()
    );
    let edited = CardData::for_draft(&cache, &draft);
    assert_eq!(
        edited.writers[&table].as_slice(),
        std::slice::from_ref(&first)
    );
    assert_eq!(edited.passed_on(&first)[0].1, "Invoices");
    assert!(
        edited
            .reached(&first)
            .contains(&Reached::File("january.csv".into()))
    );

    let last = Id::new("last").unwrap();
    let answer = Id::new("answer").unwrap();
    let Node::Call { inputs, .. } = step(&draft, "second") else {
        panic!("a call");
    };
    draft
        .edit_steps(lensweft_editor::Command::SetCall {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: second.clone(),
            inputs: inputs.clone(),
            outputs: [(Id::new("said").unwrap(), answer.clone())].into(),
        })
        .unwrap();
    let rerouted = CardData::for_draft(&cache, &draft);
    assert!(!rerouted.writers.contains_key(&last));
    assert_eq!(rerouted.writers[&answer], [first.clone(), second.clone()]);
    assert!(rerouted.passed_on(&second).is_empty());

    draft.undo().unwrap();
    draft.undo().unwrap();
    draft.undo().unwrap();
    let undone = CardData::for_draft(&cache, &draft);
    assert_eq!(undone.passed_on(&first), data.passed_on(&first));
    assert_eq!(undone.reached(&first), data.reached(&first));
    assert_eq!(undone.writers, data.writers);

    let other = fixture(file("february.csv"));
    assert_eq!(other.document().revision(), data.revision);
    assert!(
        CardData::for_draft(&cache, &other)
            .reached(&first)
            .contains(&Reached::File("february.csv".into()))
    );
}
