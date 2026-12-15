use lensweft_editor::{
    workflow::WorkflowDraft, Action, Bindings, EditorSession, Id, Input, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::{
    portable_input::{Error, TextEdge},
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
