//! Local synthetic preview of a real revision-pinned data.parse_json step.
use lensweft_editor::{
    workflow::{
        decode, open,
        selection::{
            PlanError,
            Segment::{Index, Member},
            MAX_PROJECTION_FIELDS,
        },
        OpenedWorkflow,
    },
    Id, Input,
};
use lensweft_runtime::portable_text::{
    json_projection::{
        preview, Error, PreviewAccess, PreviewCell as CellValue, PreviewColumn, PreviewColumn::*,
        Shape as ValueShape, MAX_PREVIEW_SCALAR_BYTES,
    },
    Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{cell::Cell, collections::HashMap, time::Duration};

const WIRE: &[u8] = include_bytes!("../examples/parse_json.lwflow");
const INPUT: &str = r#"{
  "invoice":{"code":"INV-0058","lines":[{"net":9007199254740993.0100,"memo":null}]},
  "private":{"memo":"redacted","value":true},
  "flag":true,
  "comment":"Đã đối chiếu\n"
}"#;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn host(json: &str) -> HashMap<Id, Input> {
    [(id("source"), Input::Text(json.to_owned()))].into()
}

fn request<'a>(
    wire: &'a [u8],
    expected: [u8; 32],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
) -> Request<'a> {
    Request {
        workflow: wire,
        revision_hash: expected,
        inputs,
        control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    }
}

fn allow_source() -> Result<(), ()> {
    Ok(())
}

