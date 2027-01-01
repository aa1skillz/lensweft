use super::*;
use gpui::{TestAppContext, VisualTestContext};
use std::{fs, os::unix::fs::PermissionsExt};

fn private_root() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn open(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    // These controls exist in tests only and stand over the list of fields.
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1366.), px(900.)));
    cx.simulate_keystrokes("ctrl-o");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/read-csv.lwflow");
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        assert!(eligible(draft));
        assert!(draft.step.is_none());
        cx.notify();
    });
    cx.run_until_parked();
    (studio, cx)
}

fn activate(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let focus = studio.read_with(cx, |s, _| s.file_focus[4].clone());
    cx.update(|w, cx| w.focus(&focus, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn choose(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) {
    activate(studio, cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.into()]));
    cx.run_until_parked();
}

fn answer(cx: &mut VisualTestContext, label: &str) {
    assert!(cx.has_pending_prompt(), "expected {label}");
    cx.simulate_prompt_answer(label);
    cx.run_until_parked();
}

#[gpui::test]
fn actual_step_requires_both_approvals_then_shows_only_allowed_cells(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let path = dir.path().join("local.csv");
    let bytes = include_bytes!("../samples/synthetic.csv");
    fs::write(&path, bytes).unwrap();
    let store = studio.read_with(cx, |s, _| s.preferences.as_ref().unwrap().read_step_dir());
    for depth in 0..=3 {
        choose(&studio, cx, &path);
        for label in ["Read snapshot", "Allow once", "Display"]
            .iter()
            .take(depth)
        {
            answer(cx, label);
        }
        if depth < 3 {
            answer(cx, "Cancel");
            assert!(!store.exists());
            assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
        }
    }
    studio.read_with(cx, |s, cx| {
        let draft = s.document.editable().unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.editor().undo_depth(), 0);
        let (table, rows, cols) = draft.step.as_ref().unwrap().result.as_ref().unwrap();
        assert_eq!((*rows, *cols), (3, 3));
        table.check_csv_fixture(cx);
    });
    assert_eq!(fs::read_dir(store).unwrap().count(), 1);
    assert_eq!(fs::read(path).unwrap(), bytes);
    activate(&studio, cx);
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
}

#[gpui::test]
fn reopen_during_approval_and_invalid_tail_never_publish(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let path = dir.path().join("local.csv");
    fs::write(&path, b"id\n007\n\"unterminated").unwrap();
    choose(&studio, cx, &path);
    answer(cx, "Read snapshot");
    answer(cx, "Allow once");
    answer(cx, "Display");
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
    fs::write(&path, b"id\n007").unwrap();
    choose(&studio, cx, &path);
    answer(cx, "Read snapshot");
    studio.update(cx, |s, _| {
        let source = s.document.editable().unwrap().path().unwrap().to_path_buf();
        s.document = Document::open(source).unwrap();
        s.document.editable_mut().unwrap().selected = Some(Id::new("read").unwrap());
    });
    answer(cx, "Allow once");
    assert!(!cx.has_pending_prompt());
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
}

#[gpui::test]
fn unavailable_journal_and_cancelled_picker_cannot_release_a_sample(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let path = dir.path().join("local.csv");
    fs::write(&path, b"id\n007").unwrap();

    activate(&studio, cx);
    let control = studio.read_with(cx, |s, _| {
        s.document
            .editable()
            .unwrap()
            .step
            .as_ref()
            .unwrap()
            .control
            .clone()
    });
    activate(&studio, cx);
    assert_eq!(control.check(), Err(lensweft_wait::WaitError::Stopped));
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());

    let store = studio.read_with(cx, |s, _| s.preferences.as_ref().unwrap().read_step_dir());
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    fs::write(&store, b"occupied").unwrap();
    choose(&studio, cx, &path);
    for label in ["Read snapshot", "Allow once", "Display"] {
        answer(cx, label);
    }
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
    assert_eq!(fs::read(store).unwrap(), b"occupied");
}

