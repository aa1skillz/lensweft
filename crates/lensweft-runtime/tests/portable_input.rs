use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Date, EditorSession, Id, Input, Node, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::{
    portable_date,
    portable_input::{DateEdge, Error, TextEdge},
    portable_text::{
        check_bindings, check_json, execute, execute_json, Error as ActionError, Request,
        MAX_TEXT_BYTES,
    },
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, thread, time::Duration};

const PARSE: &[u8] = include_bytes!("../examples/parse_json.lwflow");

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn deadline() -> Deadline {
    Deadline::after(Duration::from_secs(5)).unwrap()
}

fn request<'a>(
    workflow: &'a [u8],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
    deadline: Deadline,
) -> Request<'a> {
    Request {
        workflow,
        revision_hash: Sha256::digest(workflow).into(),
        inputs,
        control,
        deadline,
    }
}

fn trim() -> Vec<u8> {
    let action = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Variable(id("original")))].into(),
            outputs: [("text".into(), id("trimmed"))].into(),
        },
    )
    .unwrap();
    let doc = WorkflowDocument::with_variables(
        id("invoiceEnvelope"),
        1,
        vec![Node::Action {
            id: id("normalize"),
            action,
        }],
        [("original", Scope::Input), ("trimmed", Scope::Output)]
            .map(|(name, scope)| Variable {
                id: id(name),
                name: name.into(),
                ty: Scalar::Text,
                scope,
            })
            .into(),
    )
    .unwrap();
    WorkflowDraft::new("Normalize invoice envelope", EditorSession::new(doc))
        .to_bytes()
        .unwrap()
}

#[test]
fn original_portable_adapters_preserve_typed_invoice_data_across_the_edge() {
    let trim = trim();
    // Same pinned workflow pair and explicit edge for different invoice data.
    for (code, amount) in [("0007", "9007199254740993.0100"), ("0100", "-1.20")] {
        let padded = format!(
            "\u{00a0} {{\"code\":\"{code}\",\"amount\":{amount},\"memo\":null,\"label\":\"Đơn\"}}\t"
        );
        let input = HashMap::from([(id("original"), Input::Text(padded))]);
        let signal = StopSignal::default();
        let control = signal.control();
        let end = deadline();
        let mut result = None;
        check_bindings(request(&trim, &input, &control, end)).unwrap();
        execute(request(&trim, &input, &control, end), &mut result).unwrap();

        let mut prepared = HashMap::new();
        TextEdge {
            producer_node: &id("normalize"),
            producer_destination: &id("trimmed"),
            consumer_input: &id("source"),
        }
        .bind(result.unwrap(), &mut prepared, &control, end)
        .unwrap();

        let mut parsed = None;
        check_json(request(PARSE, &prepared, &control, end)).unwrap();
        execute_json(request(PARSE, &prepared, &control, end), &mut parsed).unwrap();
        let parsed = parsed.unwrap();
        assert_eq!(parsed.destination, id("invoiceData"));
        let value = parsed.value.as_value();
        assert_eq!(value["code"], code);
        assert_eq!(value["amount"].as_number().unwrap().to_string(), amount);
        assert!(value.get("memo").unwrap().is_null());
        assert_eq!(value["label"], "Đơn");
    }
}

#[test]
fn denied_edges_leave_the_map_unchanged_and_do_not_disclose_data() {
    let from = id("privateProducer");
    let output = id("privateOutput");
    let to = id("privateInput");
    let edge = || TextEdge {
        producer_node: &from,
        producer_destination: &output,
        consumer_input: &to,
    };
    let result = |node_id, destination, value| Bound {
        node_id,
        destination,
        value,
    };
    let control = StopSignal::default().control();
    let end = deadline();
    let original = HashMap::from([(to.clone(), Input::Text("existing".into()))]);
    let mut inputs = original.clone();
    for (result, expected) in [
        (
            result(id("other"), output.clone(), "private-data".into()),
            Error::SourceMismatch,
        ),
        (
            result(from.clone(), id("other"), "private-data".into()),
            Error::SourceMismatch,
        ),
        (
            result(
                from.clone(),
                output.clone(),
                format!("{}x", "é".repeat(MAX_TEXT_BYTES / 2)),
            ),
            Error::TooLarge,
        ),
        (
            result(from.clone(), output.clone(), "private-data".into()),
            Error::Occupied,
        ),
    ] {
        let error = edge().bind(result, &mut inputs, &control, end).unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error:?}").contains("private"));
        assert_eq!(inputs, original);
    }
    let exact = "é".repeat(MAX_TEXT_BYTES / 2);
    let mut vacant = HashMap::new();
    edge()
        .bind(
            result(from.clone(), output.clone(), exact.clone()),
            &mut vacant,
            &control,
            end,
        )
        .unwrap();
    assert_eq!(vacant.get(&to), Some(&Input::Text(exact)));
}

