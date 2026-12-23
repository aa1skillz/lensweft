//! Synthetic local host integration. This adds no action or path wire.
use lensweft_editor::{
    workflow::{
        decode, open,
        selection::{
            Field, PlanError, Segment,
            Segment::{Index, Member},
            MAX_PROJECTION_FIELDS, MAX_PROJECTION_SEGMENTS,
        },
        JsonValue, OpenedWorkflow, MAX_JSON_DEPTH,
    },
    Binding, Change, Command, Id, Input,
};
use lensweft_runtime::portable_text::{
    json_projection::{with_projection, Error},
    Error as ParseError, Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{cell::Cell, collections::HashMap, ptr, time::Duration};

const WORKFLOW: &[u8] = include_bytes!("../examples/parse_json.lwflow");
const INVOICE: &str = r#"{
  "invoice":{"id":"INV-0042","currency":"VND","lines":[
    {"số lượng":2,"net":9007199254740993.0100,"memo":null},
    {"số lượng":1,"net":12.3400}
  ]},
  "invoice.lines[0]":{"net":-1}
}"#;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn source(json: &str) -> HashMap<Id, Input> {
    [(id("source"), Input::Text(json.to_owned()))].into()
}

fn request<'a>(
    workflow: &'a [u8],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
) -> Request<'a> {
    Request {
        workflow,
        inputs,
        control,
        revision_hash: Sha256::digest(workflow).into(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    }
}

fn allow() -> Result<(), ()> {
    Ok(())
}

#[test]
fn saved_invoice_parse_projects_fields_once_with_exact_origin_and_numeric_semantics() {
    let OpenedWorkflow::Editable(mut draft) = decode(WORKFLOW).unwrap() else {
        panic!("existing parse fixture was not editable");
    };
    draft
        .dispatch(Command::SetBinding {
            workflow: id("invoice"),
            revision: 1,
            node_id: id("parseInvoice"),
            binding: Binding::Field {
                action: "data.parse_json".into(),
                version: 1,
                change: Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text(INVOICE.into())),
                },
            },
        })
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic-invoice.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("read-only");
    };
    assert_eq!(reopened.editor().document().revision(), 2);
    assert_eq!(reopened.editor().document(), draft.editor().document());
    // Independent trusted host chooses and pins the persisted draft before
    // servicing this read. Inspect has no access to an output slot.
    let approved = std::fs::read(&path).unwrap();
    let pin: [u8; 32] = Sha256::digest(&approved).into();
    let current = std::fs::read(&path).unwrap();
    let inputs = HashMap::new();
    let control = StopSignal::default().control();
    let mut req = request(&current, &inputs, &control);
    req.revision_hash = pin;
    let fields: &[&[Segment<'_>]] = &[
        &[],
        &[Member("invoice"), Member("id")],
        &[Member("invoice"), Member("currency")],
        &[Member("invoice"), Member("lines"), Index(0), Member("net")],
        &[Member("invoice"), Member("lines"), Index(0), Member("memo")],
        &[Member("invoice"), Member("lines"), Index(1), Member("memo")],
        &[Member("invoice"), Member("lines"), Member("0")],
        &[Member("invoice.lines[0]"), Member("net")],
        &[
            Member("invoice"),
            Member("lines"),
            Index(0),
            Member("số lượng"),
        ],
    ];
    let report = with_projection(req, fields, allow, |origin, fields| {
        let [
            Field::Present(root),
            Field::Present(invoice),
            Field::Present(currency),
            Field::Present(net),
            Field::Present(Value::Null),
            Field::Missing(3),
            Field::WrongContainer(2),
            Field::Present(dotted),
            Field::Present(quantity),
        ] = fields else {
            panic!("wrong field outcomes")
        };
        assert_eq!(origin.revision_hash, &pin);
        assert_eq!(origin.node.as_str(), "parseInvoice");
        assert_eq!(origin.destination.as_str(), "invoiceData");
        assert!(ptr::eq(*net, &root["invoice"]["lines"][0]["net"]));
        assert_eq!(dotted.as_i64(), Some(-1));
        assert_eq!(quantity.as_u64(), Some(2));
        (
            invoice.as_str().unwrap().to_owned(),
            currency.as_str().unwrap().to_owned(),
            net.as_number().unwrap().to_string(),
        )
    })
    .unwrap();
    assert_eq!(
        report,
        (
            "INV-0042".into(),
            "VND".into(),
            "9007199254740993.0100".into()
        )
    );
    assert_eq!(std::fs::read(path).unwrap(), approved);
}

#[test]
fn hop_budget_covers_all_paths_including_unreachable_suffixes() {
    let doc = JsonValue::parse("null").unwrap();
    let exact_hops = [Index(0); MAX_JSON_DEPTH];
    assert_eq!(2 * exact_hops.len(), MAX_PROJECTION_SEGMENTS);
    assert!(matches!(
        doc.select_many(&[&exact_hops, &exact_hops], allow)
            .unwrap()
            .as_slice(),
        [Field::WrongContainer(0), Field::WrongContainer(0)]
    ));
    assert_eq!(
        doc.select_many(&[&exact_hops, &exact_hops, &[Index(0)]], allow)
            .err(),
        Some(lensweft_editor::workflow::selection::BatchError::Plan(
            PlanError::AggregateSize
        ))
    );
}

