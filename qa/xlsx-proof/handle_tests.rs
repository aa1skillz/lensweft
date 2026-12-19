use super::*;
use std::{os::unix::process::ExitStatusExt, time::Instant};

// Serialize with the existing synthetic-pack tests and their single worker.
fn case(test: impl FnOnce(&mut Pack, &Selection, Read<'_>)) {
    let mut pack = private_pack();
    let file = Selection::fixture(&mut pack);
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    test(
        &mut pack,
        &file,
        read(&node, &target, request(file.source, false, 3)),
    );
}

fn approve<'a>(file: &'a Selection, control: &'a WaitControl) -> Approval<'a> {
    Approval {
        selected: file,
        action: authority(file.source, control),
    }
}

fn denied_before_open(
    file: &Selection,
    read: Read<'_>,
    decision: Option<Approval<'_>>,
    expected: Reject,
) {
    let mut trace = Trace::default();
    assert_eq!(
        inspect(file, read, decision, Mode::Read, &mut trace, |_| {}, |_| ()),
        Err(expected)
    );
    assert_eq!((trace.io.opens, trace.io.reads, trace.io.bytes), (0, 0, 0));
    assert!(!trace.child.started && !trace.assigned);
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn metadata_only_to_guarded_typed_projection() {
    case(|_, file, read| {
        let flags =
            fs::read_to_string(format!("/proc/self/fdinfo/{}", file.anchor.as_raw_fd())).unwrap();
        let octal = flags
            .lines()
            .find_map(|line| line.strip_prefix("flags:"))
            .unwrap();
        assert_ne!(i32::from_str_radix(octal.trim(), 8).unwrap() & O_PATH, 0);
        assert!(file.stamp.len > lensweft_runtime::MAX_BYTES); // no change to CSV policy
        let control = StopSignal::default().control();
        let mut trace = Trace::default();
        let actual = inspect(
            file,
            read,
            Some(approve(file, &control)),
            Mode::Read,
            &mut trace,
            |_| {},
            |table| digest(table, file.source, 3),
        )
        .unwrap();
        assert_eq!(actual, oracle(file.source.member).1);
        assert_eq!(trace.io.opens, 1);
        assert_eq!(trace.io.bytes, file.stamp.len);
        assert!(trace.io.reads >= file.stamp.len.div_ceil(CHUNK));
        assert!(trace.child.reaped.unwrap().success() && trace.assigned);
        println!(
            "O_PATH -> {} bytes, {} positioned reads -> clean reap and 8 oracle cells",
            trace.io.bytes, trace.io.reads
        );
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn no_grant_wrong_handle_or_stale_decision_never_opens_content() {
    case(|pack, file, read| {
        let control = StopSignal::default().control();
        denied_before_open(file, read, None, Reject::Scope);
        let mut denied = approve(file, &control);
        denied.action.snapshot_consent = false;
        denied_before_open(file, read, Some(denied), Reject::Scope);
        let mut wrong = approve(file, &control);
        wrong.action.key.capability = "file.write".into();
        denied_before_open(file, read, Some(wrong), Reject::Scope);
        let mut ranged = read;
        ranged.ledger.range = Some("A1:B4");
        denied_before_open(file, ranged, Some(approve(file, &control)), Reject::Scope);
        let mut old = approve(file, &control);
        old.action.key.revision_hash[0] ^= 1;
        denied_before_open(file, read, Some(old), Reject::Scope);
        let mut revoked = approve(file, &control);
        revoked.action.current = &|| false;
        denied_before_open(file, read, Some(revoked), Reject::Stale);
        let another = Selection::fixture(pack);
        assert_ne!(another.stamp.file, file.stamp.file);
        denied_before_open(&another, read, Some(approve(file, &control)), Reject::Scope);
        control.cancel();
        denied_before_open(
            file,
            read,
            Some(approve(file, &control)),
            Reject::Interrupted(WaitError::Cancelled),
        );
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn substituted_identical_file_link_alias_and_restored_name_are_denied() {
    case(|pack, file, read| {
        let control = StopSignal::default().control();
        let replacement = Selection::fixture(pack);
        fs::rename(replacement.name(), file.name()).unwrap();
        denied_before_open(file, read, Some(approve(file, &control)), Reject::Stale);
        let link = Selection::fixture(pack);
        let moved = link.private_dir.path().join("moved");
        fs::rename(link.name(), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, link.name()).unwrap();
        denied_before_open(&link, read, Some(approve(&link, &control)), Reject::Stale);
        fs::rename(&moved, link.name()).unwrap();
        assert!(link.stale.get());
        denied_before_open(&link, read, Some(approve(&link, &control)), Reject::Stale);
        let alias = Selection::fixture(pack);
        fs::hard_link(alias.name(), alias.private_dir.path().join("alias")).unwrap();
        denied_before_open(&alias, read, Some(approve(&alias, &control)), Reject::Stale);
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn changes_at_open_and_between_chunks_stop_before_next_read() {
    case(|pack, _, read| {
        let control = StopSignal::default().control();
        for (point, opens, count) in [
            (Point::BeforeOpen, 0, 0),
            (Point::BeforeChunk(0), 1, 0),
            (Point::BeforeChunk(CHUNK), 1, 1),
        ] {
            let file = Selection::fixture(pack);
            let replacement = Selection::fixture(pack);
            let mut trace = Trace::default();
            let result = inspect(
                &file,
                read,
                Some(approve(&file, &control)),
                Mode::Read,
                &mut trace,
                |p| {
                    if p == point {
                        fs::rename(replacement.name(), file.name()).unwrap();
                    }
                },
                |_| (),
            );
            assert_eq!(result, Err(Reject::Stale));
            assert_eq!(
                (trace.io.opens, trace.io.reads, trace.io.bytes),
                (opens, count, count * CHUNK)
            );
            assert!(!trace.child.started && !trace.assigned);
        }
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn withdrawal_at_second_chunk_discards_first_chunk() {
    case(|_, file, read| {
        let control = StopSignal::default().control();
        let live = Cell::new(true);
        let current = || live.get();
        let mut approval = approve(file, &control);
        approval.action.current = &current;
        let mut trace = Trace::default();
        let result = inspect(
            file,
            read,
            Some(approval),
            Mode::Read,
            &mut trace,
            |p| {
                if p == Point::BeforeChunk(CHUNK) {
                    live.set(false);
                }
            },
            |_| (),
        );
        assert_eq!(result, Err(Reject::Stale));
        assert_eq!((trace.io.reads, trace.io.bytes), (1, CHUNK));
        assert!(!trace.child.started && !trace.assigned);
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn identity_loss_and_deadline_reap_stalled_decoder_without_assignment() {
    case(|pack, _, read| {
        for timeout in [false, true] {
            let file = Selection::fixture(pack);
            let control = StopSignal::default().control();
            let start = Instant::now();
            let mut approval = approve(&file, &control);
            approval.action.deadline = Deadline::after(Duration::from_millis(750)).unwrap();
            let expiry = approval.action.deadline;
            let mut trace = Trace::default();
            let result = inspect(
                &file,
                read,
                Some(approval),
                Mode::Stall,
                &mut trace,
                |p| {
                    if !timeout && p == Point::Progress {
                        fs::rename(file.name(), file.private_dir.path().join("moved")).unwrap();
                    }
                },
                |_| (),
            );
            let expected = if timeout {
                assert!(expiry.remaining().is_zero());
                Reject::Interrupted(WaitError::TimedOut)
            } else {
                Reject::Stale
            };
            assert_eq!(result, Err(expected));
            assert!(trace.child.progress && !trace.assigned);
            assert_eq!(trace.child.reaped.unwrap().signal(), Some(9));
            assert!(worker::reserve().is_ok());
            assert!(start.elapsed() < Duration::from_secs(3));
            println!(
                "Handle -> {result:?}, terminated + reaped in {:?}",
                start.elapsed()
            );
        }
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn even_verified_or_borrowed_data_remain_guarded() {
    case(|pack, _, read| {
        let control = StopSignal::default().control();
        for pre_bind in [true, false] {
            let file = Selection::fixture(pack);
            let invalidate =
                || fs::rename(file.name(), file.private_dir.path().join("moved")).unwrap();
            let mut trace = Trace::default();
            let result = inspect(
                &file,
                read,
                Some(approve(&file, &control)),
                Mode::Read,
                &mut trace,
                |p| {
                    if pre_bind && p == Point::Verified {
                        invalidate();
                    }
                },
                |table| {
                    assert!(!pre_bind);
                    invalidate();
                    table.rows().len()
                },
            );
            assert_eq!(result, Err(Reject::Stale));
            assert!(trace.child.reaped.unwrap().success());
            assert_eq!(trace.assigned, !pre_bind);
        }
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn stale_anchor_and_same_inode_same_length_change_fail_closed() {
    case(|pack, file, read| {
        let control = StopSignal::default().control();
        let mut stale = Selection::fixture(pack);
        // A host bug supplied a descriptor for a different, identical workbook
        // while leaving the original name and recorded identity untouched.
        stale.anchor = file.anchor.try_clone().unwrap();
        denied_before_open(&stale, read, Some(approve(&stale, &control)), Reject::Stale);

        // Touch only this disposable, authenticated test copy, never the ZIP.
        // Force a different mtime even on a low-resolution filesystem.
        let change = File::options()
            .write(true)
            .custom_flags(O_NOFOLLOW)
            .open(file.name())
            .unwrap();
        assert_eq!(change.write_at(&[0], 0).unwrap(), 1);
        change
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        drop(change);
        let now = Stamp::of(file.anchor.metadata().unwrap()).unwrap();
        assert_eq!((now.file, now.len), (file.stamp.file, file.stamp.len));
        assert_ne!(now.modified, file.stamp.modified);
        denied_before_open(file, read, Some(approve(file, &control)), Reject::Stale);
    });
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn staged_bytes_must_match_before_worker_launch() {
    case(|pack, file, read| {
        let control = StopSignal::default().control();
        let auth = authority(file.source, &control);
        let permit = auth.check(read).unwrap();
        let mut report = Report::default();
        // Simulate a corrupted acquisition buffer with a valid request and
        // unchanged live identity. The decoder must not be started.
        let result = worker::import_with(
            read.ledger,
            &permit,
            Mode::Read,
            &mut report,
            || panic!("unexpected child"),
            || {
                let mut bytes = pack.acquire(read.ledger, &permit)?;
                bytes[0] ^= 1;
                Ok(bytes)
            },
        );
        assert!(matches!(result, Err(Reject::Stale)));
        assert!(!report.started && worker::reserve().is_ok());
    });
}