// Test helper only. The independent positive/negative authority case below
// uses an exact expected revision and literal typed paths instead.
fn allow_preview(_: &[u8; 32], _: &[PreviewColumn<'_>]) -> Result<(), ()> {
    Ok(())
}

#[test]
fn invoice_preview_keeps_data_exact_and_does_not_change_the_saved_workflow() {
    let OpenedWorkflow::Editable(mut draft) = decode(WIRE).unwrap() else {
        panic!("pinned parse template not editable");
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic-invoice-preview.lwflow");
    draft.save_as(&path).unwrap();
    let approved = std::fs::read(&path).unwrap();
    let pin: [u8; 32] = Sha256::digest(&approved).into();
    let input = host(INPUT);
    let control = StopSignal::default().control();

    let columns = [
        Shape(&[Member("invoice"), Member("code")]),
        Masked,
        Scalar(&[Member("invoice"), Member("lines"), Index(0), Member("net")]),
        Scalar(&[Member("invoice"), Member("lines"), Index(0), Member("memo")]),
        Shape(&[Member("invoice"), Member("void")]),
        Shape(&[Member("invoice"), Index(0)]),
        Scalar(&[Member("invoice"), Member("lines")]),
        Scalar(&[Member("invoice")]),
        Scalar(&[Member("flag")]),
        Scalar(&[Member("comment")]),
    ];
    let model = preview(
        request(&approved, pin, &input, &control),
        &columns,
        allow_source,
        allow_preview,
    )
    .unwrap();
    assert!(model.matches_origin(&pin, &id("parseInvoice"), &id("invoiceData")));
    assert!(!model.matches_origin(&pin, &id("otherNode"), &id("invoiceData")));
    assert!(!model.matches_origin(&[0; 32], &id("parseInvoice"), &id("invoiceData")));
    let [CellValue::Shape(ValueShape::Text), CellValue::Masked, CellValue::Number(decimal), CellValue::Null, CellValue::Missing(1), CellValue::WrongContainer(1), CellValue::Shape(ValueShape::Array), CellValue::Shape(ValueShape::Object), CellValue::Boolean(true), CellValue::Text(comment)] =
        model.cells()
    else {
        panic!("incorrect preview cell inventory");
    };
    assert_eq!(decimal, "9007199254740993.0100");
    assert_eq!(comment, "Đã đối chiếu\n");
    assert_eq!(std::fs::read(&path).unwrap(), approved);
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("read-only");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
}

#[test]
fn hidden_payload_changes_do_not_change_visible_rows_or_private_origin_match() {
    let pin = Sha256::digest(WIRE).into();
    let control = StopSignal::default().control();
    let columns = [Masked, Scalar(&[Member("public")]), Masked, Masked];
    let mut prior: Option<lensweft_runtime::portable_text::json_projection::Preview> = None;
    for json in [
        r#"{"private":{"comment":"not disclosed"},"public":true}"#,
        r#"{"private":[false,null,[],{"alternate":19.20}],"public":true}"#,
        r#"{"public":true}"#,
    ] {
        let input = host(json);
        let model = preview(
            request(WIRE, pin, &input, &control),
            &columns,
            allow_source,
            allow_preview,
        )
        .unwrap();
        assert!(matches!(
            model.cells(),
            [
                CellValue::Masked,
                CellValue::Boolean(true),
                CellValue::Masked,
                CellValue::Masked
            ]
        ));
        assert!(model.matches_origin(&pin, &id("parseInvoice"), &id("invoiceData")));
        if let Some(prior) = &prior {
            assert!(model.cells() == prior.cells());
        }
        prior = Some(model);
    }
}

#[test]
fn source_authority_never_admits_an_unapproved_plan_or_shape_escalation() {
    let pin = Sha256::digest(WIRE).into();
    let control = StopSignal::default().control();
    let input = host(INPUT);
    let req = || request(WIRE, pin, &input, &control);
    let check_preview = |actual: &[u8; 32], columns: &[PreviewColumn<'_>]| {
        if actual == &pin && matches!(columns, [Masked, Shape([Member("comment")])]) {
            Ok(())
        } else {
            Err("private disclosure policy reason")
        }
    };
    let approved = [Masked, Shape(&[Member("comment")])];
    assert!(preview(req(), &approved, allow_source, check_preview).is_ok());
    for columns in [
        [Masked, Scalar(&[Member("comment")])],
        [Masked, Shape(&[Member("private")])],
    ] {
        let refusal = preview(req(), &columns, allow_source, check_preview)
            .err()
            .unwrap();
        assert_eq!(
            refusal,
            Error::Access(PreviewAccess::Disclosure(
                "private disclosure policy reason"
            ))
        );
        assert_eq!(format!("{refusal:?}"), "Access");
    }
    let refusal = preview(
        req(),
        &approved,
        || Err("private source policy reason"),
        |_, _| -> Result<(), ()> { panic!("source refused before disclosure check") },
    )
    .err()
    .unwrap();
    assert_eq!(
        refusal,
        Error::Access(PreviewAccess::Source("private source policy reason"))
    );
    assert_eq!(format!("{refusal:?}"), "Access");
}

#[test]
fn preview_is_discarded_when_disclosure_is_revoked_at_final_return() {
    let pin = Sha256::digest(WIRE).into();
    let control = StopSignal::default().control();
    let input = host(INPUT);
    let columns = [Scalar(&[Member("comment")]), Masked];
    let calls = Cell::new(0);
    let req = || request(WIRE, pin, &input, &control);
    let model = preview(req(), &columns, allow_source, |_, _| {
        calls.set(calls.get() + 1);
        Ok::<_, ()>(())
    })
    .unwrap();
    assert!(matches!(
        model.cells(),
        [CellValue::Text(_), CellValue::Masked]
    ));
    let final_check = calls.replace(0);
    assert!(final_check > 2);
    let denied = preview(req(), &columns, allow_source, |_, _| {
        calls.set(calls.get() + 1);
        if calls.get() == final_check {
            Err("private revoked disclosure")
        } else {
            Ok(())
        }
    })
    .err()
    .unwrap();
    assert_eq!(calls.get(), final_check);
    assert_eq!(
        denied,
        Error::Access(PreviewAccess::Disclosure("private revoked disclosure"))
    );
}

#[test]
fn byte_budget_omits_only_whole_scalars_instead_of_truncating_or_casting() {
    let pin = Sha256::digest(WIRE).into();
    let control = StopSignal::default().control();
    let columns = [
        Scalar(&[Member("value")]),
        Scalar(&[Member("value")]),
        Scalar(&[Member("ok")]),
    ];
    let text = "đ🌊".repeat(MAX_PREVIEW_SCALAR_BYTES / 8);
    let number = "7".repeat(MAX_PREVIEW_SCALAR_BYTES * 3 / 4);
    for (raw, expected, kind) in [
        (
            format!(r#"{{"value":"{text}","ok":true}}"#),
            text,
            ValueShape::Text,
        ),
        (
            format!(r#"{{"value":{number},"ok":true}}"#),
            number,
            ValueShape::Number,
        ),
    ] {
        let input = host(&raw);
        let model = preview(
            request(WIRE, pin, &input, &control),
            &columns,
            allow_source,
            allow_preview,
        )
        .unwrap();
        let [first, CellValue::Omitted(omitted), CellValue::Boolean(true)] = model.cells() else {
            panic!("missing explicit omission");
        };
        assert!(*omitted == kind);
        match first {
            CellValue::Text(actual) if kind == ValueShape::Text => assert_eq!(actual, &expected),
            CellValue::Number(actual) if kind == ValueShape::Number => {
                assert_eq!(actual, &expected)
            }
            _ => panic!("unexpected scalar type"),
        }
    }
}

#[test]
fn no_observable_field_count_failure_never_calls_source_or_disclosure() {
    let pin = Sha256::digest(WIRE).into();
    let control = StopSignal::default().control();
    let malformed = host("not JSON");
    let many: Vec<_> = (0..=MAX_PROJECTION_FIELDS).map(|_| Masked).collect();
    for columns in [&[][..], &[Masked, Masked][..], &many[..]] {
        let failure = preview(
            request(WIRE, pin, &malformed, &control),
            columns,
            || -> Result<(), ()> { panic!("empty, all-masked or over-count plan") },
            |_, _| -> Result<(), ()> { panic!("invalid plan cannot need disclosure") },
        )
        .err()
        .unwrap();
        assert_eq!(failure, Error::Plan(PlanError::FieldCount));
    }
}
