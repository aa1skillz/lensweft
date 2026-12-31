//! Request Input v2 authoring and wire only. No prompt, timer or execution.
use lensweft_catalog::{
    availability, resolve, Availability, Choices, Effect, FieldType, Kind, Role,
};
use lensweft_editor::{
    request_input_schema_valid,
    workflow::{
        decode, ConfirmTimeoutMillis, DraftEditError, DurationLiteral, JsonLiteral, OpenedWorkflow,
        ReadOnlyReason, RequestInputTimeoutMillis, WaitDurationMillis, WorkflowDraft,
        WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const REQUEST: &str = "system.request_input";
const FLOW: &str = "request_input_v2_fixture";
const STEP: &str = "request_step";
const V2: u32 = 2;
const REV: u64 = 7;
const MAX_TIMEOUT: u32 = 86_400_000;
const MAX_SCHEMA: usize = 8192;
const LABEL: &str = "  Nguô\u{300}n · Đã nhận?  ";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn row(key: &str, label: &str, ty: &str, required: bool) -> Value {
    json!({"key":key, "label":label, "type":ty, "required":required})
}

fn schema(fields: Vec<Value>) -> Value {
    json!({"schema_version":1, "fields":fields})
}

fn sample() -> Value {
    schema(vec![
        row("note_a", LABEL, "Text", true),
        row("checked-b", "Completed?", "Boolean", false),
    ])
}

fn literal(value: &Value) -> JsonLiteral {
    JsonLiteral::parse(&serde_json::to_string(value).unwrap()).unwrap()
}

fn tagged(ty: &str, value: Value) -> Value {
    json!({"kind":"literal", "value":{"type":ty, "value":value}})
}

fn declaration(value: &str, name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(value),
        name: name.into(),
        ty,
        scope,
    }
}

fn blank() -> WorkflowDraft {
    WorkflowDraft::new(
        "Synthetic request authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id(FLOW),
                REV,
                vec![],
                vec![
                    declaration("wrong_type", "Not a record", Scalar::Text, Scope::Output),
                    declaration("readonly", "Same caption", Scalar::Record, Scope::Input),
                    declaration("record_local", "Same caption", Scalar::Record, Scope::Local),
                    declaration(
                        "record_output",
                        "Same caption",
                        Scalar::Record,
                        Scope::Output,
                    ),
                ],
            )
            .unwrap(),
        ),
    )
}

fn request_timeout(millis: u32) -> Input {
    Input::Duration(DurationLiteral::from_request_input_timeout(
        RequestInputTimeoutMillis::new(millis).expect("positive exact Request Input milliseconds"),
    ))
}

fn confirm_timeout(millis: u32) -> Input {
    Input::Duration(DurationLiteral::from_confirm_timeout(
        ConfirmTimeoutMillis::new(millis).unwrap(),
    ))
}

fn unitless_timeout(wire: &str) -> Input {
    Input::Duration(DurationLiteral::from_wire(wire).unwrap())
}

fn bindings(value: &Value, timeout: u32, output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("schema".into(), Input::Json(literal(value))),
            ("timeout".into(), request_timeout(timeout)),
        ]
        .into(),
        outputs: [("values".into(), id(output))].into(),
    }
}

fn action(draft: &WorkflowDraft, value: &Value, timeout: u32, output: &str) -> Action {
    Action::request_input_v2(
        bindings(value, timeout, output),
        draft.editor().document().variables(),
    )
    .unwrap()
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id(FLOW),
        revision,
        scope: Vec::new(),
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id(STEP),
        action,
    }
}

fn directed(version: u32, revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id(FLOW),
        revision,
        node_id: id(STEP),
        binding: Binding::Field {
            action: REQUEST.into(),
            version,
            change,
        },
    }
}

fn input(key: &str, value: Input) -> Change {
    Change::Input {
        key: key.into(),
        value: Some(value),
    }
}

fn output(key: &str, binding: &str) -> Change {
    Change::Output {
        key: key.into(),
        value: Some(id(binding)),
    }
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("approved Request Input v2 fixture must be editable");
    };
    draft
}

