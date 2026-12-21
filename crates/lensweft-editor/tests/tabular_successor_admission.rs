//! A closed, well-formed action wire is not an installed native route.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, ReadOnlyReason, WorkflowDraft},
    Action, Bindings, EditError, EditorSession, Id, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn declaration(name: &str, scope: Scope) -> Variable {
    Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty: Scalar::DataTable,
        scope,
    }
}

fn literal(ty: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn reference(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

fn directed_column(table: &str) -> Value {
    let text = |value: &str| json!({"type":"Text","value":value});
    json!({"type":"Record","value":{
        "table_id":text(table),"provider_id":text("opaque_provider"),"schema_id":text("opaque_schema"),
        "schema_revision":text("opaque_rev"),"column_id":text("opaque_column")
    }})
}

#[test]
fn five_tabular_candidates_remain_outside_generic_catalog_insertion() {
    for action in [
        "data.filter",
        "data.validate",
        "data.group",
        "data.join",
        "data.deduplicate",
    ] {
        assert!(
            matches!(
                Action::catalog(action, 1, Bindings::default()),
                Err(EditError::InvalidBinding)
            ),
            "{action}"
        );
    }
}

#[test]
fn candidate_wire_cannot_install_a_route_and_is_retained_byte_for_byte() {
    let draft = WorkflowDraft::new(
        "Successor scope",
        EditorSession::new(
            WorkflowDocument::with_variables(
                Id::new("candidate").unwrap(),
                7,
                vec![],
                vec![
                    declaration("input", Scope::Input),
                    declaration("right", Scope::Input),
                    declaration("output", Scope::Output),
                    declaration("diagnostic", Scope::Local),
                ],
            )
            .unwrap(),
        ),
    );
    let base: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let predicate_ref = json!({
        "table_id":"input","provider_id":"opaque_provider","schema_id":"opaque_schema",
        "schema_revision":"opaque_rev","column_id":"opaque_column"
    });
    let condition = literal(
        "JSON",
        json!({"all":[{"column":predicate_ref,"op":"eq","text":"sample"}]}),
    );
    let keys = literal("List", json!([directed_column("input")]));
    let pair = json!({"type":"Record","value":{
        "left":directed_column("input"),"right":directed_column("right")
    }});
    let subjects = [
        (
            "data.filter",
            json!({"table":reference("input"),"condition":condition}),
            json!({"table":"output"}),
        ),
        (
            "data.validate",
            json!({"table":reference("input"),"schema":condition}),
            json!({"valid":"output","errors":"diagnostic"}),
        ),
        (
            "data.group",
            json!({"table":reference("input"),"keys":keys,"aggregations":literal("JSON",json!({"op":"count_rows","alias":"total"}))}),
            json!({"table":"output"}),
        ),
        (
            "data.join",
            json!({"left":reference("input"),"right":reference("right"),"keys":literal("List",json!([pair])),"mode":literal("Text",json!("inner")),"cardinality":literal("Text",json!("one_to_one"))}),
            json!({"table":"output","unmatched":"diagnostic"}),
        ),
        (
            "data.deduplicate",
            json!({"table":reference("input"),"keys":keys,"policy":literal("Text",json!("keep_first"))}),
            json!({"table":"output","duplicates":"diagnostic"}),
        ),
    ];
    for (action, inputs, outputs) in subjects {
        let mut candidate = base.clone();
        candidate["body"] = json!([{
            "kind":"action","id":"held_candidate","action":action,"version":1,
            "inputs":inputs,"outputs":outputs
        }]);
        let wire = serde_json::to_vec_pretty(&candidate).unwrap();
        let OpenedWorkflow::ReadOnly(cold) = decode(&wire).unwrap() else {
            panic!("{action} must not become editable from wire alone");
        };
        assert_eq!(
            cold.reason(),
            &ReadOnlyReason::UnsupportedV1("tabular successor requires an active authoring route")
        );
        assert_eq!(cold.original_bytes(), wire.as_slice(), "{action}");
    }
}
