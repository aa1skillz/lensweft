//! What Home keeps, opens and says.
use super::*;
use gpui::{TestAppContext, VisualTestContext, size};
use std::time::Duration;

fn mount(
    app: &mut TestAppContext,
    (width, height): (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(width), px(height)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    settle(cx);
    (studio, cx)
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    settle(cx);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn at_home(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
    studio.read_with(cx, |s, _| s.home.is_some())
}

/// A workflow on the disk that Recent knows.
fn keep(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) {
    std::fs::write(path, include_bytes!("../samples/start-bill.lwflow")).unwrap();
    know(studio, cx, path);
}

/// A list of runs that is empty, so that "Not run yet" can be said.
fn keep_runs(studio: &Entity<Studio>, cx: &mut VisualTestContext, dir: &Path) {
    let log = crate::run_log::Keeper::open(dir.join("log"));
    assert!(log.flush(Duration::from_secs(10)));
    studio.update(cx, |s, _| s.run_log = Some(log.into()));
}

fn know(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) {
    studio.update(cx, |s, c| {
        s.change_recents(RecentEdit::Visit(path, preferences::now(), None), c);
    });
}

fn tree(cx: &mut VisualTestContext) -> String {
    cx.update(|w, _| w.debug_a11y_tree_json().unwrap())
}

#[gpui::test]
fn home_keeps_the_workflow_as_it_was_and_asks_nothing(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.execute(palette::Command::Duplicate, w, c);
        s.change_zoom(Some(0.1), w, c);
    });
    settle(cx);
    let state = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.is_dirty(),
                s.flow_zoom().to_bits(),
            )
        })
    };
    let before = state(cx);
    for way in ["logo", "escape", "row"] {
        click(cx, "designer-home");
        assert!(at_home(&studio, cx) && !cx.has_pending_prompt(), "{way}");
        assert!(cx.debug_bounds("home").is_some() && cx.debug_bounds("runtime-v1-run").is_none());
        // No key of the workbench reaches the workflow from here.
        keys(cx, "delete a ctrl-z ctrl-d alt-3 f5 ctrl-s ctrl-f5");
        match way {
            "logo" => click(cx, "home-logo"),
            "escape" => keys(cx, "escape"),
            _ => click(cx, "home-row-open-0"),
        }
        assert!(!at_home(&studio, cx), "{way}");
        assert_eq!(state(cx), before, "{way}");
        // The workbench has the keyboard again.
        keys(cx, "alt-3");
        studio.read_with(cx, |s, _| {
            assert!(s.document.editable().unwrap().view == View::Steps, "{way}");
        });
        keys(cx, "alt-1");
        assert_eq!(state(cx), before, "{way}");
    }
}

#[gpui::test]
fn the_first_start_has_a_sample_and_no_empty_list(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1024., 760.));
    studio.update_in(cx, |s, w, c| s.start_at_home(w, c));
    settle(cx);
    assert!(cx.debug_bounds("home-recent").is_none());
    for id in [
        "home-try",
        "home-sample-gives",
        "home-first-0",
        "home-compare-files",
        "home-first-4",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    assert!(
        cx.debug_bounds("home-start-0").is_none(),
        "on their own page"
    );
    // There is nothing to go back to.
    keys(cx, "escape");
    click(cx, "home-logo");
    assert!(at_home(&studio, cx));
    click(cx, "home-templates");
    assert!(cx.debug_bounds("home-start-5").is_some(), "all of them");
    click(cx, "home-workflows");
    assert!(cx.debug_bounds("home-start-0").is_none());
    click(cx, "home-new");
    assert!(!at_home(&studio, cx));
    studio.read_with(cx, |s, _| {
        assert!(!s.nothing_open);
        assert!(s.document.editable().unwrap().document().body().is_empty());
    });
}