#[gpui::test]
fn same_ids_and_revision_with_an_edited_wire_remain_inert(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        let revision = draft.document().revision();
        draft.orient(Orientation::Horizontal);
        assert_eq!(draft.document().revision(), revision);
        assert!(!eligible(draft));
        cx.notify();
    });
    cx.run_until_parked();
    debug_assert!(cx.debug_bounds("csv-test-step").is_none());
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn same_bytes_swapped_after_worker_commit_never_reach_inspection(cx: &mut TestAppContext) {
    reject_after_commit(cx, |path, _, _| {
        let previous = path.with_extension("previous");
        fs::rename(path, &previous).unwrap();
        fs::copy(previous, path).unwrap();
    });
}

#[gpui::test]
fn parent_replaced_while_queued_invalidates_even_an_unchanged_held_file(cx: &mut TestAppContext) {
    use std::os::unix::fs::MetadataExt;

    reject_after_commit(cx, |path, _, _| {
        let parent = path.parent().unwrap();
        let old = parent.with_file_name("old");
        let held = old.join(path.file_name().unwrap());
        let before = fs::metadata(path).unwrap();
        fs::rename(parent, &old).unwrap();
        fs::create_dir(parent).unwrap();
        fs::copy(&held, path).unwrap();
        // A check of the held descriptor alone would still succeed.
        let after = fs::metadata(&held).unwrap();
        assert_eq!(before.ino(), after.ino());
        assert_eq!(before.ctime(), after.ctime());
        assert_eq!(before.ctime_nsec(), after.ctime_nsec());
        assert_ne!(before.ino(), fs::metadata(path).unwrap().ino());
        assert_eq!(fs::read(held).unwrap(), fs::read(path).unwrap());
    });
}

#[gpui::test]
fn same_length_rewrite_while_queued_never_reaches_inspection(cx: &mut TestAppContext) {
    reject_after_commit(cx, |path, _, _| fs::write(path, b"id\n008").unwrap());
}

#[gpui::test]
fn read_revoked_after_worker_commit_never_reaches_inspection(cx: &mut TestAppContext) {
    reject_after_commit(cx, |_, grant, _| grant.revoke());
}

#[gpui::test]
fn independent_stop_while_queued_never_reaches_inspection(cx: &mut TestAppContext) {
    reject_after_commit(cx, |_, _, stop| {
        std::thread::spawn(move || stop.stop()).join().unwrap();
    });
}

fn reject_after_commit(
    cx: &mut TestAppContext,
    invalidate: impl FnOnce(&Path, &ReadGrant, StopSignal),
) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let step = committed_step(&studio, cx, dir.path());
    studio.update_in(cx, |_, w, cx| {
        // Queue delivery first, then invalidate before GPUI drains this turn.
        cx.defer_in(w, move |s, w, cx| {
            s.receive_step(&step.control, Some(step.queued), w, cx)
        });
        invalidate(&step.path, &step.grant, step.stop);
    });
    cx.run_until_parked();
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
    assert_eq!(
        fs::read_dir(dir.path().join("read-steps")).unwrap().count(),
        1
    );
}

#[gpui::test]
fn stale_delivery_cannot_clear_or_fill_a_new_session(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let step = committed_step(&studio, cx, dir.path());
    let stop = StopSignal::default();
    let current = Arc::new(stop.control());
    studio.update_in(cx, |s, w, cx| {
        cx.defer_in(w, move |s, w, cx| {
            s.receive_step(&step.control, Some(step.queued), w, cx)
        });
        s.document.editable_mut().unwrap().step = Some(Session {
            stop,
            control: current.clone(),
            result: None,
        });
    });
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let session = s.document.editable().unwrap().step.as_ref().unwrap();
        assert!(Arc::ptr_eq(&session.control, &current));
        assert!(session.result.is_none());
        assert!(current.check().is_ok());
    });
}

#[gpui::test]
fn unchanged_delivery_reaches_inspection(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let step = committed_step(&studio, cx, dir.path());
    drop(step.grant);
    let elapsed = Rc::new(Cell::new(None));
    let observed = elapsed.clone();
    studio.update_in(cx, |s, w, cx| {
        // Diagnostic for fault injection. No wall-clock threshold in CI.
        let start = std::time::Instant::now();
        cx.defer_in(w, move |_, _, _| observed.set(Some(start.elapsed())));
        s.receive_step(&step.control, Some(step.queued), w, cx);
    });
    cx.run_until_parked();
    eprintln!(
        "CSV deferred UI callback after {:?}",
        elapsed.get().unwrap()
    );
    studio.read_with(cx, |s, _| {
        let session = s.document.editable().unwrap().step.as_ref().unwrap();
        assert!(session.result.is_some());
    });
}

