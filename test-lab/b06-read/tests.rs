use super::*;
use lensweft_wait::{StopSignal, WaitError};
use serde_json::{json, Value};
use std::time::Duration;

const READS: [&str; 2] = ["file.checksum", "file.read_text"];

fn workflow(action: &str) -> Value {
    let mut inputs = json!({"path":{"kind":"literal","value":{"type":"FilePath","value":PATH}}});
    let output = if action == "file.read_text" {
        inputs["encoding"] = json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
        "text"
    } else {
        "sha256"
    };
    json!({
        "schema_version":1,"workflow_id":"demo","name":"B06","revision":7,
        "variables":[{"id":"result","name":"Result","type":"Text","scope":"output"},
                     {"id":"src","name":"Source","type":"FilePath","scope":"input"}],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[{"id":"read","kind":"action","action":action,"version":1,
                 "inputs":inputs,"outputs":{(output):"result"}}]
    })
}

fn wire(doc: &Value) -> Vec<u8> {
    serde_json::to_vec(doc).unwrap()
}

fn source(bytes: &[u8]) -> Source<'_> {
    Source {
        identity: 17,
        bytes,
    }
}

fn fixture<'a>(doc: &Value, bytes: &'a [u8]) -> Fixture<'a> {
    let pinned = source(bytes);
    Fixture {
        pinned,
        verified_local: true,
        profile: "fixture",
        input: None,
        bound: None,
        allowed: Some(Grant {
            revision_hash: Sha256::digest(wire(doc)).into(),
            profile: "fixture",
            capability: "file.read",
            scope: PATH,
            resource_digest: pinned.digest(),
        }),
    }
}

fn budget() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn run(f: &mut Fixture<'_>, doc: &Value, observed: Source<'_>) -> Result<(), Refusal> {
    let before = f.bound.clone();
    let control = StopSignal::default().control();
    let result = f
        .prepare(&wire(doc), observed, budget(), &control)
        .and_then(Prepared::bind);
    if result.is_err() {
        assert_eq!(f.bound, before);
    }
    result
}

#[test]
fn python_oracle_and_single_assignment() {
    let cases: Vec<(Vec<u8>, String, Option<String>)> =
        serde_json::from_str(&std::env::var("B06_CASES").unwrap()).unwrap();
    assert_eq!(cases.len(), 7);
    for (bytes, hash, text) in cases {
        let original = bytes.clone();
        for (action, expected) in [("file.checksum", Some(hash)), ("file.read_text", text)] {
            let doc = workflow(action);
            let mut f = fixture(&doc, &original);
            let result = run(&mut f, &doc, source(&bytes));
            if let Some(value) = expected {
                result.unwrap();
                let (node, dest, actual) = f.bound.as_ref().unwrap();
                assert_eq!(
                    (node.as_str(), dest.as_str(), actual),
                    ("read", "result", &value)
                );
                assert_eq!(run(&mut f, &doc, source(&bytes)), Err(Refusal::Full));
            } else {
                assert_eq!(result, Err(Refusal::InvalidInput));
            }
            assert_eq!(bytes, original);
        }
    }
}

