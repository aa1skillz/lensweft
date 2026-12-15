//! Portable read-only selection from bounded JSON. No action activation.
use lensweft_editor::{
    workflow::{
        selection::{
            Error,
            Segment::{Index, Member},
        },
        JsonValue, MAX_JSON_DEPTH,
    },
    Id, Input,
};
use lensweft_runtime::portable_text::{execute_json, Request};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use serde_json::Value;
use std::{collections::HashMap, ptr, time::Duration};

fn allow() -> Result<(), ()> {
    Ok(())
}

#[test]
fn pinned_invoice_parse_preserves_precision_and_separates_null_from_missing() {
    const INVOICE: &[u8] = include_bytes!("../examples/parse_json.lwflow");
    // .lwflow is text=auto. Independently pin either checkout byte
    // sequence. Do not rewrite the workflow or trust a request-supplied hash.
    let pin = if INVOICE.contains(&b'\r') {
        [
            0x87, 0xf3, 0xfb, 0xbf, 0x86, 0x75, 0x52, 0x58, 0xf7, 0x4c, 0x77, 0x7f, 0x38, 0xdd,
            0x84, 0x6b, 0x4e, 0xcc, 0x24, 0x7b, 0x4c, 0x55, 0x8e, 0x0d, 0x99, 0x0f, 0x4d, 0xff,
            0x2b, 0xff, 0xd8, 0x86,
        ]
    } else {
        [
            0x82, 0x2e, 0x54, 0x7e, 0x8e, 0xca, 0x50, 0x07, 0xce, 0xf5, 0x46, 0x3b, 0x81, 0x70,
            0xec, 0x7c, 0x43, 0x29, 0xe6, 0x64, 0x35, 0xf2, 0x5e, 0x85, 0x56, 0x43, 0x97, 0xee,
            0xc1, 0x0d, 0xbd, 0xdb,
        ]
    };
    let body = r#"{"lines":[{"net":9007199254740993.0100,"memo":null},{"net":0}]}"#;
    let inputs = HashMap::from([(Id::new("source").unwrap(), Input::Text(body.into()))]);
    let control = StopSignal::default().control();
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    let mut slot = None;
    execute_json(
        Request {
            workflow: INVOICE,
            revision_hash: pin,
            inputs: &inputs,
            control: &control,
            deadline,
        },
        &mut slot,
    )
    .unwrap();
    let bound = slot.unwrap();
    assert_eq!(bound.node_id.as_str(), "parseInvoice");
    assert_eq!(bound.destination.as_str(), "invoiceData");
    let check = || {
        control.check()?;
        if deadline.remaining().is_zero() {
            return Err(WaitError::TimedOut);
        }
        Ok(())
    };
    let doc = &bound.value;
    let net = doc
        .select(&[Member("lines"), Index(0), Member("net")], check)
        .unwrap();
    assert!(ptr::eq(net, &doc.as_value()["lines"][0]["net"]));
    assert_eq!(
        net.as_number().unwrap().to_string(),
        "9007199254740993.0100"
    );
    assert_eq!(
        doc.select(&[Member("lines"), Index(0), Member("memo")], check),
        Ok(&Value::Null)
    );
    assert_eq!(
        doc.select(&[Member("lines"), Index(1), Member("memo")], check),
        Err(Error::Missing(2))
    );
    assert_eq!(
        doc.select(&[Member("lines"), Member("0")], check),
        Err(Error::WrongContainer(1))
    );
    control.cancel();
    assert_eq!(
        doc.select(&[], check),
        Err(Error::Interrupted(WaitError::Cancelled))
    );
}

#[test]
fn keys_are_exact_and_never_parse_as_paths_or_indices() {
    let doc = JsonValue::parse(r#"{"0":"zero","a.b[0]/~":{"":["Đơn"]},"é":false}"#).unwrap();
    assert!(ptr::eq(doc.select(&[], allow).unwrap(), doc.as_value()));
    assert_eq!(
        doc.select(&[Member("0")], allow).unwrap().as_str(),
        Some("zero")
    );
    assert_eq!(
        doc.select(&[Index(0)], allow),
        Err(Error::WrongContainer(0))
    );
    let field = [Member("a.b[0]/~"), Member(""), Index(0)];
    assert_eq!(doc.select(&field, allow).unwrap().as_str(), Some("Đơn"));
    assert_eq!(
        doc.select(&[Member("a.b[0]/~"), Member(""), Index(usize::MAX)], allow),
        Err(Error::Missing(2))
    );
    assert_eq!(
        doc.select(&[Member("e\u{301}")], allow),
        Err(Error::Missing(0))
    );
    assert_eq!(
        doc.select(&[Member("é"), Member("")], allow),
        Err(Error::WrongContainer(1))
    );
}

#[test]
fn validate_the_whole_path_budget_before_a_lookup_can_fail() {
    let doc = JsonValue::parse(&format!(
        "{}null{}",
        "[".repeat(MAX_JSON_DEPTH),
        "]".repeat(MAX_JSON_DEPTH)
    ))
    .unwrap();
    assert_eq!(
        doc.select(&[Index(0); MAX_JSON_DEPTH], allow),
        Ok(&Value::Null)
    );
    assert_eq!(
        doc.select(&[Member("absent"); MAX_JSON_DEPTH + 1], allow),
        Err(Error::TooDeep)
    );
    let name = "ê".repeat(JsonValue::MAX_BYTES / 2);
    let obj = JsonValue::parse("{}").unwrap();
    assert_eq!(obj.select(&[Member(&name)], allow), Err(Error::Missing(0)));
    assert_eq!(
        obj.select(&[Member("x"), Member(&name)], allow),
        Err(Error::TooLarge)
    );
}

#[test]
fn late_veto_masks_success_and_lookup_errors_without_formatting_caller_data() {
    let doc = JsonValue::parse(r#"{"secret":[null]}"#).unwrap();
    for last in [Index(0), Index(1), Member("private")] {
        // Admission, bounded path, first member and final lookup.
        for veto in 1..=4 {
            let mut n = 0;
            let error = doc
                .select(&[Member("secret"), last], || {
                    n += 1;
                    if n == veto {
                        Err("private reason")
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err();
            assert_eq!(n, veto);
            assert_eq!(error, Error::Interrupted("private reason"));
            assert_eq!(format!("{error:?}"), "Interrupted");
        }
    }
}

#[test]
fn emergency_stop_at_delivery_overrides_a_pending_shape_error() {
    let stop = StopSignal::default();
    let control = stop.control();
    let doc = JsonValue::parse("null").unwrap();
    let mut calls = 0;
    let result = doc.select(&[Index(0)], || {
        calls += 1;
        if calls == 3 {
            control.cancel();
            stop.stop();
        }
        control.check()
    });
    assert_eq!(result, Err(Error::Interrupted(WaitError::Stopped)));
}

#[test]
fn even_an_empty_path_needs_a_final_budget_check() {
    let doc = JsonValue::parse("true").unwrap();
    let mut calls = 0;
    let result = doc.select(&[], || {
        calls += 1;
        if calls == 1 {
            Ok(())
        } else {
            Err(WaitError::TimedOut)
        }
    });
    assert_eq!(result, Err(Error::Interrupted(WaitError::TimedOut)));
    assert_eq!(calls, 2);
}
