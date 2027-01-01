//! What a card of Home says and does has to be proved by the file and the run.
use super::flows_tests::*;
use super::sketch::Went;
use super::*;
use crate::run_log::{End, Error, Keeper, Run};
use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

/// Its card alone, with what its button would do.
fn told(studio: &Entity<Studio>, cx: &mut VisualTestContext, at: usize) -> (String, bool, Went) {
    studio.read_with(cx, |s, _| {
        let known = s
            .known(s.home.as_ref().unwrap(), s.home_rows(""))
            .remove(at);
        (known.line.clone(), known.failed(), known.went())
    })
}

fn opened(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Option<PathBuf>, bool) {
    studio.read_with(cx, |s, _| {
        let runs = s.in_memory.is_some() || s.last_report().is_some();
        (s.document.path().map(Path::to_path_buf), runs)
    })
}

fn message(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    studio.read_with(cx, |s, _| s.status_text().to_string())
}

/// 1. Another workflow lies at the path now. It has the same steps, and still
/// the run is not one of it.
#[gpui::test]
fn a_run_of_the_workflow_that_was_here_before_is_not_told(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("One")]);
    let run = ran(&path, HOUR, End::Failed, Some((1, "One")));
    let text = std::fs::read_to_string(&path).unwrap();
    let other = text.replace("\"workflow_id\":\"orders\"", "\"workflow_id\":\"other\"");
    assert_ne!(text, other);
    std::fs::write(&path, other).unwrap();
    at_home(&studio, cx, dir.path(), &[&path], vec![run]);
    let (line, failed, went) = told(&studio, cx, 0);
    assert!(line.starts_with("Not run yet"), "{line}");
    assert!(!failed && went == Went::Unknown);
}

/// 1. Before the file was read nothing is said of a run, and nothing runs.
#[gpui::test]
fn a_card_waits_for_its_file(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("One")]);
    let run = ran(&path, HOUR, End::Finished, None);
    at_home(&studio, cx, dir.path(), &[&path], vec![run]);
    assert!(told(&studio, cx, 0).0.starts_with("33 rows made"));
    studio.update(cx, |s, _| s.home.as_mut().unwrap().facts.clear());
    assert_eq!(told(&studio, cx, 0).0, "");
    settle(cx);
    assert!(cx.debug_bounds("home-row-0").is_some());
    assert!(cx.debug_bounds("home-row-run-0").is_none());
}

/// 2. A file with other content stays as it is, also behind a link, and nothing
/// is written before unsaved work was asked about.
#[gpui::test]
fn the_sample_never_writes_over_a_file(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let folder = studio.update_in(cx, |s, w, c| {
        s.preferences = Some(preferences::Store::local().unwrap());
        let kept = { s.preferences.as_ref().unwrap() }
            .keep_sample("probe.csv", b"")
            .unwrap();
        std::fs::remove_file(&kept).unwrap();
        s.execute(palette::Command::Duplicate, w, c);
        s.open_home(w, c);
        kept.parent().unwrap().to_path_buf()
    });
    settle(cx);
    let files = || {
        let mut names: Vec<_> = { std::fs::read_dir(&folder).unwrap() }
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let press = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| s.try_sample(w, c));
        settle(cx);
    };
    press(cx);
    assert!(cx.has_pending_prompt());
    assert!(files().is_empty(), "nothing before the answer");
    cx.simulate_prompt_answer("Cancel");
    settle(cx);
    assert!(files().is_empty());
    let mine = folder.join("orders.csv");
    std::fs::write(&mine, "Order,Shop\n1,Mine\n").unwrap();
    let elsewhere = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(elsewhere.path(), "not the sample").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), folder.join("orders 2.csv")).unwrap();
    press(cx);
    cx.simulate_prompt_answer("Don't save");
    wait_for_run(&studio, cx);
    assert_eq!(
        std::fs::read_to_string(&mine).unwrap(),
        "Order,Shop\n1,Mine\n"
    );
    assert_eq!(
        std::fs::read_to_string(elsewhere.path()).unwrap(),
        "not the sample"
    );
    assert_eq!(files(), ["orders 2.csv", "orders 3.csv", "orders.csv"]);
    studio.read_with(cx, |s, _| {
        let wire = s.document.editable().unwrap().workflow_bytes();
        assert!(String::from_utf8(wire).unwrap().contains("orders 3.csv"));
        let report = s.last_report().unwrap();
        assert_eq!(
            report.terminal,
            lensweft_runtime::runtime_v1::Terminal::Succeeded
        );
    });
}