#[gpui::test]
fn every_template_runs_to_its_end_without_a_question(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    for start in STARTS {
        assert!(start.title(Locale::En) != start.title(Locale::Vi));
        studio.update_in(cx, |s, w, c| {
            s.home = None;
            (s.in_memory, s.results) = (None, None);
            // The template before this one was never saved and need not be.
            s.document = Document::Editable(Box::new(Draft::new(start.draft().unwrap())));
            s.start_example(start, w, c);
        });
        settle(cx);
        studio.update_in(cx, |s, w, c| {
            assert!(
                s.document.path().is_none(),
                "a template is never the file itself"
            );
            s.run_in_memory(None, w, c);
        });
        for _ in 0..40 {
            settle(cx);
            cx.executor().advance_clock(Duration::from_millis(50));
        }
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.last_report().map(|report| report.terminal),
                Some(lensweft_runtime::runtime_v1::Terminal::Succeeded),
                "{}",
                start.title(Locale::En)
            );
        });
    }
}

#[gpui::test]
fn a_row_opens_and_its_button_also_runs(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("December orders.lwflow");
    let (studio, cx) = mount(app, (1440., 900.));
    keep_runs(&studio, cx, dir.path());
    keep(&studio, cx, &path);
    click(cx, "designer-home");
    let text = tree(cx);
    assert!(
        text.contains("December orders, Not run yet, edited just now, 2 steps"),
        "all of it as one sentence"
    );
    assert!(!text.contains(".lwflow"), "names only");
    assert!(
        cx.debug_bounds("home-row-run-1").is_none(),
        "Run waits for the row"
    );
    let row = cx.debug_bounds("home-row-1").unwrap();
    cx.simulate_mouse_move(row.center(), None, Default::default());
    settle(cx);
    click(cx, "home-row-run-1");
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(path.as_path()));
        assert!(s.home.is_none());
        assert!(s.in_memory.is_some() || s.last_report().is_some());
    });
}

#[gpui::test]
fn another_workflow_asks_about_unsaved_changes_first(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Other.lwflow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.execute(palette::Command::Duplicate, w, c));
    keep(&studio, cx, &path);
    click(cx, "designer-home");
    click(cx, "home-row-open-1");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    settle(cx);
    assert!(at_home(&studio, cx), "Home stays while nothing opened");
    studio.read_with(cx, |s, _| assert!(s.document.path().is_none()));
}

#[gpui::test]
fn a_file_that_is_gone_says_so_and_can_be_found_or_forgotten(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("Old.lwflow"), dir.path().join("New.lwflow"));
    let lost = dir.path().join("Lost.lwflow");
    let (studio, cx) = mount(app, (640., 1100.));
    know(&studio, cx, &lost);
    know(&studio, cx, &old);
    std::fs::write(&new, include_bytes!("../samples/start-bill.lwflow")).unwrap();
    click(cx, "designer-home");
    assert!(tree(cx).contains("Old, File not found"));
    // Opening it says why, and nothing else changes.
    click(cx, "home-row-open-1");
    assert!(cx.debug_bounds("home-problem").is_some());
    assert!(at_home(&studio, cx));
    // The words of the last try do not stand beside the next one.
    click(cx, "home-row-find-1");
    assert!(cx.debug_bounds("home-problem").is_none());
    cx.simulate_path_prompt_response(|_| None);
    settle(cx);
    click(cx, "home-row-open-1");
    assert!(cx.debug_bounds("home-problem").is_some());
    click(cx, "home-problem-close");
    assert!(cx.debug_bounds("home-problem").is_none());
    // The button does its own work and not that of the row under it.
    click(cx, "home-row-forget-2");
    assert!(!cx.has_pending_prompt() && cx.debug_bounds("home-problem").is_none());
    assert!(at_home(&studio, cx));
    studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows, std::slice::from_ref(&old))
    });
    click(cx, "home-row-find-1");
    cx.simulate_path_prompt_response(|_| Some(vec![new.clone()]));
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.recent_workflows,
            std::slice::from_ref(&new),
            "the new place takes the row"
        );
        assert_eq!(s.document.path(), Some(new.as_path()));
    });
}