fn unchanged(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let undo_depth = draft.editor().undo_depth();
    let history = draft.editor().history_state();
    let err = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().document().revision(), revision);
    assert_eq!(draft.editor().undo_depth(), undo_depth);
    assert_eq!(draft.editor().history_state(), history);
    err
}

#[test]
fn exact_catalog_header_stays_conditional_and_unsupported_at_runtime() {
    let v1 = resolve(REQUEST, Some(1)).unwrap();
    let v2 = resolve(REQUEST, Some(V2)).unwrap();
    assert!(!std::ptr::eq(v1, v2));
    assert!(std::ptr::eq(v1, lensweft_catalog::lookup(REQUEST).unwrap()));
    assert_eq!(v1.icon, "form");
    assert_eq!(v2.icon, "form");
    for (entry, version) in [(v1, 1), (v2, V2)] {
        let Kind::Action(profile) = &entry.kind else {
            panic!("expected exact Request Input action");
        };
        assert_eq!(entry.id, REQUEST);
        assert_eq!(profile.version, version);
        assert_eq!(profile.effect, Effect::Conditional);
        assert_eq!(profile.capabilities, &["user.prompt"]);
        let [schema, timeout, result] = profile.fields else {
            panic!("exactly two directed inputs and one result");
        };
        for (field, role, key, ty) in [
            (schema, Role::Input, "schema", FieldType::JSON),
            (timeout, Role::Input, "timeout", FieldType::Duration),
            (result, Role::Output, "values", FieldType::Record),
        ] {
            assert_eq!(field.role, role);
            assert_eq!(field.key, key);
            assert_eq!(field.ty, ty);
            assert!(field.required);
            assert_eq!(field.choices, Choices::Unspecified);
        }
        assert_eq!(
            availability(REQUEST, Some(version)),
            Availability::Unsupported
        );
    }
    assert_eq!(
        availability(REQUEST, Some(V2 + 1)),
        Availability::UnknownVersion
    );
}

#[test]
fn closed_schema_checks_exact_version_field_shapes_id_types_and_utf8_bounds() {
    let valid = sample();
    assert!(request_input_schema_valid(&literal(&valid)));
    assert_eq!(literal(&valid).as_value(), &valid);

    for count in [1, 16] {
        let fields = (0..count)
            .map(|n| row(&format!("k{n}"), "Title", "Text", n % 2 == 0))
            .collect();
        assert!(request_input_schema_valid(&literal(&schema(fields))));
    }
    assert!(request_input_schema_valid(&literal(&schema(vec![
        row(&"A".repeat(64), &"é".repeat(80), "Text", true),
        row(&"a".repeat(64), LABEL, "Boolean", false),
    ]))));

    let mut bad = vec![
        json!(null),
        json!([]),
        json!({"schema_version":2,"fields":valid["fields"]}),
        json!({"schema_version":"1","fields":valid["fields"]}),
        json!({"schema_version":1,"fields":valid["fields"],"default":{}}),
        json!({"schema_version":1}),
        json!({"schema_version":1,"fields":{}}),
        schema(vec![]),
        schema(
            (0..17)
                .map(|i| row(&format!("k{i}"), "Title", "Text", true))
                .collect(),
        ),
        schema(vec![
            row("same", "A", "Text", true),
            row("same", "B", "Boolean", false),
        ]),
    ];
    for key in [
        "",
        "_first",
        "1first",
        "é",
        "a b",
        "a.b",
        "a/b",
        &"a".repeat(65),
    ] {
        bad.push(schema(vec![row(key, "Label", "Text", true)]));
    }
    for label in ["", " \t\u{00a0} ", &"é".repeat(81)] {
        bad.push(schema(vec![row("ok", label, "Text", true)]));
    }
    for ty in [
        "text", "boolean", "Integer", "JSON", "Any", "Record", "Password",
    ] {
        bad.push(schema(vec![row("ok", "Label", ty, true)]));
    }
    for missing in ["key", "label", "type", "required"] {
        let mut incomplete = valid.clone();
        incomplete["fields"][0]
            .as_object_mut()
            .unwrap()
            .remove(missing);
        bad.push(incomplete);
    }
    for (key, wrong) in [
        ("required", json!("false")),
        ("required", json!(0)),
        ("label", json!(false)),
        ("key", json!(true)),
        ("type", json!(["Text"])),
        ("default", json!("never")),
    ] {
        let mut wrong_type = valid.clone();
        wrong_type["fields"][0][key] = wrong;
        bad.push(wrong_type);
    }
    for rejected in bad {
        assert!(
            !request_input_schema_valid(&literal(&rejected)),
            "{rejected}"
        );
    }
    for wrong in [
        r#"{"schema_version":1.0,"fields":[{"key":"a","label":"A","type":"Text","required":true}]}"#,
        r#"{"schema_version":1e0,"fields":[{"key":"a","label":"A","type":"Text","required":true}]}"#,
    ] {
        if let Ok(parsed) = JsonLiteral::parse(wrong) {
            assert!(!request_input_schema_valid(&parsed), "{wrong}");
        }
    }
    for duplicate in [
        r#"{"schema_version":1,"schema_version":1,"fields":[{"key":"a","label":"A","type":"Text","required":true}]}"#,
        r#"{"schema_version":1,"fields":[{"key":"a","key":"a","label":"A","type":"Text","required":true}]}"#,
    ] {
        assert!(JsonLiteral::parse(duplicate).is_err());
    }
    let over_depth = format!("{}0{}", "[".repeat(66), "]".repeat(66));
    assert!(JsonLiteral::parse(&over_depth).is_err());
}