/// 3. A run that waits for Python or the web in another window is no trouble.
#[gpui::test]
fn a_run_that_still_goes_is_not_told_as_stopped(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [a, b, c] = ["A", "B", "C"].map(|name| written(dir.path(), name, vec![log("One")]));
    let mut goes = ran(&b, HOUR, End::Failed, None);
    (goes.pending, goes.error) = (Some(7), Some(Error::PythonUncertain));
    let runs = vec![
        goes,
        ran(&a, HOUR, End::Finished, None),
        ran(&c, HOUR, End::Failed, Some((1, "One"))),
    ];
    at_home(&studio, cx, dir.path(), &[&a, &b, &c], runs);
    assert_eq!(names(&studio, cx), ["C", "A", "B"], "only C stopped");
    let (line, failed, went) = told(&studio, cx, 2);
    assert!(
        line.starts_with("Running, or its end is not known. Started "),
        "{line}"
    );
    assert!(!failed && went == Went::Unknown);
    assert!(cx.debug_bounds("home-several").is_none());
}

/// 3. Nor is one that ended without anybody knowing how.
#[gpui::test]
fn an_end_that_nobody_knows_is_not_told_as_a_failure(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [a, b, c] = ["A", "B", "C"].map(|name| written(dir.path(), name, vec![log("One")]));
    let lost = |path: &Path, step, error| Run {
        error: Some(error),
        ..ran(path, HOUR, End::Failed, step)
    };
    let runs = vec![
        ran(&a, HOUR, End::Finished, None),
        lost(&b, Some((1, "One")), Error::PythonUncertain),
        lost(&c, None, Error::WebUncertain),
    ];
    at_home(&studio, cx, dir.path(), &[&a, &b, &c], runs);
    assert_eq!(names(&studio, cx), ["A", "B", "C"], "none stands first");
    for at in [1, 2] {
        let (line, failed, went) = told(&studio, cx, at);
        assert!(
            line.starts_with("Running, or its end is not known. Started "),
            "{line}"
        );
        assert!(!failed && went == Went::Unknown);
    }
    assert!(cx.debug_bounds("home-several").is_none());
}

/// 4. An entry that does not say what ran is told as one that ran, and no more.
#[gpui::test]
fn without_the_version_only_the_time_is_told(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let files = ["A", "B", "C", "D"].map(|name| written(dir.path(), name, vec![log("One")]));
    let [a, b, c, d] = &files;
    let old = |run: Run| Run { body: None, ..run };
    let runs = vec![
        old(ran(a, HOUR, End::Failed, Some((1, "One")))),
        old(ran(b, HOUR, End::Finished, None)),
        ran(c, HOUR, End::Failed, Some((1, "One"))),
        ran(d, HOUR, End::Failed, Some((1, "One"))),
    ];
    let paths = files.each_ref().map(PathBuf::as_path);
    at_home(&studio, cx, dir.path(), &paths, runs);
    assert_eq!(names(&studio, cx), ["C", "D", "A", "B"]);
    for at in [2, 3] {
        let (line, failed, went) = told(&studio, cx, at);
        assert!(line.starts_with("Ran ") && !failed && went == Went::Unknown);
    }
    assert!(says(cx, "C and D stopped."));
    assert!(!says(cx, "finished."), "nobody knows what B was");
}

/// 4. Only a list that is kept can say that there was no run.
#[gpui::test]
fn a_list_that_cannot_say_it_says_no_never(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let never = written(dir.path(), "Never", vec![log("One")]);
    let once = written(dir.path(), "Once", vec![log("One")]);
    let run = ran(&once, HOUR, End::Failed, Some((1, "One")));
    at_home(&studio, cx, dir.path(), &[&never, &once], vec![run]);
    let line = |cx: &mut VisualTestContext, at| told(&studio, cx, at).0;
    assert!(line(cx, 0).starts_with("Stopped at step 1"));
    assert!(line(cx, 1).starts_with("Not run yet"));
    // Off: a newer run may be missing in it.
    studio.read_with(cx, |s, _| {
        let log = s.run_log.as_ref().unwrap();
        log.set_recording(false);
        assert!(log.flush(Duration::from_secs(10)));
    });
    assert!(line(cx, 1).starts_with("The list of runs is off, edited "));
    assert!(line(cx, 0).starts_with("Ran "));
    assert!(!told(&studio, cx, 0).1);
    // Damaged, and none at all.
    let bad = dir.path().join("bad");
    std::fs::create_dir(&bad).unwrap();
    std::fs::write(bad.join("run-log.json"), "{").unwrap();
    let log = Keeper::open(bad);
    log.flush(Duration::from_secs(10));
    assert!(log.was_read());
    for log in [Some(log.into()), None] {
        studio.update(cx, |s, _| s.run_log = log);
        for at in [0, 1] {
            let line = line(cx, at);
            assert!(
                line.starts_with("The list of runs is not available"),
                "{line}"
            );
        }
    }
}