/// What has the keyboard on Home.
fn at(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    cx.update(|w, c| {
        let studio = studio.read(c);
        let home = studio.home.as_ref().unwrap();
        let find = |all: &[FocusHandle]| all.iter().position(|focus| focus.is_focused(w));
        let rows = studio.home_rows(&studio.home_query(c));
        let row = |of: fn(&Stop) -> &FocusHandle| {
            let held = |row: &Row| of(&home.stop(row, c)).is_focused(w);
            rows.iter().position(held)
        };
        if home.search.focus_handle(c).is_focused(w) {
            "search".to_owned()
        } else if let Some(at) = find(&home.places) {
            format!("place {at}")
        } else if let Some(at) = row(|row| &row.row) {
            format!("card {at}")
        } else if let Some(at) = row(|row| &row.act) {
            format!("run {at}")
        } else if let Some(at) = find(&home.firsts) {
            format!("first {at}")
        } else if let Some(at) = find(&home.starts) {
            format!("start {at}")
        } else {
            "other".to_owned()
        }
    })
}

#[gpui::test]
fn the_arrows_go_to_what_is_drawn_there(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    for name in ["A.lwflow", "B.lwflow", "C.lwflow", "D.lwflow"] {
        keep(&studio, cx, &dir.path().join(name));
    }
    click(cx, "designer-home");
    // Down begins with the first card. Under it are two in a line.
    for (key, there) in [
        ("down", "card 0"),
        ("down", "card 1"),
        ("right", "card 2"),
        ("down", "card 4"),
        ("left", "card 3"),
        ("left", "card 3"),
        ("up", "card 1"),
        ("up", "card 0"),
        ("up", "card 0"),
        ("right", "first 0"),
        ("down", "first 1"),
        ("up", "first 0"),
        ("left", "card 0"),
    ] {
        keys(cx, key);
        assert_eq!(at(&studio, cx), there, "after {key}");
    }
    // Tab stops once in the cards, and at the button of the one it is on.
    keys(cx, "down ctrl-k");
    let mut seen = Vec::new();
    for _ in 0..9 {
        keys(cx, "tab");
        seen.push(at(&studio, cx));
    }
    assert_eq!(
        seen,
        [
            "place 3", "place 2", "run 0", "card 1", "run 1", "other", "other", "first 0",
            "place 1"
        ]
    );
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.path().map(Path::to_path_buf)),
        None
    );
    // Enter opens the card and Ctrl+Enter also runs it.
    keys(cx, "ctrl-k down down ctrl-enter");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.document.path(),
            Some(dir.path().join("D.lwflow").as_path())
        );
        assert!(s.home.is_none());
        assert!(s.in_memory.is_some() || s.last_report().is_some());
    });
}

#[gpui::test]
fn the_search_looks_in_workflows_and_templates(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    keep_runs(&studio, cx, dir.path());
    keep(&studio, cx, &dir.path().join("Đơn hàng.lwflow"));
    click(cx, "designer-home");
    keys(cx, "ctrl-k");
    cx.simulate_input("don hang");
    settle(cx);
    assert!(tree(cx).contains("Đơn hàng, Not run yet, edited"));
    assert!(cx.debug_bounds("home-row-1").is_none() && cx.debug_bounds("home-start-0").is_none());
    keys(cx, "ctrl-a");
    cx.simulate_input("json");
    settle(cx);
    assert!(
        cx.debug_bounds("home-start-0").is_some(),
        "also those of the second page"
    );
    keys(cx, "ctrl-a");
    cx.simulate_input("nowhere");
    settle(cx);
    assert!(cx.debug_bounds("home-nothing").is_some());
    click(cx, "home-clear-search");
    assert!(cx.debug_bounds("home-recent").is_some());
    // Escape empties the search before it leaves.
    cx.simulate_input("json");
    keys(cx, "escape");
    assert!(at_home(&studio, cx));
    keys(cx, "escape");
    assert!(!at_home(&studio, cx));
}

#[gpui::test]
fn home_and_help_disclose_the_fixed_attachment_condition(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "designer-home");
    click(cx, "home-templates");
    for (locale, condition, effect, heading) in [
        (
            Locale::En,
            "fixed Boolean",
            "No file is read",
            "Open an example",
        ),
        (
            Locale::Vi,
            "Boolean cố định",
            "không đọc tệp",
            "Mở quy trình mẫu",
        ),
    ] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        let home = tree(cx);
        assert!(home.contains(condition) && home.contains(effect));
        click(cx, "home-help");
        let help = tree(cx);
        assert!(help.contains(condition) && help.contains(effect));
        assert!(help.contains(heading));
        keys(cx, "escape");
    }
}

