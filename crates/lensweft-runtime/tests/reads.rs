#![cfg(any(target_os = "linux", windows))]

use lensweft_editor::{Id, Input};
use lensweft_runtime::*;
use lensweft_wait::{Deadline, StopSignal, WaitError};
use serde_json::json;
#[cfg(target_os = "linux")]
use std::fs::File;
use std::{fs, time::Duration};

mod support;
use support::Fixture;

fn refused(request: ReadRequest<'_>) -> ReadError {
    let mut slot = None;
    let error = execute_text(request, &mut slot).unwrap_err();
    assert!(slot.is_none());
    error
}

#[test]
fn text_and_streamed_checksum_match_independent_vectors() {
    // Generated with Python hashlib.sha256. BOM, CRLF and Unicode are data.
    for (bytes, hex) in [
        (
            &b""[..],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"\xff",
            "a8100ae6aa1940d0b663bb31cd466142ebbdbd5187131b92d93818987832eb89",
        ),
        (
            &[b'x'; 4096],
            "a2e659dacb4691e887ac0139f8893d04764ee197d70fb73d3190d56113d18e3e",
        ),
        (
            "\u{feff}Đơn 📑\r\n".as_bytes(),
            "4461285776f02813549bef88d19b5a3233a556c5f30e07630a14122cb9630426",
        ),
    ] {
        let f = Fixture::new(bytes);
        for (action, expected) in [
            ("file.checksum", Some(hex)),
            ("file.read_text", std::str::from_utf8(bytes).ok()),
        ] {
            let wire = f.wire(action);
            let grant = f.grant(&wire);
            let Some(expected) = expected else {
                assert_eq!(refused(f.request(&wire, &grant)), ReadError::InvalidUtf8);
                continue;
            };
            let mut slot = None;
            execute_text(f.request(&wire, &grant), &mut slot).unwrap();
            assert_eq!(
                execute_text(f.request(&wire, &grant), &mut slot),
                Err(ReadError::Occupied)
            );
            let bound = slot.unwrap();
            assert_eq!(
                (
                    bound.node_id.as_str(),
                    bound.destination.as_str(),
                    bound.value.as_str()
                ),
                ("read", "result", expected)
            );
            assert_eq!(fs::read(&f.path).unwrap(), bytes);
        }
    }
}

#[test]
fn all_grant_dimensions_and_exact_wire_are_required() {
    let f = Fixture::new(b"abc");
    let wire = f.wire("file.checksum");
    for key in [
        GrantKey {
            capability: "file.write".into(),
            ..f.key(&wire)
        },
        GrantKey {
            profile_id: " ".into(),
            ..f.key(&wire)
        },
        GrantKey {
            scope: "elsewhere".into(),
            ..f.key(&wire)
        },
        GrantKey {
            resource_digest: [0; 32],
            ..f.key(&wire)
        },
    ] {
        assert!(matches!(
            ReadGrant::from_authority(key, f.pin()),
            Err(ReadError::Denied)
        ));
    }
    let grant = f.grant(&wire);
    assert_eq!(
        refused(ReadRequest {
            grant: None,
            ..f.request(&wire, &grant)
        }),
        ReadError::Denied
    );
    assert_eq!(
        refused(ReadRequest {
            profile_id: "different",
            ..f.request(&wire, &grant)
        }),
        ReadError::Denied
    );
    for (pointer, value) in [("/revision", json!(8)), ("/body/0/id", json!("redirect"))] {
        let mut doc = f.doc("file.checksum");
        *doc.pointer_mut(pointer).unwrap() = value;
        let changed = serde_json::to_vec(&doc).unwrap();
        assert_eq!(refused(f.request(&changed, &grant)), ReadError::Denied);
    }
    grant.revoke();
    assert_eq!(refused(f.request(&wire, &grant)), ReadError::Denied);
}