#[test]
fn original_wait_latches_and_consumer_checks_remain_authoritative() {
    let node = id("normalize");
    let destination = id("trimmed");
    let source = id("source");
    let edge = |consumer_input| TextEdge {
        producer_node: &node,
        producer_destination: &destination,
        consumer_input,
    };
    let bound = || Bound {
        node_id: node.clone(),
        destination: destination.clone(),
        value: "null".into(),
    };

    let signal = StopSignal::default();
    let control = signal.control();
    let end = deadline();
    let expired = Deadline::after(Duration::from_millis(1)).unwrap();
    while !expired.remaining().is_zero() {
        thread::sleep(expired.remaining());
    }
    let mut inputs = HashMap::new();
    assert_eq!(
        edge(&source).bind(bound(), &mut inputs, &control, expired),
        Err(Error::Wait(WaitError::TimedOut))
    );
    assert!(inputs.is_empty());

    let wrong = id("privateWrongInput");
    edge(&wrong)
        .bind(bound(), &mut inputs, &control, end)
        .unwrap();
    let error = check_json(request(PARSE, &inputs, &control, end)).unwrap_err();
    assert_eq!(error.reason, ActionError::InvalidBinding);
    assert!(!format!("{error:?}").contains("private"));
    let mut parsed = None;
    assert_eq!(
        execute_json(request(PARSE, &inputs, &control, end), &mut parsed),
        Err(ActionError::InvalidBinding)
    );
    let mut inputs = HashMap::new();
    edge(&source)
        .bind(bound(), &mut inputs, &control, end)
        .unwrap();
    let mut stale = request(PARSE, &inputs, &control, end);
    stale.revision_hash = [0; 32];
    assert_eq!(
        execute_json(stale, &mut parsed),
        Err(ActionError::StaleRevision)
    );
    control.cancel();
    let mut empty = HashMap::new();
    assert_eq!(
        edge(&source).bind(bound(), &mut empty, &control, end),
        Err(Error::Wait(WaitError::Cancelled))
    );
    assert_eq!(
        execute_json(request(PARSE, &inputs, &control, end), &mut parsed),
        Err(ActionError::Wait(WaitError::Cancelled))
    );
    signal.stop();
    assert_eq!(
        edge(&source).bind(bound(), &mut empty, &control, end),
        Err(Error::Wait(WaitError::Stopped))
    );
    assert_eq!(
        execute_json(request(PARSE, &inputs, &control, end), &mut parsed),
        Err(ActionError::Wait(WaitError::Stopped))
    );
    assert!(parsed.is_none());
    assert!(empty.is_empty());
}

const REPLACE: &[u8] = include_bytes!("../examples/text/replace.lwflow");

struct ReviewedFixture {
    reloaded: Vec<u8>,
    pin: [u8; 32],
}