fn schema_at_compact_len(size: usize) -> Value {
    let mut data = schema(
        (0..16)
            .map(|i| row(&format!("k{i}"), "A", "Text", true))
            .collect(),
    );
    let mut remaining = size - serde_json::to_vec(&data).unwrap().len();
    // Each U+0000 escape costs six compact bytes; casing, decoded byte
    // length, per-row label limits and field identifiers remain valid.
    for field in data["fields"].as_array_mut().unwrap() {
        let fill = (remaining / 6).min(159);
        let tail = (remaining - fill * 6).min(159 - fill);
        field["label"] = json!(format!("A{}{}", "\0".repeat(fill), "b".repeat(tail)));
        remaining -= fill * 6 + tail;
    }
    assert_eq!(remaining, 0);
    assert_eq!(serde_json::to_vec(&data).unwrap().len(), size);
    data
}

#[test]
fn compact_schema_budget_counts_escaped_bytes_and_is_inclusive() {
    for (len, expected) in [(MAX_SCHEMA, true), (MAX_SCHEMA + 1, false)] {
        let data = schema_at_compact_len(len);
        let compact = serde_json::to_string(&data).unwrap();
        let pretty = serde_json::to_string_pretty(&data).unwrap();
        assert!(pretty.len() > len);
        let direct = JsonLiteral::parse(&compact).unwrap();
        let formatted = JsonLiteral::parse(&pretty).unwrap();
        assert_eq!(direct, formatted);
        assert_eq!(request_input_schema_valid(&direct), expected);
        assert_eq!(request_input_schema_valid(&formatted), expected);
    }
}