#[test]
fn typed_input_is_resolved_by_id_and_bound_to_exact_scope() {
    let f = Fixture::new(b"abc");
    let mut doc = f.doc("file.read_text");
    doc["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"src"});
    let wire = serde_json::to_vec(&doc).unwrap();
    let grant = f.grant(&wire);
    let id = Id::new("src").unwrap();
    let value = Input::FilePath(f.scope.clone());
    let request = |id, value| ReadRequest {
        path_input: Some((id, value)),
        ..f.request(&wire, &grant)
    };
    assert_eq!(refused(f.request(&wire, &grant)), ReadError::InvalidBinding);
    let other = Id::new("other").unwrap();
    let wrong = Input::Text(f.scope.clone());
    let rebound = Input::FilePath("elsewhere".into());
    assert_eq!(refused(request(&other, &value)), ReadError::InvalidBinding);
    assert_eq!(refused(request(&id, &wrong)), ReadError::InvalidBinding);
    assert_eq!(refused(request(&id, &rebound)), ReadError::Denied);
    let mut slot = None;
    execute_text(request(&id, &value), &mut slot).unwrap();
    assert_eq!(slot.unwrap().value, "abc");
}

#[test]
fn permit_never_enables_a_different_action_shape_or_codec() {
    let f = Fixture::new(b"abc");
    for (pointer, value) in [
        ("/body/0/version", json!(2)),
        ("/body/0/inputs/encoding/value/value", json!("utf-16")),
        ("/body/0/inputs/path/value/value", json!("../other")),
        (
            "/body/0/inputs",
            f.doc("file.checksum")["body"][0]["inputs"].clone(),
        ),
        ("/variables/0/scope", json!("input")),
    ] {
        let mut doc = f.doc("file.read_text");
        *doc.pointer_mut(pointer).unwrap() = value;
        let wire = serde_json::to_vec(&doc).unwrap();
        refused(f.request(&wire, &f.grant(&wire)));
    }
    let wire = f.wire("csv.read");
    assert_eq!(
        refused(f.request(&wire, &f.grant(&wire))),
        ReadError::Unsupported
    );
}

#[test]
fn only_verified_local_scope_and_bounded_complete_bytes() {
    let f = Fixture::new(b"abc");
    for name in [
        "relative",
        r"\\remote\data",
        r"C:\fixture\..\data",
        r"C:\data:stream",
    ] {
        assert!(PinnedFile::new(f.file(), name.into(), &f.bytes).is_err());
    }
    let other = Fixture::new(b"abc");
    assert!(PinnedFile::new(other.file(), f.scope.clone(), &f.bytes).is_err());
    assert!(matches!(
        PinnedFile::new(f.file(), f.scope.clone(), &[0; MAX_BYTES + 1]),
        Err(ReadError::TooLarge)
    ));
    let wire = f.wire("file.checksum");
    let grant = f.grant(&wire);
    for bytes in [&b"ab"[..], b"abcd", b"abd", &[0; MAX_BYTES + 1]] {
        fs::write(&f.path, bytes).unwrap();
        refused(f.request(&wire, &grant));
    }
    fs::write(&f.path, b"xyz").unwrap();
    // A matching length and fresh timestamps cannot substitute for content.
    assert_eq!(
        refused(f.request(&wire, &f.grant(&wire))),
        ReadError::Changed
    );
}

#[cfg(target_os = "linux")]
#[test]
fn reject_symlinked_parents_leaves_writable_handles_and_hardlinks() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new(b"x");
    let dir = f.path.parent().unwrap();
    let alias = dir.join("alias");
    symlink(&f.path, &alias).unwrap();
    let parent = dir.join("parent");
    symlink(dir, &parent).unwrap();
    for path in [alias, parent.join(f.path.file_name().unwrap())] {
        assert!(PinnedFile::new(f.file(), path.to_str().unwrap().into(), b"x").is_err());
    }
    let writable = File::options()
        .read(true)
        .write(true)
        .open(&f.path)
        .unwrap();
    assert!(PinnedFile::new(writable, f.scope.clone(), b"x").is_err());
    fs::hard_link(&f.path, dir.join("link")).unwrap();
    assert!(PinnedFile::new(f.file(), f.scope.clone(), b"x").is_err());
}