#[gpui::test]
fn settings_and_help_open_over_home_and_give_it_back(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "designer-home");
    for (index, id) in [(2, "home-settings"), (3, "home-help")] {
        click(cx, id);
        studio.read_with(cx, |s, _| assert!(s.settings.is_some() && s.home.is_some()));
        keys(cx, "escape");
        studio.read_with(cx, |s, _| assert!(s.settings.is_none() && s.home.is_some()));
        cx.update(|w, c| {
            let home = studio.read(c).home.as_ref().unwrap();
            assert!(home.places[index].is_focused(w), "{id}");
        });
    }
}

#[gpui::test]
fn a_file_given_to_the_program_opens_at_once(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Given.lwflow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.start_with(path.clone(), w, c));
    settle(cx);
    assert!(at_home(&studio, cx) && cx.debug_bounds("home-problem").is_some());
    std::fs::write(&path, include_bytes!("../samples/start-bill.lwflow")).unwrap();
    studio.update_in(cx, |s, w, c| s.start_with(path.clone(), w, c));
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.home.is_none() && s.document.path() == Some(path.as_path()));
    });
}

/// Every part has its room, in both widths, languages and at large text.
#[gpui::test]
fn home_fits_every_window(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let dir = tempfile::tempdir().unwrap();
    let long = format!("{}.lwflow", "Hóa đơn của quý cuối năm ".repeat(6));
    keep(&studio, cx, &dir.path().join(long));
    know(&studio, cx, &dir.path().join("Gone.lwflow"));
    click(cx, "designer-home");
    for (width, height) in [(1440., 900.), (900., 600.), (640., 430.)] {
        for locale in Locale::ALL {
            for scale in [1., 1.5] {
                cx.update(|_, c| c.set_global(StudioHeaderTestScale(scale)));
                studio.update(cx, |s, c| {
                    s.locale = locale;
                    c.notify();
                });
                cx.simulate_resize(size(px(width), px(height)));
                settle(cx);
                let at = format!("{width}x{height} {locale:?} {scale}");
                let panel = cx.debug_bounds("home-panel").unwrap();
                assert!(
                    panel.right() <= px(width) && panel.bottom() <= px(height),
                    "{at}"
                );
                for id in [
                    "home-new",
                    "home-open",
                    "home-recent",
                    "home-row-told-1",
                    "home-row-find-1",
                    "home-row-forget-1",
                    "home-first-0",
                    "home-first-4",
                    "home-templates",
                ] {
                    let part = cx.debug_bounds(id).unwrap_or_else(|| panic!("{at}: {id}"));
                    assert!(
                        part.left() >= panel.left() && part.right() <= panel.right(),
                        "{at}: {id} {part:?} in {panel:?}"
                    );
                }
                let help = cx.debug_bounds("home-help").unwrap();
                assert!(
                    help.bottom() <= panel.top() && help.right() <= px(width),
                    "{at}"
                );
            }
        }
    }
}

#[gpui::test]
fn removing_a_file_asks_nothing_about_unsaved_work(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.execute(palette::Command::Duplicate, w, c));
    know(&studio, cx, &dir.path().join("Gone.lwflow"));
    click(cx, "designer-home");
    click(cx, "home-row-forget-1");
    assert!(!cx.has_pending_prompt() && at_home(&studio, cx));
    studio.read_with(cx, |s, _| assert!(s.recent_workflows.is_empty()));
}