#[test]
fn exact_path_and_typed_input_only() {
    for action in READS {
        let mut doc = workflow(action);
        doc["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"src"});
        let mut f = fixture(&doc, b"abc");
        let observed = f.pinned;
        for (name, value, error) in [
            ("other", Input::FilePath(PATH.into()), Refusal::InvalidInput),
            ("src", Input::Text(PATH.into()), Refusal::InvalidInput),
            (
                "src",
                Input::FilePath(r"C:\fixture\other.txt".into()),
                Refusal::Capability,
            ),
        ] {
            f.input = Some((Id::new(name).unwrap(), value));
            assert_eq!(run(&mut f, &doc, observed), Err(error));
        }
        f.input = Some((Id::new("src").unwrap(), Input::FilePath(PATH.into())));
        run(&mut f, &doc, observed).unwrap();
    }
}

#[test]
fn encoding_is_explicit_literal_utf8_only() {
    for encoding in [None, Some(""), Some("UTF-8"), Some("utf-16")] {
        let mut doc = workflow("file.read_text");
        let inputs = &mut doc["body"][0]["inputs"];
        if let Some(s) = encoding {
            inputs["encoding"]["value"]["value"] = json!(s);
        } else {
            inputs.as_object_mut().unwrap().remove("encoding");
        }
        assert_eq!(
            run(&mut fixture(&doc, b""), &doc, source(b"")),
            Err(Refusal::Unsupported)
        );
    }
}

#[test]
fn deny_missing_mismatched_or_stale_grants() {
    for action in READS {
        let mut doc = workflow(action);
        let mut f = fixture(&doc, b"abc");
        let key = f.allowed.unwrap();
        let observed = f.pinned;
        for grant in [
            None,
            Some(Grant {
                revision_hash: [0; 32],
                ..key
            }),
            Some(Grant {
                profile: "other",
                ..key
            }),
            Some(Grant {
                capability: "file.write",
                ..key
            }),
            Some(Grant {
                scope: "other",
                ..key
            }),
            Some(Grant {
                resource_digest: [0; 32],
                ..key
            }),
        ] {
            f.allowed = grant;
            assert_eq!(run(&mut f, &doc, observed), Err(Refusal::Capability));
        }
        f.allowed = Some(key);
        f.verified_local = false;
        assert_eq!(run(&mut f, &doc, observed), Err(Refusal::Capability));
        f.verified_local = true;
        doc["revision"] = json!(8);
        assert_eq!(run(&mut f, &doc, observed), Err(Refusal::Capability));
        doc["revision"] = json!(7);
        doc["body"][0]["id"] = json!("changed");
        assert_eq!(run(&mut f, &doc, observed), Err(Refusal::Capability));
    }
}

#[test]
fn short_extra_changed_replaced_and_oversize_sources_never_bind() {
    for action in READS {
        let doc = workflow(action);
        let mut f = fixture(&doc, b"abc");
        for observed in [
            source(b"ab"),
            source(b"abcd"),
            source(b"abd"),
            Source {
                identity: 18,
                ..f.pinned
            },
        ] {
            assert_eq!(run(&mut f, &doc, observed), Err(Refusal::Capability));
        }
        let large = &[0; LIMIT + 1];
        assert_eq!(run(&mut f, &doc, source(large)), Err(Refusal::InvalidInput));
        assert_eq!(
            run(&mut fixture(&doc, large), &doc, source(large)),
            Err(Refusal::InvalidInput)
        );
        f.pinned = source(b"new");
        assert_eq!(run(&mut f, &doc, source(b"new")), Err(Refusal::Capability));
    }
}

#[test]
fn stop_and_expiry_before_admission_and_final_binding() {
    for action in READS {
        let doc = workflow(action);
        let mut f = fixture(&doc, b"abc");
        let wire = wire(&doc);
        let observed = f.pinned;
        for error in [WaitError::Stopped, WaitError::TimedOut] {
            let stop = StopSignal::default();
            let control = stop.control();
            let deadline = if error == WaitError::Stopped {
                budget()
            } else {
                Deadline::after(Duration::from_millis(100)).unwrap()
            };
            let prepared = f.prepare(&wire, observed, deadline, &control).unwrap();
            if error == WaitError::Stopped {
                stop.stop();
            } else {
                std::thread::sleep(deadline.remaining());
            }
            assert_eq!(prepared.bind(), Err(Refusal::Wait(error)));
            assert_eq!(
                f.prepare(&wire, observed, deadline, &control).err(),
                Some(Refusal::Wait(error))
            );
            assert!(f.bound.is_none());
        }
    }
}

#[test]
fn no_action_version_or_shape_fallback() {
    let mut doc = workflow("file.read_text");
    doc["body"][0]["version"] = json!(2);
    assert_eq!(
        run(&mut fixture(&doc, b""), &doc, source(b"")),
        Err(Refusal::InvalidInput)
    );
    let mut doc = workflow("file.checksum");
    let mut second = doc["body"][0].clone();
    second["id"] = json!("another");
    doc["body"].as_array_mut().unwrap().push(second);
    assert_eq!(
        run(&mut fixture(&doc, b""), &doc, source(b"")),
        Err(Refusal::Unsupported)
    );
    let mut doc = workflow("file.read_text");
    doc["variables"][1]["type"] = json!("Text");
    doc["body"][0]["inputs"]["encoding"] = json!({"kind":"variable","id":"src"});
    assert_eq!(
        run(&mut fixture(&doc, b""), &doc, source(b"")),
        Err(Refusal::Unsupported)
    );
}
