use lensweft_editor::workflow::preview_subflow_file;
use serde_json::{Value, json};
fn file(variables: Value, body: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"fixture","revision":1,"name":"Preview",
        "layout":{"positions":{}},"resources":[],"subflows":[],"variables":variables,
        "body":body
    }))
    .unwrap()
}

fn literal(ty: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}
#[test]
fn invisible_rule_text_changes_imported_execution() {
    use lensweft_catalog::Locale;
    use lensweft_editor::InsertionSlot;
    use lensweft_editor::workflow::{ImportSubflowTarget, OpenedWorkflow, decode};
    use lensweft_runtime::runtime_v1::{Request, Terminal, run};
    use lensweft_wait::{Deadline, StopSignal};
    use sha2::{Digest, Sha256};
    use std::{collections::HashMap, time::Duration};

    let log = |id, message| {
        json!({"kind":"action","id":id,"action":"system.log","version":1,
               "inputs":{"message":literal("Text",json!(message))},"outputs":{}})
    };
    let cases = ["Shop", "Sh\u{200b}op"].map(|word| {
        let raw = file(
            json!([{"id":"shop","name":word,"type":"Text","scope":"input",
                    "default":{"type":"Text","value":"Shop"}}]),
            json!([{"kind":"if","id":"choice","version":2,"condition":{
                "kind":"rules","match":"all","rules":[{
                    "source":"shop","compare":{"kind":"text","ignore_case":false},"op":"eq",
                    "values":[{"kind":"literal","value":word}]}]},
                "then":[log("accepted", "yes")],"else":[log("declined", "no")]}]),
        );
        let preview = preview_subflow_file(&raw).unwrap();
        let destination = file(json!([]), json!([]));
        let OpenedWorkflow::Editable(mut draft) = decode(&destination).unwrap() else {
            panic!("destination is editable");
        };
        let document = draft.editor().document();
        let target = ImportSubflowTarget {
            owner: None,
            slot: InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: Vec::new(),
                left: None,
                right: None,
            },
        };
        draft.import_subflow_file(&target, &preview).unwrap();
        let bytes = draft.to_bytes().unwrap();
        let document = draft.editor().document();
        let stop = StopSignal::default().control();
        let report = run(Request {
            workflow: &bytes,
            workflow_id: document.id(),
            revision: document.revision(),
            revision_hash: Sha256::digest(&bytes).into(),
            generation: 1,
            inputs: &HashMap::new(),
            control: &stop,
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        });
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.log.entries.len(), 1);
        let names = preview.documents().next().unwrap().2;
        let shown = [Locale::En, Locale::Vi]
            .map(|locale| preview.steps()[0].inputs[0].binding.accessible_name(locale));
        (
            names[0].name.clone(),
            shown,
            report.log.entries[0].text.clone(),
        )
    });
    assert_eq!([cases[0].2.as_str(), cases[1].2.as_str()], ["yes", "no"]);
    let visible = |text: &str| text.replace('\u{200b}', "");
    assert_ne!(visible(&cases[0].0), visible(&cases[1].0));
    for (left, right) in cases[0].1.iter().zip(&cases[1].1) {
        assert_ne!(visible(left), visible(right));
    }
}