#[gpui::test]
fn escape_and_tab_keep_the_keyboard_after_a_search(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    for name in ["Alpha.lwflow", "Beta.lwflow", "Gamma.lwflow"] {
        keep(&studio, cx, &dir.path().join(name));
    }
    click(cx, "designer-home");
    // The page of the templates draws no rows once the words are gone.
    click(cx, "home-templates");
    keys(cx, "ctrl-k");
    cx.simulate_input("alpha");
    keys(cx, "down");
    assert_eq!(at(&studio, cx), "card 0");
    keys(cx, "escape");
    assert_eq!(at(&studio, cx), "search");
    // One match is left, whatever row was the last one.
    click(cx, "home-workflows");
    keys(cx, "ctrl-k down down down down ctrl-k");
    cx.simulate_input("beta");
    settle(cx);
    let row = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let studio = studio.read(c);
            let row = studio.home_rows(&studio.home_query(c)).remove(0);
            let home = studio.home.as_ref().unwrap();
            home.stop(&row, c).row.is_focused(w)
        })
    };
    for _ in 0..8 {
        if row(cx) {
            break;
        }
        keys(cx, "tab");
    }
    assert!(row(cx), "Tab reaches the only row");
    // Enter opens the one thing that the words found.
    keys(cx, "ctrl-k enter");
    assert!(!at_home(&studio, cx));
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.document.path(),
            Some(dir.path().join("Beta.lwflow").as_path())
        );
    });
}

#[gpui::test]
fn files_that_do_not_open_say_so_and_offer_no_run(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    let broken = dir.path().join("Broken.lwflow");
    std::fs::write(&broken, "{").unwrap();
    know(&studio, cx, &broken);
    let newer = dir.path().join("Newer.lwflow");
    let bytes = include_str!("../samples/start-bill.lwflow");
    std::fs::write(&newer, bytes.replace("\"version\": 1", "\"version\": 9001")).unwrap();
    know(&studio, cx, &newer);
    click(cx, "designer-home");
    settle(cx);
    let text = tree(cx);
    assert!(text.contains("Broken, Can't be opened"), "{text}");
    assert!(text.contains("Newer, Can only be viewed"), "{text}");
    for index in [1, 2] {
        let row = cx.update(|_, c| {
            let studio = studio.read(c);
            let row = studio.home_rows("").remove(index);
            studio.home.as_ref().unwrap().stop(&row, c).row.clone()
        });
        cx.update(|w, c| w.focus(&row, c));
        settle(cx);
        // One that does not open can still leave the list.
        for (button, there) in [("run", false), ("find", false), ("forget", index == 2)] {
            let id: &'static str = format!("home-row-{button}-{index}").leak();
            assert_eq!(cx.debug_bounds(id).is_some(), there, "{id}");
        }
    }
}

#[gpui::test]
fn the_logo_leads_home_from_results_and_not_from_a_run(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.run_in_memory(None, w, c));
    settle(cx);
    let done = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.last_report().is_some());
    if !done(cx) {
        click(cx, "designer-home");
        assert!(!at_home(&studio, cx), "Stop stays in reach");
    }
    for _ in 0..40 {
        settle(cx);
        cx.executor().advance_clock(Duration::from_millis(50));
    }
    assert!(done(cx));
    click(cx, "designer-home");
    assert!(at_home(&studio, cx));
    studio.read_with(cx, |s, _| assert!(s.in_memory.is_none()));
    keys(cx, "escape");
    assert!(!at_home(&studio, cx));
}

#[gpui::test]
fn a_message_that_comes_on_home_shows_there(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    studio.update(cx, |s, c| {
        s.set_status("An older message", true);
        c.notify();
    });
    settle(cx);
    click(cx, "designer-home");
    assert!(
        cx.debug_bounds("home-problem").is_none(),
        "that one is known"
    );
    studio.update(cx, |s, c| {
        s.set_status("The file changed on disk", true);
        c.notify();
    });
    settle(cx);
    assert!(tree(cx).contains("The file changed on disk"));
    click(cx, "home-problem-close");
    assert!(cx.debug_bounds("home-problem").is_none());
}

