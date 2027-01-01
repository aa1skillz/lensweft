//! Whatever starts a run, saves the file or closes the window takes the words
//! that stand in the form of the chosen step, or stays and says why not.
use super::palette::Command as Cmd;
use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::json;
use std::time::Duration;

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.run_until_parked();
}

/// A saved file with two Log message steps. The first one is chosen, and " x"
/// is typed after its message, which the file does not know yet.
fn typing(
    app: &mut TestAppContext,
    locale: Locale,
) -> (Entity<Studio>, &mut VisualTestContext, tempfile::TempDir) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.simulate_accessibility_activation();
    let log = |id: &str, message: &str| {
        json!({"id":id,"kind":"action","action":"system.log","version":1,"outputs":{},
            "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":message}}}})
    };
    let flow = json!({
        "schema_version":1,"workflow_id":"two_logs","name":"Synthetic","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":[],
        "body":[log("first", "North"), log("second", "South")]
    });
    let Ok(OpenedWorkflow::Editable(flow)) = decode(&serde_json::to_vec(&flow).unwrap()) else {
        panic!("two messages stay editable");
    };
    let folder = tempfile::tempdir().unwrap();
    let mut draft = Draft::new(flow);
    draft.save_as(&folder.path().join("two.lwflow")).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = locale;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        c.notify();
    });
    frame(cx);
    let card = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()["node-first"].bounds.get()
    });
    cx.simulate_click(card.center(), Modifiers::default());
    frame(cx);
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    cx.simulate_input(" x");
    frame(cx);
    assert_eq!(message(&studio, cx), "North");
    (studio, cx, folder)
}

fn message(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    studio.read_with(cx, |s, _| first_message(s.document.editable().unwrap()))
}

fn first_message(draft: &Draft) -> String {
    let Some(Node::Action { action, .. }) = draft.node(&Id::new("first").unwrap()) else {
        panic!("an action");
    };
    match action {
        Action::Log { message } => message.clone(),
        Action::Catalog(_) => panic!("a message"),
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector);
    let at = at.unwrap_or_else(|| panic!("{selector} is on the screen"));
    cx.simulate_click(at.center(), Modifiers::default());
    frame(cx);
}

/// Go on with Tab, as somebody does without a mouse, until `there`.
fn tab_to(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    there: impl Fn(&Studio) -> gpui::FocusHandle,
) {
    for _ in 0..200 {
        if studio.update_in(cx, |s, w, _| there(s).is_focused(w)) {
            return;
        }
        cx.simulate_keystrokes("tab");
        frame(cx);
    }
    panic!("Tab never comes there");
}