#[test]
fn canonical_constructor_requires_exact_literals_and_existing_writable_record() {
    let draft = blank();
    let variables = draft.editor().document().variables();
    let value = sample();
    for (time, destination) in [(1, "record_local"), (MAX_TIMEOUT, "record_output")] {
        let ready =
            Action::request_input_v2(bindings(&value, time, destination), variables).unwrap();
        assert_eq!((ready.id(), ready.version()), (REQUEST, V2));
    }
    for timeout in [0, MAX_TIMEOUT + 1, u32::MAX] {
        assert!(RequestInputTimeoutMillis::new(timeout).is_none());
        let mut wrong = bindings(&value, 1, "record_output");
        wrong
            .inputs
            .insert("timeout".into(), unitless_timeout(&timeout.to_string()));
        assert!(matches!(
            Action::request_input_v2(wrong, variables),
            Err(EditError::InvalidBinding)
        ));
    }
    for target in ["readonly", "wrong_type", "missing"] {
        assert!(
            Action::request_input_v2(bindings(&value, 1, target), variables).is_err(),
            "{target}"
        );
    }
    let mut ambiguous = variables.to_vec();
    ambiguous.push(
        variables
            .iter()
            .find(|v| v.id.as_str() == "record_output")
            .unwrap()
            .clone(),
    );
    assert!(Action::request_input_v2(bindings(&value, 1, "record_output"), &ambiguous).is_err());

    let good = bindings(&value, 1, "record_output");
    let mut cases = Vec::new();
    for (key, invalid) in [
        (
            "schema",
            Input::Text(serde_json::to_string(&value).unwrap()),
        ),
        ("schema", Input::Variable(id("readonly"))),
        (
            "schema",
            Input::Json(literal(&json!({"schema_version":2,"fields":[]}))),
        ),
        ("timeout", Input::Text("1".into())),
        ("timeout", unitless_timeout("1")),
        (
            "timeout",
            Input::Duration(DurationLiteral::from_millis(
                WaitDurationMillis::new(1).unwrap(),
            )),
        ),
        ("timeout", confirm_timeout(1)),
    ] {
        let mut broken = good.clone();
        broken.inputs.insert(key.into(), invalid);
        cases.push(broken);
    }
    let mut extra = good.clone();
    extra.inputs.insert("default".into(), Input::Boolean(false));
    cases.push(extra);
    let mut extra_output = good.clone();
    extra_output
        .outputs
        .insert("result".into(), id("record_local"));
    cases.push(extra_output);
    let mut wrong_role = good.clone();
    wrong_role
        .inputs
        .insert("values".into(), Input::Variable(id("record_output")));
    cases.push(wrong_role);
    for missing in ["schema", "timeout"] {
        let mut broken = good.clone();
        broken.inputs.remove(missing);
        cases.push(broken);
    }
    let mut no_output = good;
    no_output.outputs.clear();
    cases.push(no_output);
    for broken in cases {
        assert!(Action::request_input_v2(broken, variables).is_err());
    }
}