#[gpui::test]
fn a_new_workflow_and_closing_offer_to_save(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Bills.lwflow");
    let (studio, cx) = mount(app, (1440., 900.));
    keep(&studio, cx, &path);
    let on_disk = std::fs::read(&path).unwrap();
    let edit = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            let first = s.document.editable().unwrap().document().body()[0]
                .id()
                .clone();
            s.document.editable_mut().unwrap().selected = Some(first);
            s.execute(palette::Command::Duplicate, w, c);
            assert!(s.document.editable().unwrap().is_dirty());
        });
        settle(cx);
    };
    studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
    settle(cx);
    edit(cx);

    keys(cx, "ctrl-n");
    let (question, detail) = cx.pending_prompt().unwrap();
    assert!(question.starts_with("Save Bills"), "{question}");
    assert_eq!(detail, "Your last changes are not saved yet.");
    cx.simulate_prompt_answer("Cancel");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(path.as_path()));
        assert!(s.document.editable().unwrap().is_dirty());
    });
    assert_eq!(std::fs::read(&path).unwrap(), on_disk);

    keys(cx, "ctrl-n");
    cx.simulate_prompt_answer("Save");
    settle(cx);
    assert_ne!(std::fs::read(&path).unwrap(), on_disk);
    studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().document().body().is_empty());
    });
    // Without changes there is nothing to ask.
    let open = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
        settle(cx);
    };
    open(cx);
    keys(cx, "ctrl-n");
    assert!(!cx.has_pending_prompt());

    // Closing keeps the changes too, on the same answer.
    open(cx);
    let before = std::fs::read(&path).unwrap();
    edit(cx);
    let closes = studio.update_in(cx, |s, w, c| s.should_close(w, c));
    assert!(!closes, "it asks first");
    cx.simulate_prompt_answer("Save");
    cx.run_until_parked();
    assert_ne!(std::fs::read(&path).unwrap(), before);
    assert!(cx.windows().is_empty(), "and then the window goes");
}

/// A save that does not happen keeps the window and what is in it. An empty
/// search for an action does not stand in the way of the answer.
#[gpui::test]
fn closing_waits_for_the_file_and_an_empty_search_does_not_stop_it(cx: &mut TestAppContext) {
    let (studio, cx) = mount(cx, (1000., 700.));
    keys(cx, "ctrl-n");
    settle(cx);
    let change = |cx: &mut VisualTestContext| {
        keys(cx, "a");
        settle(cx);
        cx.simulate_input("log");
        keys(cx, "enter");
        cx.simulate_input("Kept");
        keys(cx, "enter");
        assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
        keys(cx, "a");
        settle(cx);
        assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
    };
    change(cx);
    assert!(!studio.update_in(cx, |s, w, c| s.should_close(w, c)));
    cx.simulate_prompt_answer("Save");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "a new workflow asks where");
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1, "no file, so the window stays");
    assert!(studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
}

/// Run means the workflow of the row, never the one that was open before.
#[gpui::test]
fn a_run_from_home_needs_the_workflow_that_was_asked_for(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("Gone.lwflow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.execute(palette::Command::Duplicate, w, c));
    know(&studio, cx, &gone);
    click(cx, "designer-home");
    studio.update_in(cx, |s, w, c| {
        s.open_from_home(gone.clone(), Act::Run(Seen::default()), w, c);
    });
    settle(cx);
    assert!(cx.has_pending_prompt());
    // The question is still there when Home is left.
    studio.update_in(cx, |s, w, c| s.leave_home(w, c));
    settle(cx);
    cx.simulate_prompt_answer("Don't save");
    settle(cx);
    studio.read_with(cx, |s, _| assert!(s.in_memory.is_none()));
}

/// Data can hold words that are not applied yet.
#[gpui::test]
fn home_waits_until_data_is_closed(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.open_variables(w, c));
    settle(cx);
    studio.update_in(cx, |s, w, c| s.open_home(w, c));
    settle(cx);
    assert!(!at_home(&studio, cx));
    studio.read_with(cx, |s, _| assert!(s.variables.is_some()));
    keys(cx, "escape");
    studio.update_in(cx, |s, w, c| s.open_home(w, c));
    settle(cx);
    assert!(at_home(&studio, cx));
}