#[test]
fn csv_only_gets_verified_bytes_and_cannot_publish_after_failure() {
    let f = Fixture::new(b"id\n1");
    let mut slot = None;
    for action in ["file.read_text", "file.checksum", "csv.read"] {
        let wire = f.wire(action);
        let grant = f.grant(&wire);
        let result = execute_csv(f.request(&wire, &grant), &mut slot, |data, check| {
            assert_eq!(action, "csv.read");
            assert_eq!(data, b"id\n1");
            check()?;
            Err::<(), _>(ReadError::InvalidCsv)
        });
        assert_eq!(
            result,
            Err(if action == "csv.read" {
                ReadError::InvalidCsv
            } else {
                ReadError::Unsupported
            })
        );
        assert!(slot.is_none());
    }
    let wire = f.wire("csv.read");
    let grant = f.grant(&wire);
    execute_csv(f.request(&wire, &grant), &mut slot, |_, check| check()).unwrap();
    assert_eq!(slot.unwrap().destination.as_str(), "result");
}

#[test]
fn csv_rechecks_replacement_change_revocation_stop_and_deadline() {
    for fault in ["replace", "rewrite", "revoke", "stop", "cancel", "timeout"] {
        let f = Fixture::new(b"id\n1");
        let wire = f.wire("csv.read");
        let grant = f.grant(&wire);
        let stop = StopSignal::default();
        let control = stop.control();
        let mut request = f.request(&wire, &grant);
        request.control = &control;
        if fault == "timeout" {
            request.deadline = Deadline::after(Duration::from_millis(200)).unwrap();
        }
        let deadline = request.deadline;
        let mut slot = None;
        let mut called = false;
        let result = execute_csv(request, &mut slot, |bytes, check| {
            called = true;
            match fault {
                "replace" => {
                    fs::rename(&f.path, f.path.with_extension("old")).unwrap();
                    fs::write(&f.path, bytes).unwrap();
                }
                "rewrite" => fs::write(&f.path, b"id\n2").unwrap(),
                "revoke" => grant.revoke(),
                "stop" => stop.stop(),
                "cancel" => control.cancel(),
                _ => std::thread::sleep(deadline.remaining()),
            }
            if fault == "stop" {
                assert_eq!(check(), Err(ReadError::Wait(WaitError::Stopped)));
            }
            Ok("discard")
        });
        assert!(called && slot.is_none(), "{fault}");
        match fault {
            "revoke" => assert_eq!(result, Err(ReadError::Denied)),
            "stop" => assert_eq!(result, Err(ReadError::Wait(WaitError::Stopped))),
            "cancel" => assert_eq!(result, Err(ReadError::Wait(WaitError::Cancelled))),
            "timeout" => assert_eq!(result, Err(ReadError::Wait(WaitError::TimedOut))),
            _ => assert!(result.is_err()),
        }
    }
}

#[test]
fn csv_denial_precedes_parser_and_interruption_precedes_io() {
    let f = Fixture::new(b"id\n1");
    let mut doc = f.doc("csv.read");
    doc["body"][0]["inputs"]["delimiter"]["value"]["value"] = json!(";");
    let unsupported = serde_json::to_vec(&doc).unwrap();
    let wire = f.wire("csv.read");
    let grant = f.grant(&wire);
    let bad = f.grant(&unsupported);
    let mut slot: Option<Bound<()>> = None;
    for request in [
        f.request(&unsupported, &bad),
        ReadRequest {
            grant: None,
            ..f.request(&wire, &grant)
        },
        ReadRequest {
            profile_id: "wrong",
            ..f.request(&wire, &grant)
        },
    ] {
        assert!(execute_csv(request, &mut slot, |_, _| panic!("unauthorized parser")).is_err());
        assert!(slot.is_none());
    }
    let text = f.wire("file.read_text");
    let grant = f.grant(&text);
    fs::write(&f.path, b"changed").unwrap();
    f.control.cancel();
    assert_eq!(
        refused(f.request(&text, &grant)),
        ReadError::Wait(WaitError::Cancelled)
    );
}