#[test]
fn exact_v2_wire_and_directed_edits_reopen_and_undo_without_inline_or_wrong_scope() {
    let mut draft = blank();
    let before = wire(&draft);
    let initial = sample();
    let ready = action(&draft, &initial, 1, "record_local");
    assert!(matches!(
        unchanged(&mut draft, insert(ready.clone(), REV - 1)),
        DraftEditError::Edit(EditError::StaleRevision { .. })
    ));
    let unborn = declaration("new_record", "New record", Scalar::Record, Scope::Local);
    let mut hypothetical = draft.editor().document().variables().to_vec();
    hypothetical.push(unborn.clone());
    let would_be =
        Action::request_input_v2(bindings(&initial, 1, "new_record"), &hypothetical).unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id(STEP),
            action: would_be,
            variables: vec![unborn],
        },
    );
    draft
        .dispatch_with_diagnostic(insert(ready.clone(), REV))
        .unwrap();
    let mut expected = before.clone();
    expected["revision"] = json!(REV + 1);
    expected["body"] = json!([{
        "id":STEP,"kind":"action","action":REQUEST,"version":V2,
        "inputs":{
            "schema":tagged("JSON",initial),
            "timeout":tagged("Duration",json!(1))
        },
        "outputs":{"values":"record_local"}
    }]);
    assert_eq!(wire(&draft), expected);
    assert_eq!(draft.editor().undo_depth(), 1);
    let inserted = expected.clone();

    let Action::Catalog(whole) = ready else {
        panic!("exact Catalog profile")
    };
    unchanged(
        &mut draft,
        Command::SetBinding {
            workflow: id(FLOW),
            revision: REV + 1,
            node_id: id(STEP),
            binding: Binding::Catalog(whole.clone()),
        },
    );
    unchanged(
        &mut draft,
        directed(1, REV + 1, output("values", "record_output")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV, output("values", "record_output")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, output("timeout", "record_output")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, output("values", "readonly")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, output("values", "wrong_type")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, output("values", "no_such_record")),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, input("timeout", unitless_timeout("0"))),
    );
    unchanged(
        &mut draft,
        directed(V2, REV + 1, input("timeout", confirm_timeout(1))),
    );
    unchanged(
        &mut draft,
        directed(
            V2,
            REV + 1,
            input("schema", Input::Json(literal(&schema(vec![])))),
        ),
    );

    let edited_schema = schema(vec![row("other", "  Chú thích khác  ", "Boolean", true)]);
    let edits = [
        (
            input("schema", Input::Json(literal(&edited_schema))),
            "inputs",
            "schema",
            tagged("JSON", edited_schema),
        ),
        (
            input("timeout", request_timeout(MAX_TIMEOUT)),
            "inputs",
            "timeout",
            tagged("Duration", json!(MAX_TIMEOUT)),
        ),
        (
            output("values", "record_output"),
            "outputs",
            "values",
            json!("record_output"),
        ),
    ];
    // The original valid-shaped refusals still hold on the bare Editor route,
    // which does not have the persisted encoder preflight below.
    let mut bare = EditorSession::new(draft.editor().document().clone());
    let before_bare = bare.document().clone();
    for (change, _, _, _) in &edits {
        assert_eq!(
            bare.dispatch(directed(V2, REV + 1, (*change).clone())),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(bare.document(), &before_bare);
        assert_eq!(bare.undo_depth(), 0);
    }
    assert_eq!(
        bare.dispatch(Command::SetBinding {
            workflow: id(FLOW),
            revision: REV + 1,
            node_id: id(STEP),
            binding: Binding::Catalog(whole),
        }),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(bare.document(), &before_bare);
    assert_eq!(bare.undo_depth(), 0);
    for change in [
        Change::Input {
            key: "schema".into(),
            value: None,
        },
        Change::Input {
            key: "timeout".into(),
            value: None,
        },
        Change::Output {
            key: "values".into(),
            value: None,
        },
    ] {
        assert_eq!(
            unchanged(&mut draft, directed(V2, REV + 1, change)),
            DraftEditError::Edit(EditError::InvalidBinding)
        );
    }
    let unchanged_wire = draft.to_bytes().unwrap();
    draft
        .dispatch_with_diagnostic(directed(V2, REV + 1, output("values", "record_local")))
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap(), unchanged_wire);
    assert_eq!(draft.editor().undo_depth(), 1);

    let mut frames = vec![before, inserted];
    for (i, (change, parent, key, next)) in edits.into_iter().enumerate() {
        let revision = REV + 1 + i as u64;
        draft
            .dispatch_with_diagnostic(directed(V2, revision, change))
            .unwrap();
        expected["revision"] = json!(revision + 1);
        expected["body"][0][parent][key] = next;
        assert_eq!(wire(&draft), expected);
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().undo_depth(), 2 + i);
        frames.push(expected.clone());
    }
    let _ = frames.pop().unwrap(); // the final current frame needs no comparison
    for (depth, earlier) in frames.into_iter().enumerate().rev() {
        draft.dispatch_with_diagnostic(Command::Undo).unwrap();
        let mut restored = wire(&draft);
        assert_eq!(restored["revision"], json!(REV + 8 - depth as u64));
        restored["revision"] = earlier["revision"].clone();
        assert_eq!(restored, earlier);
        assert_eq!(draft.editor().undo_depth(), depth);
    }
}