/// 4. A list that was read once and cannot be read now may miss a newer run.
#[gpui::test]
fn an_old_reading_of_the_list_is_not_the_newest(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let never = written(dir.path(), "Never", vec![log("One")]);
    let once = written(dir.path(), "Once", vec![log("One")]);
    let run = ran(&once, HOUR, End::Failed, Some((1, "One")));
    at_home(&studio, cx, dir.path(), &[&never, &once], vec![run]);
    assert!(told(&studio, cx, 0).1);
    // A folder has the place of the list.
    let list = dir.path().join("log/run-log.json");
    std::fs::remove_file(&list).unwrap();
    std::fs::create_dir(&list).unwrap();
    studio.read_with(cx, |s, _| {
        let log = s.run_log.as_ref().unwrap();
        log.refresh();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while log.snapshot().problem.is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let log = log.snapshot();
        assert!(log.recording == Some(true) && !log.runs.is_empty());
    });
    let (line, failed, went) = told(&studio, cx, 0);
    assert!(line.starts_with("Ran "), "{line}");
    assert!(!failed && went == Went::Unknown);
    let line = told(&studio, cx, 1).0;
    assert!(
        line.starts_with("The list of runs is not available"),
        "{line}"
    );
}

/// 4. A file that was not read yet gets no place from a run at its path.
#[gpui::test]
fn a_run_gives_no_place_before_the_file_was_read(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [a, b] = ["A", "B"].map(|name| written(dir.path(), name, vec![log("One")]));
    let runs = vec![ran(&b, HOUR, End::Failed, Some((1, "One")))];
    at_home(&studio, cx, dir.path(), &[&a, &b], runs);
    assert_eq!(names(&studio, cx), ["B", "A"]);
    // The fact comes after the order was settled.
    studio.update(cx, |s, _| {
        let fact = s.home.as_mut().unwrap().facts.remove(&b);
        assert!(s.home_troubles().is_empty());
        let home = s.home.as_mut().unwrap();
        home.troubles = Some(Vec::new());
        home.facts.insert(b.clone(), fact.unwrap());
    });
    settle(cx);
    assert_eq!(names(&studio, cx), ["A", "B"], "it keeps its place");
    assert!(told(&studio, cx, 1).1, "and says how it went");
}

/// 5. The file is another one than the card shows: it opens and does not run.
#[gpui::test]
fn a_card_older_than_its_file_runs_nothing(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("One")]);
    at_home(&studio, cx, dir.path(), &[&path], vec![]);
    written(dir.path(), "Orders", vec![log("One"), log("Two")]);
    click(cx, "home-row-run-0");
    assert_eq!(opened(&studio, cx), (Some(path.clone()), false));
    assert_eq!(
        message(&studio, cx),
        "Orders changed after Home showed it, so it did not run."
    );
    assert!(says(cx, "so it did not run"), "it can be read");
    // The same file again runs.
    studio.update_in(cx, |s, w, c| s.open_home(w, c));
    settle(cx);
    click(cx, "home-row-run-0");
    assert!(opened(&studio, cx).1);
}

/// 5. The step that stopped is looked for by its ID and not by its place.
#[gpui::test]
fn a_card_older_than_its_file_opens_the_same_step_or_none(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let steps = || vec![log("One"), log("Two")];
    let [moved, gone] = ["Moved", "Gone"].map(|name| written(dir.path(), name, steps()));
    let runs = vec![
        ran(&moved, HOUR, End::Failed, Some((2, "Two"))),
        ran(&gone, HOUR * 2, End::Failed, Some((2, "Two"))),
    ];
    let chosen = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            draft.selected.as_ref().map(|id| id.as_str().to_owned())
        })
    };
    at_home(&studio, cx, dir.path(), &[&moved], runs);
    let new = vec![log("New"), log("One"), log("Two")];
    written(dir.path(), "Moved", new);
    click(cx, "home-row-step-0");
    assert_eq!(chosen(cx).as_deref(), Some("Two"));
    assert_eq!(message(&studio, cx), "Moved changed after Home showed it.");
    // Now one whose step was taken out.
    studio.update_in(cx, |s, w, c| {
        s.change_recents(RecentEdit::Visit(&gone, preferences::now(), None), c);
        s.change_recents(RecentEdit::Forget(std::slice::from_ref(&moved)), c);
        s.start_at_home(w, c);
    });
    cx.executor().advance_clock(PATIENCE);
    settle(cx);
    written(dir.path(), "Gone", vec![log("One"), log("Three")]);
    click(cx, "home-row-step-0");
    assert_ne!(chosen(cx).as_deref(), Some("Three"));
    assert!(message(&studio, cx).ends_with("That step is not there any more."));
}

