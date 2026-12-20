//! Persisted Date Add admission on the exact current floor. No Runtime.
use lensweft_editor::workflow::{decode, OpenedWorkflow};
use serde_json::json;

#[test]
fn signed_date_add_is_editable_without_other_integer_admission() {
    let fixture = json!({
        "schema_version":1,"workflow_id":"date_add_floor","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"target","name":"Result","type":"Date","scope":"output"}],
        "body":[{"id":"step","kind":"action","action":"date.add","version":1,"inputs":{
            "value":{"kind":"literal","value":{"type":"Date","value":"2024-03-01"}},
            "amount":{"kind":"literal","value":{"type":"Integer","value":-1}},
            "unit":{"kind":"literal","value":{"type":"Text","value":"day"}}
        },"outputs":{"date":"target"}}]
    });
    let bytes = serde_json::to_vec(&fixture).unwrap();
    let Ok(OpenedWorkflow::Editable(draft)) = decode(&bytes) else {
        panic!("exact signed Date Add v1 must open editable on the current floor");
    };
    let encoded = draft.to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&encoded).unwrap(),
        fixture
    );
    let mut wrong = fixture;
    wrong["body"][0]["inputs"]["unit"]["value"]["value"] = json!("Day");
    assert!(matches!(
        decode(&serde_json::to_vec(&wrong).unwrap()),
        Ok(OpenedWorkflow::ReadOnly(_))
    ));
}