#[test]
fn csv_read_v1_binds_the_verified_input_to_one_typed_destination() {
    let f = Fixture::new("\u{feff}id,note\r\n007,\"Đỗ, A\"\r\n007,".as_bytes());
    let mut doc = f.doc("csv.read");
    doc["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"src"});
    let wire = serde_json::to_vec(&doc).unwrap();
    let grant = f.grant(&wire);
    let input = Input::FilePath(f.scope.clone());
    let source = Id::new("src").unwrap();
    let mut slot = None;
    let request = || ReadRequest {
        path_input: Some((&source, &input)),
        ..f.request(&wire, &grant)
    };
    csv::execute(request(), &mut slot).unwrap();
    assert_eq!(csv::execute(request(), &mut slot), Err(ReadError::Occupied));
    let bound = slot.unwrap();
    assert_eq!(bound.node_id.as_str(), "read");
    assert_eq!(bound.destination.as_str(), "result");
    assert_eq!(
        bound.value.columns().map(|c| c.name).collect::<Vec<_>>(),
        ["id", "note"]
    );
    assert_eq!(bound.value.rows()[0].cells(), ["007", "Đỗ, A"]);
    assert_eq!(bound.value.rows()[1].cells(), ["007", ""]);
    assert_eq!(fs::read(&f.path).unwrap(), f.bytes);
}

#[test]
fn csv_refuses_unsupported_or_ambiguous_bindings_and_partial_results() {
    let f = Fixture::new(b"id\n1");
    for (pointer, value) in [
        (
            "/body/0/inputs/schema",
            json!({"kind":"literal","value":{"type":"JSON","value":{}}}),
        ),
        ("/body/0/inputs/delimiter/value/value", json!(";")),
        ("/body/0/inputs/encoding/value/value", json!("utf-16")),
        ("/variables/0/type", json!("Text")),
        ("/variables/0/scope", json!("input")),
        ("/variables/1/id", json!("result")),
    ] {
        let mut doc = f.doc("csv.read");
        if pointer.ends_with("/schema") {
            doc["body"][0]["inputs"]["schema"] = value;
        } else {
            *doc.pointer_mut(pointer).unwrap() = value;
        }
        let wire = serde_json::to_vec(&doc).unwrap();
        let mut slot = None;
        assert!(
            matches!(
                csv::execute(f.request(&wire, &f.grant(&wire)), &mut slot),
                Err(ReadError::InvalidBinding | ReadError::Unsupported)
            ),
            "{pointer}"
        );
        assert!(slot.is_none());
    }
    for (bytes, reason) in [
        (&b"id,id\n1,2"[..], ReadError::CsvColumnName { column: 2 }),
        (
            b"id\n1\n2,3",
            ReadError::CsvRow {
                line: 3,
                cells: 2,
                expected: 1,
            },
        ),
        (b"id\n1\n\"open", ReadError::InvalidCsv),
        (b"id\n1\n\xff", ReadError::InvalidUtf8),
    ] {
        let f = Fixture::new(bytes);
        let wire = f.wire("csv.read");
        let mut slot = None;
        assert_eq!(
            csv::execute(f.request(&wire, &f.grant(&wire)), &mut slot),
            Err(reason)
        );
        assert!(slot.is_none());
    }
}

#[test]
fn csv_host_requires_independent_display_approval_for_the_exact_live_read() {
    use csv::host::{prepare, DisplayApproval};
    let f = Fixture::new(b"id\n007");
    let wire = f.wire("csv.read");
    let grant = f.grant(&wire);
    let approve = |key| DisplayApproval::from_authority(key, &grant, &[true]);
    for field in ["revision", "profile", "capability", "scope", "snapshot"] {
        let mut key = f.key(&wire);
        match field {
            "revision" => key.revision_hash[0] ^= 1,
            "profile" => key.profile_id.push(' '),
            "capability" => key.capability = "file.write".into(),
            "scope" => key.scope.push(' '),
            _ => key.resource_digest[0] ^= 1,
        }
        assert!(matches!(approve(key), Err(ReadError::Denied)), "{field}");
    }
    let display = approve(f.key(&wire)).unwrap();
    let second = f.grant(&wire);
    let denied = |request, policy| {
        let result = prepare(request, policy, |_, _| -> Option<()> {
            panic!("unauthorized projection")
        });
        assert!(matches!(result, Err(ReadError::Denied)));
    };
    let request = || f.request(&wire, &grant);
    denied(request(), None);
    denied(
        ReadRequest {
            grant: None,
            ..request()
        },
        Some(&display),
    );
    denied(f.request(&wire, &second), Some(&display));
    denied(
        ReadRequest {
            profile_id: "other",
            ..request()
        },
        Some(&display),
    );
    denied(
        ReadRequest {
            workflow: b"other",
            ..request()
        },
        Some(&display),
    );
    display.revoke();
    denied(request(), Some(&display));
    let fresh = approve(f.key(&wire)).unwrap();
    grant.revoke();
    denied(request(), Some(&fresh));
    assert!(matches!(approve(f.key(&wire)), Err(ReadError::Denied)));
}

#[test]
fn csv_host_removes_denied_strings_before_projection_and_rechecks_before_release() {
    use csv::host::{prepare, DisplayApproval};
    let f = Fixture::new(b"hidden,id,other\na,007,b\nc,008,d");
    let wire = f.wire("csv.read");
    let grant = f.grant(&wire);
    let display = DisplayApproval::from_authority(f.key(&wire), &grant, &[false, true]).unwrap();
    let pending = prepare(f.request(&wire, &grant), Some(&display), |bound, mask| {
        assert_eq!(mask, [false, true]);
        let names = bound.value.columns().map(|c| c.name).collect::<Vec<_>>();
        assert!(names == ["[redacted]", "id", "[redacted]"]);
        let rows = bound.value.rows();
        assert!(rows[0].cells() == ["[redacted]", "007", "[redacted]"]);
        assert!(rows[1].cells() == ["[redacted]", "008", "[redacted]"]);
        Some(())
    })
    .unwrap();
    display.revoke();
    assert_eq!(pending.release(), Err(ReadError::Denied));
}

#[test]
fn selected_snapshot_is_bounded_read_only_and_separate_from_authorization() {
    let f = Fixture::new(b"id\n007");
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    let control = std::sync::Arc::new(StopSignal::default().control());
    let capture = |scope| {
        SelectedFile::hold(scope, control.clone(), deadline).and_then(SelectedFile::capture)
    };
    let pin = capture(f.scope.clone()).unwrap();
    assert_eq!(pin.resource_digest(), f.pin().resource_digest());
    drop(pin);
    let big = Fixture::new(&[b'x'; MAX_BYTES + 1]);
    assert!(matches!(capture(big.scope), Err(ReadError::TooLarge)));
    assert!(capture("relative.csv".into()).is_err());
    #[cfg(target_os = "linux")]
    {
        let link = f.path.with_extension("link");
        std::os::unix::fs::symlink(&f.path, &link).unwrap();
        assert!(capture(link.to_str().unwrap().into()).is_err());
    }
    let copy = f.path.with_extension("hardlink");
    fs::hard_link(&f.path, &copy).unwrap();
    assert!(capture(f.scope.clone()).is_err());
    control.cancel();
    assert!(matches!(
        capture(f.scope),
        Err(ReadError::Wait(WaitError::Cancelled))
    ));
}

#[test]
fn held_selection_refuses_cancel_or_same_size_swap_before_snapshot() {
    let f = Fixture::new(b"id\n007");
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    let hold = |signal: &StopSignal| {
        SelectedFile::hold(
            f.scope.clone(),
            std::sync::Arc::new(signal.control()),
            deadline,
        )
        .unwrap()
    };
    let signal = StopSignal::default();
    let selected = hold(&signal);
    signal.stop();
    assert!(matches!(
        selected.capture(),
        Err(ReadError::Wait(WaitError::Stopped))
    ));
    let selected = hold(&StopSignal::default());
    match fs::rename(&f.path, f.path.with_extension("old")) {
        Ok(()) => {
            fs::write(&f.path, b"id\n008").unwrap();
            assert!(selected.capture().is_err());
        }
        Err(e) => assert!(cfg!(windows) && e.raw_os_error() == Some(32)),
    }
}

#[test]
fn queued_sample_keeps_the_exact_authorities_and_stop_signal_until_delivery() {
    use csv::host::{prepare, DisplayApproval};
    use std::sync::Arc;
    let f = Fixture::new(b"id\n007");
    let wire = f.wire("csv.read");
    for fault in ["display", "read", "stop", "control", "grant", "none"] {
        let grant = Arc::new(f.grant(&wire));
        let display = DisplayApproval::from_authority(f.key(&wire), &grant, &[true]).unwrap();
        let stop = StopSignal::default();
        let control = Arc::new(stop.control());
        let request = ReadRequest {
            control: &control,
            ..f.request(&wire, &grant)
        };
        let pending = prepare(request, Some(&display), |_, _| Some(())).unwrap();
        if fault == "control" {
            assert!(pending
                .queue(grant.clone(), Arc::new(stop.control()))
                .is_err());
            continue;
        }
        if fault == "grant" {
            assert!(pending
                .queue(Arc::new(f.grant(&wire)), control.clone())
                .is_err());
            continue;
        }
        let queued = pending.queue(grant.clone(), control.clone()).unwrap();
        match fault {
            "read" => grant.revoke(),
            "display" => display.revoke(),
            "stop" => stop.stop(),
            _ => (),
        }
        assert_eq!(queued.release().is_ok(), fault == "none");
    }
}

/// The consumer itself must own the final comparison. A successful worker
/// precheck followed by an unchecked UI queue would lose these guarantees.
#[test]
fn queued_csv_rechecks_at_a_delayed_consumer_on_the_original_budget() {
    use csv::host::{prepare, DisplayApproval};
    use std::sync::{mpsc, Arc};

    for fault in [
        "deadline", "read", "display", "stop", "cancel", "replace", "none",
    ] {
        let f = Fixture::new(b"id\n007");
        let wire = f.wire("csv.read");
        let grant = Arc::new(f.grant(&wire));
        let display = DisplayApproval::from_authority(f.key(&wire), &grant, &[true]).unwrap();
        let stop = StopSignal::default();
        let control = Arc::new(stop.control());
        let deadline = Deadline::after(if fault == "deadline" {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(10)
        })
        .unwrap();
        let request = ReadRequest {
            deadline,
            control: &control,
            ..f.request(&wire, &grant)
        };
        let queued = prepare(request, Some(&display), |_, _| Some(7u8))
            .unwrap()
            .queue(grant.clone(), control.clone())
            .unwrap();
        let (arrived, waiting) = mpsc::channel();
        let (ready, receiver) = mpsc::channel();
        let receiver_control = control.clone();
        let consumer = std::thread::spawn(move || {
            arrived.send(()).unwrap();
            receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(queued.belongs_to(&receiver_control));
            queued.release()
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        match fault {
            "deadline" => std::thread::sleep(deadline.remaining()),
            "read" => grant.revoke(),
            "display" => display.revoke(),
            "stop" => stop.stop(),
            "cancel" => control.cancel(),
            "replace" => {
                match fs::rename(&f.path, f.path.with_extension("held")) {
                    Ok(()) => fs::write(&f.path, b"id\n007").unwrap(),
                    Err(e) => {
                        assert!(cfg!(windows) && e.raw_os_error() == Some(32));
                        // A sharing violation prevented replacement on this volume.
                        ready.send(()).unwrap();
                        assert_eq!(consumer.join().unwrap(), Ok(7));
                        continue;
                    }
                }
            }
            _ => (),
        }
        ready.send(()).unwrap();
        let result = consumer.join().unwrap();
        match fault {
            "deadline" => assert_eq!(result, Err(ReadError::Wait(WaitError::TimedOut))),
            "stop" => assert_eq!(result, Err(ReadError::Wait(WaitError::Stopped))),
            "cancel" => assert_eq!(result, Err(ReadError::Wait(WaitError::Cancelled))),
            "read" | "display" => assert_eq!(result, Err(ReadError::Denied)),
            "replace" => assert!(result.is_err()),
            _ => assert_eq!(result, Ok(7)),
        }
    }
}