/// What somebody hears about the control that has the keyboard.
fn focused(cx: &mut VisualTestContext) -> String {
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let node = { tree["gpui_focus"].as_str() }.map(|at| &tree["nodes"][at]);
    node.and_then(|node| node["aria"]["label"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn from_the_commands(cx: &mut VisualTestContext, words: &str) {
    cx.simulate_keystrokes("ctrl-k");
    frame(cx);
    cx.simulate_input(words);
    frame(cx);
    cx.simulate_keystrokes("enter");
}

/// Every way to start a run, by what somebody does.
type Way = (&'static str, fn(&Entity<Studio>, &mut VisualTestContext));
const RUNS: [Way; 12] = [
    ("Tab to Run, then Enter", |s, cx| {
        tab_to(s, cx, |s| s.runtime_run_trigger.clone());
        cx.simulate_keystrokes("enter");
    }),
    ("Tab to Run, then Space", |s, cx| {
        tab_to(s, cx, |s| s.runtime_run_trigger.clone());
        cx.simulate_keystrokes("space");
    }),
    ("a press on Run", |_, cx| click(cx, "runtime-v1-run")),
    ("Ctrl+F5", |_, cx| cx.simulate_keystrokes("ctrl-f5")),
    ("the menu beside Run, all steps", |_, cx| {
        click(cx, "run-menu-trigger");
        click(cx, "run.all");
    }),
    ("the menu beside Run by key", |s, cx| {
        tab_to(s, cx, |s| s.run_menu_trigger.clone());
        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.simulate_keystrokes("home enter");
    }),
    ("the Commands list, run", |_, cx| {
        from_the_commands(cx, "run all");
    }),
    ("Ctrl+F10, up to here", |_, cx| {
        cx.simulate_keystrokes("ctrl-f10");
    }),
    ("the menu beside Run, up to here", |_, cx| {
        click(cx, "run-menu-trigger");
        click(cx, "run.up_to");
    }),
    ("F10, step by step", |_, cx| cx.simulate_keystrokes("f10")),
    ("the menu beside Run, step by step", |_, cx| {
        click(cx, "run-menu-trigger");
        click(cx, "run.step_by_step");
    }),
    ("the Commands list, step by step", |_, cx| {
        from_the_commands(cx, "step by step");
    }),
];

#[gpui::test]
fn every_way_to_run_runs_the_words_in_the_form(app: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (way, run) in RUNS {
        let (studio, cx, _folder) = typing(app, Locale::En);
        let runs = studio.read_with(cx, |s, _| s.in_memory_generation);
        run(&studio, cx);
        frame(cx);
        let started = studio.read_with(cx, |s, _| s.in_memory_generation != runs);
        let text = message(&studio, cx);
        let undo = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().editor().undo_depth()
        });
        if !started || text != "North x" || undo != 1 {
            wrong.push(format!(
                "{way}: started {started}, {text:?}, {undo} undo steps"
            ));
            continue;
        }
        if way.contains("step by step") {
            continue;
        }
        // What the run wrote, not only what the workflow says.
        let begun = std::time::Instant::now();
        while studio.read_with(cx, |s, _| s.results.is_none()) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{way}: no end");
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(50));
            frame(cx);
        }
        let logged = studio.read_with(cx, |s, _| s.results.as_ref().unwrap().logged());
        let all: &[&str] = if way.contains("up to here") {
            &["North x"]
        } else {
            &["North x", "South"]
        };
        if logged != all {
            wrong.push(format!("{way}: the run wrote {logged:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn no_way_to_run_starts_with_an_empty_field_and_the_form_says_why(app: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (way, run) in RUNS {
        // Nothing can be pressed while the form holds what cannot be kept.
        let (studio, cx, _folder) = typing(app, Locale::Vi);
        cx.simulate_keystrokes("ctrl-a backspace");
        frame(cx);
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (s.in_memory_generation, draft.workflow_bytes())
        });
        if way.contains("Tab to") || way.contains("by key") {
            let to = |s: &Studio| match way.contains("by key") {
                true => s.run_menu_trigger.clone(),
                false => s.runtime_run_trigger.clone(),
            };
            studio.update_in(cx, |s, w, c| w.focus(&to(s), c));
            frame(cx);
            cx.simulate_keystrokes(if way.ends_with("Space") {
                "space"
            } else {
                "enter"
            });
            if way.contains("by key") {
                frame(cx);
                cx.simulate_keystrokes("home enter");
            }
        } else if way.contains("menu") {
            click(cx, "run-menu-trigger");
        } else if way.contains("Commands") {
            // The list does not open, or the next words would go into it.
            cx.simulate_keystrokes("ctrl-k");
            assert!(studio.read_with(cx, |s, _| s.palette.is_none()), "{way}");
        } else {
            run(&studio, cx);
        }
        frame(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let same = before == (s.in_memory_generation, draft.workflow_bytes());
            let picker = s.picker.as_ref().filter(|_| s.shows_step_form());
            let says = picker.is_some_and(|picker| picker.error.is_some());
            if !same || !says || s.in_memory.is_some() {
                wrong.push(format!("{way}: same {same}, says why {says}"));
            }
        });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn save_in_the_menu(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let at = studio.read_with(cx, |s, _| {
        let entries = s.menu_entries(Menu::File);
        entries.iter().position(|entry| *entry == Cmd::Save)
    });
    cx.simulate_keystrokes("home");
    for _ in 0..at.expect("Save is in the menu") {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
}

#[gpui::test]
fn every_way_to_save_takes_the_words_in_the_form(app: &mut TestAppContext) {
    let saves: [Way; 7] = [
        ("Ctrl+S", |_, cx| cx.simulate_keystrokes("ctrl-s")),
        ("a press on Save", |_, cx| click(cx, "file.save")),
        ("Tab to Save, then Enter", |_, cx| {
            for _ in 0..200 {
                if focused(cx).starts_with("Save workflow") {
                    break;
                }
                cx.simulate_keystrokes("tab");
                frame(cx);
            }
            assert!(focused(cx).starts_with("Save workflow"));
            cx.simulate_keystrokes("enter");
            // A button acts when the key is let go.
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }),
        ("the workflow menu", |s, cx| {
            click(cx, "file-trigger");
            save_in_the_menu(s, cx);
        }),
        ("the workflow menu by key", |s, cx| {
            tab_to(s, cx, |s| s.file_trigger.clone());
            cx.simulate_keystrokes("enter");
            frame(cx);
            save_in_the_menu(s, cx);
        }),
        ("the Commands list", |_, cx| {
            from_the_commands(cx, "save workflow")
        }),
        ("closing the window", |_, cx| {
            assert!(!cx.simulate_close(), "a change that is not saved asks");
            frame(cx);
            cx.simulate_prompt_answer(Locale::En.label(SAVE));
        }),
    ];
    let mut wrong = Vec::new();
    for (way, save) in saves {
        let (studio, cx, folder) = typing(app, Locale::En);
        save(&studio, cx);
        cx.run_until_parked();
        let saved = std::fs::read(folder.path().join("two.lwflow")).unwrap();
        let Ok(OpenedWorkflow::Editable(saved)) = decode(&saved) else {
            panic!("{way}: the file opens again");
        };
        let text = first_message(&Draft::new(saved));
        if text != "North x" {
            wrong.push(format!("{way}: the file says {text:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