fn save_reviewed_fixture(wire: &[u8], path: &std::path::Path) -> ReviewedFixture {
    let OpenedWorkflow::Editable(mut draft) = decode(wire).unwrap() else {
        panic!("synthetic fixture is not editable");
    };
    draft.save_as(path).unwrap();
    let reviewed = std::fs::read(path).unwrap();
    let pin = Sha256::digest(&reviewed).into();
    let OpenedWorkflow::Editable(reopened) = open(path).unwrap() else {
        panic!("reviewed synthetic fixture is not editable");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
    let reloaded = std::fs::read(path).unwrap();
    assert_eq!(reviewed, reloaded);
    ReviewedFixture { reloaded, pin }
}

#[derive(Debug, Eq, PartialEq)]
enum FixtureReleaseError {
    SourceRetired,
    Wait(WaitError),
}

// This deterministic synthetic lab gate is not a source-admission API. The
// real consumer has already returned, but its output is still private here.
fn release_fixture_result(
    staged: Bound<String>,
    reviewed: [u8; 32],
    selected_now: Option<[u8; 32]>,
    control: &WaitControl,
    end: Deadline,
    result: &mut Option<Bound<String>>,
) -> Result<(), FixtureReleaseError> {
    control.check().map_err(FixtureReleaseError::Wait)?;
    if end.remaining().is_zero() {
        return Err(FixtureReleaseError::Wait(WaitError::TimedOut));
    }
    if selected_now != Some(reviewed) {
        return Err(FixtureReleaseError::SourceRetired);
    }
    *result = Some(staged);
    Ok(())
}

#[test]
fn json_string_saved_parse_to_replace_releases_only_after_original_source_gate() {
    let dir = tempfile::tempdir().unwrap();
    let producer = save_reviewed_fixture(PARSE, &dir.path().join("parse.lwflow"));
    let consumer = save_reviewed_fixture(REPLACE, &dir.path().join("replace.lwflow"));
    for (terminal, superseded) in [
        (None, false),
        (Some(FixtureReleaseError::SourceRetired), false),
        (Some(FixtureReleaseError::SourceRetired), true),
        (Some(FixtureReleaseError::Wait(WaitError::Stopped)), false),
    ] {
        let signal = StopSignal::default();
        let control = signal.control();
        let end = deadline();
        let incoming = HashMap::from([(
            id("source"),
            Input::Text(r#""\u0110\u01a1n/0007 🧵""#.into()),
        )]);
        let parse = Request {
            revision_hash: producer.pin,
            ..request(&producer.reloaded, &incoming, &control, end)
        };
        let mut parsed = None;
        execute_json(parse, &mut parsed).unwrap();

        let mut prepared = HashMap::new();
        TextEdge {
            producer_node: &id("parseInvoice"),
            producer_destination: &id("invoiceData"),
            consumer_input: &id("trimmed"),
        }
        .bind_json_string(parsed.unwrap(), &mut prepared, &control, end)
        .unwrap();
        assert_eq!(
            prepared.get(&id("trimmed")),
            Some(&Input::Text("Đơn/0007 🧵".into()))
        );
        let mut private_stage = None;
        let mut published = None;
        execute(
            Request {
                revision_hash: consumer.pin,
                ..request(&consumer.reloaded, &prepared, &control, end)
            },
            &mut private_stage,
        )
        .unwrap();
        let stage = private_stage.unwrap();
        assert_eq!(stage.destination, id("code"));
        assert_eq!(stage.value, "Đơn-0007 🧵");
        assert!(published.is_none());

        let current = match terminal {
            Some(FixtureReleaseError::SourceRetired) => superseded.then_some([0; 32]),
            Some(FixtureReleaseError::Wait(WaitError::Stopped)) => {
                signal.stop();
                Some(producer.pin)
            }
            _ => Some(producer.pin),
        };
        let permitted = terminal.is_none();
        assert_eq!(
            release_fixture_result(stage, producer.pin, current, &control, end, &mut published),
            terminal.map_or(Ok(()), Err)
        );
        assert_eq!(published.is_some(), permitted);
        if let Some(result) = published {
            assert_eq!(result.value, "Đơn-0007 🧵");
        }
    }
}

#[test]
fn json_string_refuses_non_strings_wrong_origin_and_occupied_without_mutation() {
    let signal = StopSignal::default();
    let control = signal.control();
    let end = deadline();
    let parse = |raw: &str| {
        let inputs = HashMap::from([(id("source"), Input::Text(raw.into()))]);
        let mut parsed = None;
        execute_json(request(PARSE, &inputs, &control, end), &mut parsed).unwrap();
        parsed.unwrap()
    };
    let node = id("parseInvoice");
    let output = id("invoiceData");
    let dst = id("trimmed");
    let edge = || TextEdge {
        producer_node: &node,
        producer_destination: &output,
        consumer_input: &dst,
    };
    let original = HashMap::from([(id("other"), Input::Text("existing".into()))]);
    let mut prepared = original.clone();
    for raw in [
        "null",
        "9007199254740993",
        "true",
        r#"["payload"]"#,
        r#"{"field":"payload"}"#,
    ] {
        let refusal = edge().bind_json_string(parse(raw), &mut prepared, &control, end);
        assert_eq!(refusal, Err(Error::NotJsonString));
        assert_eq!(format!("{:?}", refusal.unwrap_err()), "NotJsonString");
        assert_eq!(prepared, original);
    }
    let mut wrong = parse(r#""private context""#);
    wrong.node_id = id("unapprovedProducer");
    assert_eq!(
        edge().bind_json_string(wrong, &mut prepared, &control, end),
        Err(Error::SourceMismatch)
    );
    assert_eq!(prepared, original);
    let mut held = HashMap::from([(dst.clone(), Input::Text("held".into()))]);
    let previous = held.clone();
    assert_eq!(
        edge().bind_json_string(parse(r#""private context""#), &mut held, &control, end),
        Err(Error::Occupied)
    );
    assert_eq!(held, previous);

    // The explicit bridge neither trims nor rejects an empty String as Null.
    let mut vacant = HashMap::new();
    edge()
        .bind_json_string(parse(r#""""#), &mut vacant, &control, end)
        .unwrap();
    assert_eq!(vacant.get(&dst), Some(&Input::Text(String::new())));

    let mut stale_consumer = request(REPLACE, &vacant, &control, end);
    stale_consumer.revision_hash[0] ^= 1;
    let mut unavailable = None;
    assert_eq!(
        execute(stale_consumer, &mut unavailable),
        Err(ActionError::StaleRevision)
    );
    assert!(unavailable.is_none());

    let expired = Deadline::after(Duration::from_millis(1)).unwrap();
    while !expired.remaining().is_zero() {
        thread::sleep(expired.remaining());
    }
    let mut empty = HashMap::new();
    assert_eq!(
        edge().bind_json_string(parse(r#""held""#), &mut empty, &control, expired),
        Err(Error::Wait(WaitError::TimedOut))
    );
    assert!(empty.is_empty());
}

const DATE_BOUNDARY: &[u8] = br#"{
  "schema_version":1,"workflow_id":"opening","name":"Opening date","revision":5,
  "variables":[{"id":"producerDate","name":"Opening date","type":"Date","scope":"output"}],
  "resources":[],"subflows":[],"layout":{"positions":{}},
  "body":[{"kind":"action","id":"openingBoundary","action":"date.boundary","version":1,
  "inputs":{
    "value":{"kind":"literal","value":{"type":"Date","value":"2033-04-15"}},
    "which":{"kind":"literal","value":{"type":"Text","value":"start_of_month"}}
  },"outputs":{"date":"producerDate"}}]
}"#;

fn produce_opening_date(control: &WaitControl, end: Deadline) -> Bound<Date> {
    let mut staged = None;
    portable_date::execute(
        portable_date::Request {
            workflow: DATE_BOUNDARY,
            revision_hash: Sha256::digest(DATE_BOUNDARY).into(),
            control,
            deadline: end,
        },
        &mut staged,
    )
    .unwrap();
    staged.unwrap()
}

#[test]
fn date_edge_binds_the_exact_typed_output_to_an_independently_selected_input() {
    let control = StopSignal::default().control();
    let end = deadline();
    let source = produce_opening_date(&control, end);
    let other = id("label");
    let target = id("periodInput");
    let mut inputs = HashMap::from([(other.clone(), Input::Text("report".into()))]);
    DateEdge {
        producer_node: &id("openingBoundary"),
        producer_destination: &id("producerDate"),
        consumer_input: &target,
    }
    .bind(source, &mut inputs, &control, end)
    .unwrap();
    assert_eq!(inputs.len(), 2);
    assert_eq!(
        inputs.get(&target),
        Some(&Input::Date(Date::new(2033, 4, 1).unwrap()))
    );
    assert_eq!(inputs.get(&other), Some(&Input::Text("report".into())));
    assert!(!inputs.contains_key(&id("producerDate")));
}

#[test]
fn date_edge_refuses_wrong_identity_vacancy_or_original_wait_without_mutation() {
    let signal = StopSignal::default();
    let control = signal.control();
    let end = deadline();
    let source = produce_opening_date(&control, end);
    let target = id("periodInput");
    let producer_node = id("openingBoundary");
    let producer_destination = id("producerDate");
    let edge = || DateEdge {
        producer_node: &producer_node,
        producer_destination: &producer_destination,
        consumer_input: &target,
    };
    let bound = |node, destination| Bound {
        node_id: node,
        destination,
        value: source.value,
    };
    let same_source = || bound(source.node_id.clone(), source.destination.clone());
    let previous = HashMap::from([(target.clone(), Input::Date(Date::new(2031, 5, 31).unwrap()))]);
    let mut inputs = previous.clone();
    for wrong in [
        bound(id("foreignNode"), source.destination.clone()),
        bound(source.node_id.clone(), id("foreignDestination")),
    ] {
        assert_eq!(
            edge().bind(wrong, &mut inputs, &control, end),
            Err(Error::SourceMismatch)
        );
        assert_eq!(inputs, previous);
    }
    assert_eq!(
        edge().bind(same_source(), &mut inputs, &control, end),
        Err(Error::Occupied)
    );
    assert_eq!(inputs, previous);

    let expired = Deadline::after(Duration::from_millis(1)).unwrap();
    while !expired.remaining().is_zero() {
        thread::sleep(expired.remaining());
    }
    let mut vacant = HashMap::new();
    assert_eq!(
        edge().bind(same_source(), &mut vacant, &control, expired),
        Err(Error::Wait(WaitError::TimedOut))
    );
    control.cancel();
    assert_eq!(
        edge().bind(same_source(), &mut vacant, &control, end),
        Err(Error::Wait(WaitError::Cancelled))
    );
    signal.stop();
    assert_eq!(
        edge().bind(same_source(), &mut vacant, &control, end),
        Err(Error::Wait(WaitError::Stopped))
    );
    assert!(vacant.is_empty());
}