#[test]
fn parse_source_is_pinned_and_plan_limits_refuse_before_inspection() {
    let inputs = source(INVOICE);
    let control = StopSignal::default().control();
    let run = || request(WORKFLOW, &inputs, &control);
    let mut stale = run();
    stale.revision_hash[0] ^= 1;
    assert_eq!(
        with_projection(stale, &[&[]], allow, |_, _| panic!("stale inspection")),
        Err::<(), _>(Error::Source(ParseError::StaleRevision))
    );
    let too_deep = [Index(0); MAX_JSON_DEPTH + 1];
    let max_name = "a".repeat(JsonValue::MAX_BYTES);
    let count = [&[][..]; MAX_PROJECTION_FIELDS + 1];
    for (paths, reason) in [
        (&[][..], PlanError::FieldCount),
        (&count[..], PlanError::FieldCount),
        (&[&too_deep[..]][..], PlanError::PathDepth),
        (
            &[&[Member("not present")][..], &[Member(&max_name)][..]][..],
            PlanError::AggregateSize,
        ),
    ] {
        assert_eq!(
            with_projection(run(), paths, allow, |_, _| panic!(
                "invalid plan inspection"
            )),
            Err::<(), _>(Error::Plan(reason))
        );
    }
    assert_eq!(
        with_projection(
            run(),
            &count[..MAX_PROJECTION_FIELDS],
            allow,
            |_, fields| {
                let Field::Present(first) = fields[0] else {
                    panic!("no root")
                };
                assert!(fields
                    .iter()
                    .all(|f| matches!(f, Field::Present(value) if ptr::eq(first, *value))));
                fields.len()
            }
        ),
        Ok(MAX_PROJECTION_FIELDS)
    );
}

#[test]
fn withdrawn_authority_hides_pending_parse_and_plan_diagnostics() {
    let inputs = source("not JSON");
    let control = StopSignal::default().control();
    let req = || request(WORKFLOW, &inputs, &control);
    assert_eq!(
        with_projection(req(), &[&[]], allow, |_, _| panic!("malformed source")),
        Err::<(), _>(Error::Source(ParseError::InvalidJson))
    );
    let calls = Cell::new(0);
    let result = with_projection(
        request(WORKFLOW, &inputs, &control),
        &[&[]],
        || {
            calls.set(calls.get() + 1);
            if calls.get() >= 2 {
                Err("private revalidation context")
            } else {
                Ok(())
            }
        },
        |_, _| panic!("malformed source inspection"),
    );
    assert_eq!(
        result,
        Err::<(), _>(Error::Access("private revalidation context"))
    );
    assert_eq!(format!("{:?}", result.unwrap_err()), "Access");

    let inputs = source(INVOICE);
    let calls = Cell::new(0);
    let result = with_projection(
        request(WORKFLOW, &inputs, &control),
        &[],
        || {
            calls.set(calls.get() + 1);
            if calls.get() >= 4 {
                Err(())
            } else {
                Ok(())
            }
        },
        |_, _| panic!("invalid plan inspection"),
    );
    assert_eq!(result, Err::<(), _>(Error::Access(())));
}

#[test]
fn final_revalidation_withholds_completed_result_if_host_pin_changed() {
    let inputs = source(INVOICE);
    let control = StopSignal::default().control();
    let request = request(WORKFLOW, &inputs, &control);
    let approved = request.revision_hash;
    let current_pin = Cell::new(approved);
    let moved = [7u8; 32];
    let result = with_projection(
        request,
        &[&[Member("invoice"), Member("id")]],
        || {
            (current_pin.get() == approved)
                .then_some(())
                .ok_or("stale host pin")
        },
        |_, fields| {
            assert!(matches!(fields, [Field::Present(_)]));
            // Fault-injection seam only: model a newer trusted host revision
            // arriving while the pure computation is completing.
            current_pin.set(moved);
            42
        },
    );
    assert_eq!(current_pin.get(), moved);
    assert_eq!(result, Err(Error::Access("stale host pin")));
}

#[test]
fn cancellation_stop_and_expired_original_deadline_prevent_delivery() {
    for stop_too in [false, true] {
        let stop = StopSignal::default();
        let control = stop.control();
        let inputs = source(INVOICE);
        let result = with_projection(
            request(WORKFLOW, &inputs, &control),
            &[&[]],
            allow,
            |_, fields| {
                assert!(matches!(fields, [Field::Present(_)]));
                // Synthetic final-delivery fault injection, never a UI path.
                control.cancel();
                if stop_too {
                    stop.stop();
                }
                42
            },
        );
        assert_eq!(
            result,
            Err(Error::Source(ParseError::Wait(if stop_too {
                WaitError::Stopped
            } else {
                WaitError::Cancelled
            })))
        );
    }

    // Let one valid minimum budget expire; never create a fresh one.
    let control = StopSignal::default().control();
    let inputs = source(INVOICE);
    let mut expired = request(WORKFLOW, &inputs, &control);
    expired.deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(expired.deadline.remaining());
    assert!(expired.deadline.remaining().is_zero());
    assert_eq!(
        with_projection(
            expired,
            &[&[]],
            || panic!("expired access check"),
            |_, _| { panic!("expired inspection") }
        ),
        Err::<(), Error<()>>(Error::Source(ParseError::Wait(WaitError::TimedOut)))
    );
}