/// 5. An equal ID of a step says nothing in another workflow.
#[gpui::test]
fn no_step_is_opened_in_another_workflow(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("One"), log("Two")]);
    let run = ran(&path, HOUR, End::Failed, Some((2, "Two")));
    at_home(&studio, cx, dir.path(), &[&path], vec![run]);
    let text = std::fs::read_to_string(&path).unwrap();
    let other = text.replace("\"workflow_id\":\"orders\"", "\"workflow_id\":\"other\"");
    assert_ne!(text, other);
    std::fs::write(&path, other).unwrap();
    click(cx, "home-row-step-0");
    assert_eq!(opened(&studio, cx), (Some(path), false));
    studio.read_with(cx, |s, _| {
        let selected = &s.document.editable().unwrap().selected;
        assert_ne!(selected.as_ref().map(Id::as_str), Some("Two"));
    });
    assert_eq!(
        message(&studio, cx),
        "Orders is not the workflow that Home showed any more."
    );
}

/// 6. The list of runs comes late and changes the order. The keyboard stays on
/// its workflow, and that one runs.
#[gpui::test]
fn the_keyboard_stays_on_its_workflow(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [a, b, c] = ["A", "B", "C"].map(|name| written(dir.path(), name, vec![log("One")]));
    let runs = vec![ran(&c, HOUR, End::Failed, Some((1, "One")))];
    at_home(&studio, cx, dir.path(), &[&a, &b, &c], runs);
    // As it is before the list was read.
    studio.update(cx, |s, c| {
        s.home.as_mut().unwrap().troubles = None;
        c.notify();
    });
    settle(cx);
    assert_eq!(names(&studio, cx), ["A", "B", "C"]);
    cx.simulate_keystrokes("down down");
    settle(cx);
    let held = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let studio = studio.read(c);
            let row = studio.home.as_ref().unwrap().holder(w);
            row.map(|row| studio.row_name(&row))
        })
    };
    assert_eq!(held(cx).as_deref(), Some("B"));
    studio.update(cx, |s, c| {
        let troubles = s.home_troubles();
        s.home.as_mut().unwrap().troubles = Some(troubles);
        c.notify();
    });
    settle(cx);
    assert_eq!(names(&studio, cx), ["C", "A", "B"]);
    assert_eq!(held(cx).as_deref(), Some("B"));
    cx.simulate_keystrokes("ctrl-enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("ctrl-enter").unwrap(),
    });
    settle(cx);
    assert_eq!(opened(&studio, cx), (Some(b), true));
}

#[gpui::test]
fn recent_refresh_shows_the_saved_change_after_reactivation(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("Before")]);
    let run = ran(&path, HOUR, End::Failed, Some((1, "Before")));
    at_home(&studio, cx, dir.path(), &[&path], vec![run]);
    let before = told(&studio, cx, 0);
    assert!(before.1);
    studio.update(cx, |s, _| {
        s.fake_slow_preview = Some((path.clone(), Duration::from_secs(1)));
    });

    cx.deactivate_window();
    written(dir.path(), "Orders", vec![log("After"), log("More")]);
    cx.update(|w, _| w.activate_window());
    settle(cx);
    assert_eq!(told(&studio, cx, 0), before);
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);

    let (line, failed, went) = told(&studio, cx, 0);
    assert!(line.starts_with("Changed since the last run"), "{line}");
    assert!(!failed && went == Went::Unknown);
    studio.read_with(cx, |s, _| {
        let fact = &s.home.as_ref().unwrap().facts[&path];
        assert_eq!(fact.sketch.steps, 2);
        assert_eq!(fact.sketch.name_of(1), Some("After"));
    });
}

