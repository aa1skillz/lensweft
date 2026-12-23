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

// ---------------------------------------------------------------------------
// Integrator additions: per-field masking, duplicate keys, Unicode, large
// numbers and explicit limits. All fixtures are synthetic.
// ---------------------------------------------------------------------------

use lensweft_editor::workflow::{
    selection::{Field, Segment, MAX_PROJECTION_SEGMENTS},
    JsonValue, MAX_JSON_DEPTH,
};
use lensweft_runtime::portable_text::{json_projection::Preview, Error as ParseError};

fn pin() -> [u8; 32] {
    Sha256::digest(WIRE).into()
}

fn run(json: &str, columns: &[PreviewColumn<'_>]) -> Result<Preview, Error<PreviewAccess<(), ()>>> {
    let input = host(json);
    let control = StopSignal::default().control();
    preview(
        request(WIRE, pin(), &input, &control),
        columns,
        allow_source,
        allow_preview,
    )
}

/// Test-local rendering. The production cell type deliberately has no Debug,
/// Display or serialization, so tests spell out every variant themselves.
fn render(cells: &[CellValue]) -> String {
    cells
        .iter()
        .map(|cell| match cell {
            CellValue::Masked => "masked".to_owned(),
            CellValue::Null => "null".to_owned(),
            CellValue::Missing(i) => format!("missing@{i}"),
            CellValue::WrongContainer(i) => format!("wrong@{i}"),
            CellValue::Shape(shape) => format!("shape:{}", shape_name(*shape)),
            CellValue::Text(text) => format!("text:{text}"),
            CellValue::Number(number) => format!("number:{number}"),
            CellValue::Boolean(value) => format!("bool:{value}"),
            CellValue::Omitted(shape) => format!("omitted:{}", shape_name(*shape)),
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn shape_name(shape: ValueShape) -> &'static str {
    match shape {
        ValueShape::Text => "text",
        ValueShape::Number => "number",
        ValueShape::Boolean => "boolean",
        ValueShape::Array => "array",
        ValueShape::Object => "object",
    }
}

/// Fields of a synthetic record, each with a distinctive sentinel that must
/// never appear anywhere once that field is masked.
const FIELDS: [(&str, &str, &str); 6] = [
    (
        "customer",
        r#""SENTINEL-customer-Nguyễn""#,
        "SENTINEL-customer",
    ),
    ("account", "4111222233334444555", "4111222233334444555"),
    ("vip", "false", "false"),
    (
        "address",
        r#"{"street":"SENTINEL-street"}"#,
        "SENTINEL-street",
    ),
    ("tags", r#"["SENTINEL-tag",7]"#, "SENTINEL-tag"),
    ("note", "null", "null"),
];

fn record(replace: Option<(usize, Option<&str>)>) -> String {
    let members: Vec<String> = FIELDS
        .iter()
        .enumerate()
        .filter_map(|(i, (name, value, _))| match replace {
            Some((target, None)) if target == i => None,
            Some((target, Some(other))) if target == i => Some(format!(r#""{name}":{other}"#)),
            _ => Some(format!(r#""{name}":{value}"#)),
        })
        .collect();
    format!("{{{}}}", members.join(","))
}

#[test]
fn each_field_masked_in_turn_is_absent_from_cells_and_independent_of_its_value() {
    let paths: Vec<[Segment<'static>; 1]> =
        FIELDS.iter().map(|(name, ..)| [Member(name)]).collect();
    let big_hidden = format!(r#""{}""#, "ẞ".repeat(2000));
    for (masked, (_, _, sentinel)) in FIELDS.iter().enumerate() {
        let columns: Vec<PreviewColumn<'_>> = paths
            .iter()
            .enumerate()
            .map(|(i, path)| {
                if i == masked {
                    Masked
                } else {
                    Scalar(&path[..])
                }
            })
            .collect();
        let baseline = run(&record(None), &columns).unwrap();
        assert!(baseline.cells()[masked] == CellValue::Masked);
        let shown = render(baseline.cells());
        if !matches!(*sentinel, "false" | "null") {
            assert!(!shown.contains(sentinel), "field {masked} leaked: {shown}");
        }
        // Every other field is visible with its exact value.
        for (i, (_, _, visible)) in FIELDS.iter().enumerate() {
            if i != masked && matches!(i, 0 | 1) {
                assert!(shown.contains(visible), "field {i} hidden: {shown}");
            }
        }
        // Changing, retyping, nulling, enlarging or removing the masked field
        // changes neither the cells nor the scalar budget seen by other cells.
        for other in [
            Some(r#""different""#),
            Some("123456789012345678901234567890"),
            Some(r#"{"deep":[[{"x":true}]]}"#),
            Some("null"),
            Some(big_hidden.as_str()),
            None,
        ] {
            let changed = run(&record(Some((masked, other))), &columns).unwrap();
            assert!(
                changed.cells() == baseline.cells(),
                "masked field {masked} influenced visible cells"
            );
        }
    }
}

#[test]
fn refusal_reasons_carrying_field_data_never_reach_debug_output() {
    let control = StopSignal::default().control();
    let json = record(None);
    let input = host(&json);
    for (name, _, sentinel) in FIELDS {
        let path = [Member(name)];
        let columns = [Scalar(&path[..]), Masked];
        let source = preview(
            request(WIRE, pin(), &input, &control),
            &columns,
            || Err(format!("source denied {name} {sentinel}")),
            allow_preview,
        )
        .err()
        .unwrap();
        let disclosure = preview(
            request(WIRE, pin(), &input, &control),
            &columns,
            allow_source,
            |_, _| Err(format!("disclosure denied {name} {sentinel}")),
        )
        .err()
        .unwrap();
        for refusal in [format!("{source:?}"), format!("{disclosure:?}")] {
            assert_eq!(refusal, "Access");
        }
        assert!(matches!(
            disclosure,
            Error::Access(PreviewAccess::Disclosure(reason)) if reason.contains(sentinel)
        ));
    }
}

#[test]
fn diagnostics_name_segment_ordinals_never_secret_member_names() {
    let secret_key = "SENTINEL-key-ẞ🧾";
    let json = format!(r#"{{"{secret_key}":{{"v":1}},"public":{{"v":2}}}}"#);
    let absent = [Member("public"), Member(secret_key)];
    let through_scalar = [Member("public"), Member("v"), Member(secret_key)];
    let model = run(&json, &[Masked, Scalar(&absent), Scalar(&through_scalar)]).unwrap();
    let shown = render(model.cells());
    assert_eq!(shown, "masked|missing@1|wrong@2");
    assert!(!shown.contains(secret_key));

    let long = "ẞ".repeat(JsonValue::MAX_BYTES / 3 + 1);
    let oversized = [Member(&long), Member(secret_key)];
    let refusal = run(&json, &[Scalar(&oversized)]).err().unwrap();
    assert_eq!(refusal, Error::Plan(PlanError::AggregateSize));
    let debug = format!("{refusal:?}");
    assert_eq!(debug, "Plan(AggregateSize)");
    assert!(!debug.contains(secret_key));
}

#[test]
fn missing_null_and_wrong_type_are_distinct_outcomes() {
    let json = r#"{"n":null,"t":"x","o":{},"a":[1],"z":0}"#;
    let cases: [&[Segment<'_>]; 9] = [
        &[Member("n")],
        &[Member("absent")],
        &[Member("n"), Member("child")],
        &[Member("t"), Member("child")],
        &[Member("o"), Index(0)],
        &[Member("a"), Member("0")],
        &[Member("a"), Index(5)],
        &[Member("z")],
        &[Member("t")],
    ];
    let columns: Vec<_> = cases.iter().map(|path| Scalar(path)).collect();
    let model = run(json, &columns).unwrap();
    assert_eq!(
        render(model.cells()),
        "null|missing@0|wrong@1|wrong@1|wrong@1|wrong@1|missing@1|number:0|text:x"
    );
    // A present null and a present scalar are never reported as missing.
    let shapes: Vec<_> = cases.iter().map(|path| Shape(path)).collect();
    let model = run(json, &shapes).unwrap();
    assert_eq!(
        render(model.cells()),
        "null|missing@0|wrong@1|wrong@1|wrong@1|wrong@1|missing@1|shape:number|shape:text"
    );
}

#[test]
fn duplicate_keys_refuse_the_whole_source_even_inside_masked_subtrees() {
    for json in [
        r#"{"a":1,"a":2}"#,
        r#"{"public":1,"private":{"k":"SENTINEL-1","k":"SENTINEL-2"}}"#,
        r#"{"public":1,"private":[{"k":1},{"k":2,"k":3}]}"#,
        r#"{"public":1,"a":1,"\u0061":2}"#,
        r#"{"public":1,"é":1,"\u00e9":2}"#,
        r#"{"public":1,"🧾":1,"\ud83e\uddfe":2}"#,
    ] {
        let refusal = run(json, &[Scalar(&[Member("public")]), Masked])
            .err()
            .unwrap();
        assert_eq!(refusal, Error::Source(ParseError::InvalidJson), "{json}");
        assert_eq!(format!("{refusal:?}"), "Source(InvalidJson)");
        assert!(JsonValue::parse(json).is_err());
    }
}

#[test]
fn unicode_keys_are_exact_code_points_without_normalization_or_case_folding() {
    // "é" precomposed (NFC) and "e" + combining acute (NFD) are distinct keys.
    let json = r#"{"\u00e9":"nfc","e\u0301":"nfd","Số tiền":"vi","🧾":"emoji","\ud83c\udf0a":"wave","É":"upper","":"empty"}"#;
    let model = run(
        json,
        &[
            Scalar(&[Member("é")]),
            Scalar(&[Member("e\u{301}")]),
            Scalar(&[Member("Số tiền")]),
            Scalar(&[Member("So tien")]),
            Scalar(&[Member("🧾")]),
            Scalar(&[Member("🌊")]),
            Scalar(&[Member("É")]),
            Scalar(&[Member("")]),
        ],
    )
    .unwrap();
    assert_eq!(
        render(model.cells()),
        "text:nfc|text:nfd|text:vi|missing@0|text:emoji|text:wave|text:upper|text:empty"
    );
    // Escaped text is returned decoded and complete; control characters stay data.
    let model = run(
        r#"{"v":"Đã\u0020đối chiếu\n\t\"quoted\"\u0000\ud83e\uddfe"}"#,
        &[Scalar(&[Member("v")])],
    )
    .unwrap();
    let [CellValue::Text(text)] = model.cells() else {
        panic!("text expected");
    };
    assert_eq!(text, "Đã đối chiếu\n\t\"quoted\"\u{0}🧾");
    // A lone surrogate is not valid Unicode text and refuses the whole source.
    for json in [r#"{"v":"\ud800"}"#, r#"{"\udfff":1,"v":2}"#] {
        assert_eq!(
            run(json, &[Scalar(&[Member("v")])]).err().unwrap(),
            Error::Source(ParseError::InvalidJson)
        );
    }
}

#[test]
fn scalar_budget_counts_utf8_bytes_and_includes_the_exact_boundary() {
    let half = "đ".repeat(MAX_PREVIEW_SCALAR_BYTES / 4); // 2 bytes per char
    assert_eq!(half.len() * 2, MAX_PREVIEW_SCALAR_BYTES);
    let path = [Member("v")];
    let three = [Scalar(&path[..]), Scalar(&path[..]), Scalar(&path[..])];
    let model = run(&format!(r#"{{"v":"{half}"}}"#), &three).unwrap();
    let [CellValue::Text(a), CellValue::Text(b), CellValue::Omitted(ValueShape::Text)] =
        model.cells()
    else {
        panic!("exact budget boundary must be included");
    };
    assert_eq!((a.len(), b.len()), (half.len(), half.len()));
    let over = format!("{half}a");
    let model = run(&format!(r#"{{"v":"{over}"}}"#), &three).unwrap();
    assert_eq!(
        render(model.cells()).split('|').skip(1).collect::<Vec<_>>(),
        ["omitted:text", "omitted:text"]
    );
    // Shapes and masks never spend the scalar budget.
    let shaped = [
        Shape(&path[..]),
        Masked,
        Scalar(&path[..]),
        Scalar(&path[..]),
    ];
    let model = run(&format!(r#"{{"v":"{half}"}}"#), &shaped).unwrap();
    assert!(matches!(
        model.cells(),
        [
            CellValue::Shape(ValueShape::Text),
            CellValue::Masked,
            CellValue::Text(_),
            CellValue::Text(_)
        ]
    ));
}

#[test]
fn large_and_unusual_numbers_keep_their_exact_token_without_float_conversion() {
    // Digits are always kept exactly. The existing duplicate-aware parser on
    // main canonicalizes only the exponent marker (lower-case `e`, explicit
    // sign); no value is ever converted through f64.
    let numbers = [
        (
            "123456789012345678901234567890123456789012345678901234567890",
            None,
        ),
        ("-340282366920938463463374607431768211457", None),
        ("9007199254740993", None),
        ("-9007199254740993", None),
        ("18446744073709551616", None),
        ("0.1000000000000000055511151231257827", None),
        ("1e400", Some("1e+400")),
        ("-1E-400", Some("-1e-400")),
        ("1.7976931348623157e309", Some("1.7976931348623157e+309")),
        ("1E+2", Some("1e+2")),
        ("-0", None),
        ("-0.0", None),
        ("0.10000", None),
    ];
    let json = format!(
        "{{{}}}",
        numbers
            .iter()
            .enumerate()
            .map(|(i, (n, _))| format!(r#""n{i}":{n}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let names: Vec<String> = (0..numbers.len()).map(|i| format!("n{i}")).collect();
    let paths: Vec<[Segment<'_>; 1]> = names.iter().map(|n| [Member(n)]).collect();
    let scalars: Vec<_> = paths.iter().map(|p| Scalar(&p[..])).collect();
    let model = run(&json, &scalars).unwrap();
    for (cell, (written, canonical)) in model.cells().iter().zip(numbers) {
        let CellValue::Number(actual) = cell else {
            panic!("number expected for {written}");
        };
        assert_eq!(actual, canonical.unwrap_or(written));
    }
    let shapes: Vec<_> = paths.iter().map(|p| Shape(&p[..])).collect();
    let model = run(&json, &shapes).unwrap();
    assert!(model
        .cells()
        .iter()
        .all(|cell| *cell == CellValue::Shape(ValueShape::Number)));
    // A number never acts as a container or an index.
    let model = run(
        r#"{"n":12345678901234567890,"a":[10,20]}"#,
        &[
            Scalar(&[Member("n"), Index(0)]),
            Scalar(&[Member("a"), Member("1")]),
            Scalar(&[Member("a"), Index(1)]),
        ],
    )
    .unwrap();
    assert_eq!(render(model.cells()), "wrong@1|wrong@1|number:20");
}

#[test]
fn size_depth_and_count_limits_refuse_before_any_cell_is_built() {
    let control = StopSignal::default().control();
    // Source document bounds.
    let too_large = format!(r#"{{"v":"{}"}}"#, "x".repeat(JsonValue::MAX_BYTES));
    let too_deep = format!(
        r#"{{"v":1,"d":{}0{}}}"#,
        "[".repeat(MAX_JSON_DEPTH),
        "]".repeat(MAX_JSON_DEPTH)
    );
    let at_depth = format!(
        "{}0{}",
        "[".repeat(MAX_JSON_DEPTH),
        "]".repeat(MAX_JSON_DEPTH)
    );
    let path = [Member("v")];
    assert_eq!(
        run(&too_large, &[Scalar(&path)]).err().unwrap(),
        Error::Source(ParseError::TooLarge)
    );
    assert_eq!(
        run(&too_deep, &[Scalar(&path)]).err().unwrap(),
        Error::Source(ParseError::JsonTooDeep)
    );
    let deepest = [Index(0); MAX_JSON_DEPTH];
    let model = run(&at_depth, &[Scalar(&deepest)]).unwrap();
    assert_eq!(render(model.cells()), "number:0");

    // Plan bounds: path depth, total segments, member name bytes, field count.
    let too_long = [Index(0); MAX_JSON_DEPTH + 1];
    assert_eq!(
        run(&at_depth, &[Scalar(&too_long)]).err().unwrap(),
        Error::Plan(PlanError::PathDepth)
    );
    let per_path = MAX_PROJECTION_SEGMENTS / 3 + 1;
    let segments = vec![Index(0); per_path];
    assert!(per_path <= MAX_JSON_DEPTH);
    assert_eq!(
        run(
            &at_depth,
            &[
                Scalar(&segments),
                Masked,
                Shape(&segments),
                Scalar(&segments)
            ]
        )
        .err()
        .unwrap(),
        Error::Plan(PlanError::AggregateSize)
    );
    let name = "k".repeat(JsonValue::MAX_BYTES / 2 + 1);
    let named = [Member(&name)];
    assert_eq!(
        run("{}", &[Scalar(&named), Masked, Shape(&named)])
            .err()
            .unwrap(),
        Error::Plan(PlanError::AggregateSize)
    );
    let mut full: Vec<_> = (1..MAX_PROJECTION_FIELDS).map(|_| Masked).collect();
    full.push(Scalar(&path));
    assert_eq!(
        run(r#"{"v":true}"#, &full).unwrap().cells().len(),
        MAX_PROJECTION_FIELDS
    );
    full.push(Masked);
    assert_eq!(
        run(r#"{"v":true}"#, &full).err().unwrap(),
        Error::Plan(PlanError::FieldCount)
    );
    // Over-limit text bindings are refused by the pinned binding check.
    let input = host(&format!("\"{}\"", "y".repeat(JsonValue::MAX_BYTES)));
    let refusal = preview(
        request(WIRE, pin(), &input, &control),
        &[Scalar(&path)],
        allow_source,
        allow_preview,
    )
    .err()
    .unwrap();
    assert_eq!(refusal, Error::Source(ParseError::TooLarge));
}

/// Autoref-based probe: resolves to `true` only when the type implements Debug.
macro_rules! implements_debug {
    ($ty:ty) => {{
        struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
        #[allow(dead_code)]
        trait ViaDebug {
            fn debug(&self) -> bool {
                true
            }
        }
        impl<T: ?Sized + std::fmt::Debug> ViaDebug for &Probe<T> {}
        #[allow(dead_code)]
        trait ViaPlain {
            fn debug(&self) -> bool {
                false
            }
        }
        impl<T: ?Sized> ViaPlain for Probe<T> {}
        (&&Probe::<$ty>(std::marker::PhantomData)).debug()
    }};
}

#[test]
fn types_that_can_hold_values_or_paths_have_no_debug_formatting() {
    assert!(!implements_debug!(Preview));
    assert!(!implements_debug!(CellValue));
    assert!(!implements_debug!(PreviewColumn<'static>));
    assert!(!implements_debug!(Field<'static>));
    assert!(!implements_debug!(Segment<'static>));
    assert!(!implements_debug!(JsonValue));
    // Positive controls: closed diagnostics without data do format.
    assert!(implements_debug!(PlanError));
    assert!(implements_debug!(Error<PreviewAccess<String, String>>));
    assert!(implements_debug!(String));
}

#[test]
fn preview_sources_contain_no_logging_or_printing() {
    for (name, source) in [
        (
            "selection.rs",
            include_str!("../../lensweft-editor/src/workflow/selection.rs"),
        ),
        (
            "json_projection.rs",
            include_str!("../src/portable_text/json_projection.rs"),
        ),
    ] {
        for forbidden in [
            "println!",
            "eprintln!",
            "print!(",
            "eprint!(",
            "dbg!",
            "log::",
            "tracing::",
            "info!(",
            "warn!(",
            "debug!(",
            "trace!(",
            "error!(",
            "write!(",
            "writeln!(",
            "std::io",
            "std::fs",
            "std::env",
        ] {
            assert!(!source.contains(forbidden), "{name} uses {forbidden}");
        }
    }
}