fn plain_workflow(dir: &Path, name: &str) -> PathBuf {
    let dir = dir.to_string_lossy();
    let dir = Path::new(dir.strip_prefix(r"\\?\").unwrap_or(&dir));
    let nested = dir
        .join("a".repeat(90))
        .join("b".repeat(90))
        .join("c".repeat(90));
    std::fs::create_dir_all(&nested).unwrap();
    let path = nested.join(format!("{name}.lwflow"));
    std::fs::write(&path, include_bytes!("../samples/start-bill.lwflow")).unwrap();
    path
}

fn tick(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    settle(cx);
}

#[gpui::test]
fn slow_open_keeps_home_working_and_can_be_cancelled(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let slow = plain_workflow(dir.path(), "Slow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_disk = Duration::from_secs(2);
        s.open_home(w, c);
        s.request_open(slow, w, c);
    });
    settle(cx);
    assert!(cx.debug_bounds("open-disk-notice").is_none());
    assert!(at_home(&studio, cx));
    keys(cx, "escape");
    assert!(!at_home(&studio, cx));
    tick(cx, Duration::from_millis(310));
    click(cx, "open-disk-action");
    tick(cx, Duration::from_secs(3));
    assert!(cx.debug_bounds("open-disk-notice").is_none());
    assert!(studio.read_with(cx, |s, _| s.document.path().is_none()));
}

#[gpui::test]
fn a_second_open_wins_over_a_slow_open(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let slow = plain_workflow(dir.path(), "Slow");
    let fast = plain_workflow(dir.path(), "Fast");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_disk = Duration::from_secs(2);
        s.request_open(slow, w, c);
    });
    settle(cx);
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_disk = Duration::ZERO;
        s.request_open(fast, w, c);
    });
    tick(cx, Duration::from_secs(3));
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.title()),
        "Fast.lwflow"
    );
}

#[gpui::test]
fn slow_open_asks_again_when_the_draft_changes(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let slow = plain_workflow(dir.path(), "Slow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.execute(palette::Command::Duplicate, w, c);
        s.fake_slow_disk = Duration::from_secs(2);
        s.request_open(slow, w, c);
    });
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Don't save");
    settle(cx);
    studio.update_in(cx, |s, w, c| s.execute(palette::Command::Duplicate, w, c));
    tick(cx, Duration::from_secs(2));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.document.path().is_none()
        && s.document.editable().unwrap().is_dirty()));
}

#[gpui::test]
fn slow_open_deadline_offers_try_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let slow = plain_workflow(dir.path(), "Slow");
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_disk = Duration::from_secs(30);
        s.request_open(slow, w, c);
    });
    settle(cx);
    tick(cx, Duration::from_secs(10));
    assert!(studio.read_with(cx, |s, _| s.document.path().is_none()
        && matches!(s.opening, Some(ui_disk::Opening::Retry { .. }))));
    let accessibility = tree(cx);
    assert!(accessibility.contains("Try again"), "{accessibility}");
    studio.update(cx, |s, _| s.fake_slow_disk = Duration::ZERO);
    click(cx, "open-disk-action");
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.title()),
        "Slow.lwflow"
    );
}

#[gpui::test]
fn open_timeout_dismisses_with_escape_and_close_button(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = plain_workflow(dir.path(), "Slow");
    let (studio, cx) = mount(app, (1440., 900.));
    for keyboard in [true, false] {
        let outcome = Rc::new(Cell::new(None));
        let recorded = outcome.clone();
        studio.update_in(cx, |s, w, c| {
            s.fake_slow_disk = Duration::from_secs(30);
            w.focus(&s.focus, c);
            s.load_recent_or_file(path.clone(), None, w, c, move |s, result, w, _| {
                assert!(s.focus.is_focused(w));
                recorded.set(Some(result));
            });
        });
        settle(cx);
        tick(cx, Duration::from_secs(10));
        assert!(tree(cx).contains("Dismiss the open notice"));
        if keyboard {
            cx.update(|w, c| w.focus(&studio.read(c).open_notice_focus.clone(), c));
            keys(cx, "escape");
        } else {
            click(cx, "close-open-disk-notice");
        }
        assert_eq!(outcome.get(), Some(ui_disk::Outcome::Cancelled));
        assert!(cx.debug_bounds("open-disk-notice").is_none());
        tick(cx, Duration::from_secs(20));
        assert!(studio.read_with(cx, |s, _| s.document.path().is_none()));
    }
}