#[gpui::test]
fn recent_refresh_shows_missing_and_broken_files(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [gone, broken] =
        ["Gone", "Broken"].map(|name| written(dir.path(), name, vec![log("Before")]));
    at_home(&studio, cx, dir.path(), &[&gone, &broken], vec![]);
    cx.deactivate_window();
    std::fs::remove_file(&gone).unwrap();
    std::fs::write(&broken, b"invalid workflow").unwrap();
    cx.update(|w, _| w.activate_window());
    settle(cx);

    assert_eq!(told(&studio, cx, 0).0, "File not found");
    assert_eq!(told(&studio, cx, 1).0, "Can't be opened");
}

#[gpui::test]
fn recent_refresh_reuses_the_preview_of_an_unchanged_file(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("Before")]);
    at_home(&studio, cx, dir.path(), &[&path], vec![]);
    let picture = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            s.home.as_ref().unwrap().facts[&path].sketch.clone()
        })
    };
    let first = picture(cx);

    studio.update_in(cx, |s, w, c| {
        s.look_at_recents(w, c);
    });
    settle(cx);
    assert!(Arc::ptr_eq(&first, &picture(cx)));

    studio.update_in(cx, |s, w, c| {
        s.nothing_open = false;
        s.leave_home(w, c);
        s.start_at_home(w, c);
    });
    assert!(
        Arc::ptr_eq(&first, &picture(cx)),
        "the card stays while reopening"
    );
    settle(cx);
    assert!(Arc::ptr_eq(&first, &picture(cx)), "no new sketch was read");

    studio.update_in(cx, |s, w, c| {
        s.nothing_open = false;
        s.leave_home(w, c);
    });
    written(dir.path(), "Orders", vec![log("After"), log("More")]);
    studio.update_in(cx, |s, w, c| s.start_at_home(w, c));
    settle(cx);
    assert_eq!(picture(cx).steps, 2);
}

#[gpui::test]
fn recent_refresh_drops_answers_from_an_older_round_or_visit(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "Orders", vec![log("Before")]);
    at_home(&studio, cx, dir.path(), &[&path], vec![]);
    written(dir.path(), "Orders", vec![log("After"), log("More")]);
    let refresh_after = |cx: &mut VisualTestContext, seconds| {
        studio.update_in(cx, |s, w, c| {
            s.fake_slow_preview = Some((path.clone(), Duration::from_secs(seconds)));
            s.look_at_recents(w, c);
        });
        settle(cx);
    };
    let steps = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            s.home.as_ref().unwrap().facts[&path].sketch.steps
        })
    };
    refresh_after(cx, 1);
    refresh_after(cx, 2);
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    assert_eq!(steps(cx), 1);

    studio.update_in(cx, |s, w, c| {
        s.nothing_open = false;
        s.leave_home(w, c);
        s.fake_slow_preview = Some((path.clone(), Duration::from_secs(3)));
        s.start_at_home(w, c);
    });
    settle(cx);
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    assert_eq!(steps(cx), 1);
    cx.executor().advance_clock(Duration::from_secs(2));
    settle(cx);
    assert_eq!(steps(cx), 2);
}

#[gpui::test]
fn recent_refresh_keeps_the_selected_card_focus_and_scroll(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    cx.simulate_resize(gpui::size(px(920.), px(410.)));
    let files: Vec<_> = (0..workflow_manager::RECENT_LIMIT)
        .map(|at| written(dir.path(), &format!("Orders-{at}"), vec![log("Before")]))
        .collect();
    let refs: Vec<_> = files.iter().map(PathBuf::as_path).collect();
    at_home(&studio, cx, dir.path(), &refs, vec![]);
    let path = &files[1];
    let row = Row::File(path.clone());
    studio.update_in(cx, |s, w, c| {
        let home = s.home.as_mut().unwrap();
        home.give_keys_to(&row, w, c);
        home.scroll.set_offset(gpui::point(px(0.), px(-24.)));
        c.notify();
    });
    settle(cx);
    let position = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let home = studio.read(c).home.as_ref().unwrap();
            (home.at_row.clone(), home.holder(w), home.scroll.offset())
        })
    };
    let before = position(cx);
    assert_eq!(before.0.as_ref(), Some(&row));
    assert_eq!(before.1.as_ref(), Some(&row));
    assert_eq!(before.2.y, px(-24.));

    cx.deactivate_window();
    written(dir.path(), "Orders-1", vec![log("After"), log("More")]);
    cx.update(|w, _| w.activate_window());
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.home.as_ref().unwrap().facts[path].sketch.steps, 2);
    });
    assert_eq!(position(cx), before);
}