#[test]
fn capacity_is_atomic_for_insert_and_directed_edit_using_actual_compact_wire() {
    let seed = blank();
    let small = sample();
    let ready = action(&seed, &small, 1, "record_output");
    let mut fitted = blank();
    fitted
        .dispatch_with_diagnostic(insert(ready.clone(), REV))
        .unwrap();
    let bytes = serde_json::to_vec(&wire(&fitted)).unwrap().len();
    let available = MAX_WORKFLOW_BYTES - bytes;
    let padded = |n| {
        let mut raw = wire(&seed);
        let name = format!("{}{}", raw["name"].as_str().unwrap(), "p".repeat(n));
        raw["name"] = json!(name);
        editable(&serde_json::to_vec(&raw).unwrap())
    };
    let mut at_cap = padded(available);
    at_cap
        .dispatch_with_diagnostic(insert(ready.clone(), REV))
        .unwrap();
    let exact = at_cap.to_bytes().unwrap();
    assert_eq!(exact.len(), MAX_WORKFLOW_BYTES);
    assert!(editable(&exact).to_bytes().unwrap() == exact);
    assert_eq!(
        unchanged(
            &mut at_cap,
            directed(V2, REV + 1, input("timeout", request_timeout(MAX_TIMEOUT)))
        ),
        DraftEditError::WireTooLarge
    );
    let mut over = padded(available + 1);
    assert_eq!(
        unchanged(&mut over, insert(ready, REV)),
        DraftEditError::WireTooLarge
    );
}

#[test]
fn legacy_and_future_request_input_are_byte_preserved_and_unadmitted_literals_refuse() {
    let seed = blank();
    let candidate = action(&seed, &sample(), 1, "record_output");
    let mut authored = blank();
    authored
        .dispatch_with_diagnostic(insert(candidate, REV))
        .unwrap();
    let latest = wire(&authored);
    for retired in [1, V2 + 1] {
        assert!(matches!(
            Action::catalog(REQUEST, retired, bindings(&sample(), 1, "record_output")),
            Err(EditError::InvalidBinding)
        ));
        let mut legacy = latest.clone();
        legacy["body"][0]["version"] = json!(retired);
        let bytes =
            format!(" \n{}\n ", serde_json::to_string_pretty(&legacy).unwrap()).into_bytes();
        let OpenedWorkflow::ReadOnly(held) = decode(&bytes).unwrap() else {
            panic!("Request Input version {retired} must remain read-only");
        };
        let cause = if retired == 1 {
            "literal type"
        } else {
            "action ID or version"
        };
        assert_eq!(held.reason(), &ReadOnlyReason::UnsupportedV1(cause));
        assert_eq!(held.original_bytes(), bytes);
    }

    for (wrong, cause) in [
        (
            tagged("Duration", json!(0)),
            "Request Input v2 positive milliseconds",
        ),
        (
            tagged("Duration", json!(MAX_TIMEOUT + 1)),
            "Request Input v2 positive milliseconds",
        ),
        (
            tagged("Duration", json!("1")),
            "Request Input v2 positive milliseconds",
        ),
        (
            tagged("Duration", json!(1.0)),
            "Request Input v2 positive milliseconds",
        ),
        (tagged("Integer", json!("1")), "literal type"),
        (tagged("Text", json!("1")), "literal type"),
        (json!({"kind":"variable","id":"readonly"}), "binding kind"),
    ] {
        let mut hostile = latest.clone();
        hostile["body"][0]["inputs"]["timeout"] = wrong;
        let bytes = serde_json::to_vec(&hostile).unwrap();
        let OpenedWorkflow::ReadOnly(held) = decode(&bytes).unwrap() else {
            panic!("invalid Request Input timeout entered Editor");
        };
        assert_eq!(held.reason(), &ReadOnlyReason::UnsupportedV1(cause));
        assert_eq!(held.original_bytes(), bytes);
    }

    let compact = serde_json::to_string(&latest).unwrap();
    let token = r#""type":"Duration","value":1"#;
    assert_eq!(compact.matches(token).count(), 1);
    for inexact in ["1e0", "1E0", "-0", "-1"] {
        let raw = compact.replacen(token, &format!(r#""type":"Duration","value":{inexact}"#), 1);
        match decode(raw.as_bytes()) {
            Ok(OpenedWorkflow::ReadOnly(held)) => {
                assert_eq!(
                    held.reason(),
                    &ReadOnlyReason::UnsupportedV1("Request Input v2 positive milliseconds")
                );
                assert_eq!(held.original_bytes(), raw.as_bytes());
            }
            Err(WorkflowError::Invalid("inexact Request Input milliseconds number spelling")) => {}
            _ => panic!("inexact Request Input milliseconds must not enter Editor: {inexact}"),
        }
    }
}