struct CommittedStep {
    path: PathBuf,
    stop: StopSignal,
    control: Arc<WaitControl>,
    grant: Arc<ReadGrant>,
    queued: host::QueuedDisplay<Output>,
}

fn committed_step(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    dir: &Path,
) -> CommittedStep {
    fs::create_dir(dir.join("input")).unwrap();
    let path = dir.join("input/local.csv");
    fs::write(&path, b"id\n007").unwrap();
    let stop = StopSignal::default();
    let control = Arc::new(stop.control());
    let run = Run {
        control: control.clone(),
        deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
        dir: dir.join("read-steps"),
    };
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().step = Some(Session {
            stop: stop.clone(),
            control: control.clone(),
            result: None,
        });
    });
    let scope = path.to_str().unwrap().to_owned();
    let held = SelectedFile::hold(scope.clone(), control.clone(), run.deadline).unwrap();
    let pinned = held.capture().unwrap();
    let selection = Selection {
        scope,
        revision: Sha256::digest(published().unwrap()).into(),
        digest: pinned.resource_digest(),
    };
    let approved = Approved {
        grant: Arc::new(ReadGrant::from_authority(selection.key(), pinned).unwrap()),
        display_key: selection.key(),
        mask: [true, true],
    };
    let grant = approved.grant.clone();
    let queued = std::thread::spawn(move || execute(&run, approved))
        .join()
        .unwrap()
        .unwrap();
    CommittedStep {
        path,
        stop,
        control,
        grant,
        queued,
    }
}

#[test]
fn journal_refuses_redirected_or_writable_ancestors_before_creation() {
    use std::os::unix::fs::symlink;
    let root = private_root();
    let elsewhere = private_root();
    let parent = root.path().join("parent");
    let run = Run {
        dir: parent.join("app/read-steps"),
        control: Arc::new(StopSignal::default().control()),
        deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
    };
    symlink(elsewhere.path(), &parent).unwrap();
    assert!(private_receipt(&run).is_none());
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    fs::remove_file(&parent).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(private_receipt(&run).is_none());
    assert!(!parent.join("app").exists());
}

#[test]
fn sqlite_receipt_stays_in_private_directory_when_parent_is_renamed() {
    use std::os::unix::fs::symlink;
    let root = private_root();
    let elsewhere = private_root();
    let run = Run {
        dir: root.path().join("read-steps"),
        control: Arc::new(StopSignal::default().control()),
        deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
    };
    let (_guard, path) = private_receipt(&run).unwrap();
    fs::rename(&run.dir, root.path().join("held")).unwrap();
    symlink(elsewhere.path(), &run.dir).unwrap();
    let journal = ReadStep::begin(&path, &[1; 32], &[2; 32]).unwrap();
    journal.finish(Outcome::Verified).unwrap();
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

#[gpui::test]
fn unanswered_consent_releases_authority_on_stop_or_timeout(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let dir = private_root();
    let path = dir.path().join("local.csv");
    fs::write(&path, b"id\n007").unwrap();
    for (depth, label) in ["Read snapshot", "Allow once", "Display"]
        .into_iter()
        .enumerate()
    {
        choose(&studio, cx, &path);
        for prior in ["Read snapshot", "Allow once"].into_iter().take(depth) {
            answer(cx, prior);
        }
        assert!(cx.has_pending_prompt());
        let token = studio.read_with(cx, |s, _| {
            let step = s.document.editable().unwrap().step.as_ref().unwrap();
            if depth != 1 {
                step.stop.stop();
            }
            Arc::downgrade(&step.control)
        });
        cx.executor().advance_clock(if depth == 1 {
            Duration::from_secs(31)
        } else {
            Duration::from_millis(100)
        });
        cx.run_until_parked();
        assert!(token.upgrade().is_none());
        assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().step.is_none()));
        // The platform may still have a dialog. An answer no longer authorizes anything.
        answer(cx, label);
        assert!(!cx.has_pending_prompt());
    }
    assert!(!studio.read_with(cx, |s, _| {
        s.preferences.as_ref().unwrap().read_step_dir().exists()
    }));
}