#[gpui::test]
fn a_hanging_recent_preview_does_not_delay_other_cards(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let slow = plain_workflow(dir.path(), "Slow");
    let first = plain_workflow(dir.path(), "First");
    let last = plain_workflow(dir.path(), "Last");
    let (studio, cx) = mount(app, (1440., 900.));
    for path in [&first, &slow, &last] {
        know(&studio, cx, path);
    }
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_preview = Some((slow.clone(), Duration::from_secs(30)));
        s.start_at_home(w, c);
    });
    settle(cx);
    studio.read_with(cx, |s, _| {
        let home = s.home.as_ref().unwrap();
        assert!(home.facts.contains_key(&first));
        assert!(home.facts.contains_key(&last));
        assert!(!home.facts.contains_key(&slow));
        assert!(s.home_rows("").contains(&Row::File(slow.clone())));
    });
    tick(cx, Duration::from_secs(10));
    assert!(studio.read_with(cx, |s, _| {
        !s.home.as_ref().unwrap().facts.contains_key(&slow)
    }));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn mounted_home_shelf(app: &mut TestAppContext) {
    let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") else {
        return;
    };
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let files = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1366., 720.));
    keep_runs(&studio, cx, files.path());
    let samples = [
        (
            "Orders by shop",
            "Đơn theo cửa hàng",
            include_bytes!("../samples/start-orders.lwflow").as_slice(),
        ),
        (
            "Clean order codes",
            "Làm sạch mã đơn hàng",
            include_bytes!("../samples/start-order-code.lwflow").as_slice(),
        ),
        (
            "Days remaining",
            "Số ngày còn lại",
            include_bytes!("../samples/start-due-date.lwflow").as_slice(),
        ),
        (
            "Invoice total",
            "Tính tổng hóa đơn",
            include_bytes!("../samples/start-bill.lwflow").as_slice(),
        ),
        (
            "Read JSON",
            "Đọc JSON",
            include_bytes!("../samples/start-json.lwflow").as_slice(),
        ),
        (
            "Each item",
            "Duyệt danh sách",
            include_bytes!("../samples/start-list.lwflow").as_slice(),
        ),
    ];
    for locale in Locale::ALL {
        studio.update_in(cx, |s, w, c| {
            s.take_home();
            s.recent_workflows.clear();
            s.locale = locale;
            s.start_at_home(w, c);
        });
        for stage in ["first", "home"] {
            if stage == "home" {
                let now = preferences::now();
                studio.update_in(cx, |s, w, c| {
                    s.take_home();
                    for i in (0..200).rev() {
                        let (en, vi, bytes) = samples[i % samples.len()];
                        let title = if locale == Locale::En { en } else { vi };
                        let name = if i < 6 {
                            title.to_owned()
                        } else {
                            format!("{title} {i:03}")
                        };
                        let path = files.path().join(format!("{name}.lwflow"));
                        if i != 8 {
                            std::fs::write(&path, bytes).unwrap();
                        }
                        let day = match i {
                            0..=4 => 0,
                            5..=28 => 2,
                            _ => 12,
                        };
                        s.change_recents(
                            RecentEdit::Visit(&path, now - day * 86_400_000_000 - i as u64, None),
                            c,
                        );
                    }
                    let began = std::time::Instant::now();
                    s.start_at_home(w, c);
                    eprintln!(
                        "Home {} entries, open returned in {:?}",
                        s.recent_workflows.len(),
                        began.elapsed()
                    );
                });
            }
            for (width, height) in [(1366, 720), (1920, 1080)] {
                cx.simulate_resize(size(px(width as f32), px(height as f32)));
                for (theme, dark) in [("light", false), ("dark", true)] {
                    studio.update(cx, |s, c| {
                        s.apply_theme(dark, c);
                        c.notify()
                    });
                    for _ in 0..4 {
                        settle(cx);
                        cx.executor().advance_clock(PATIENCE);
                    }
                    let image = cx.update(|w, _| w.render_to_image()).unwrap();
                    image
                        .save(
                            Path::new(&dir)
                                .join(format!("{stage}-{}-{theme}-{width}.png", locale.code())),
                        )
                        .unwrap();
                }
            }
        }
    }
}
