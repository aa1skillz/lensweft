use super::*;
use crate::studio::bind_keys;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};
use std::path::PathBuf;

fn flow(body: Value) -> Value {
    json!({
        "schema_version":1,"workflow_id":"browse","name":"Synthetic","revision":4,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"path_in","name":"Path in","type":"FilePath","scope":"input"},
            {"id":"file_a","name":"File A","type":"FilePath","scope":"local"},
            {"id":"files_a","name":"Files A","type":"List","scope":"local"}
        ],
        "body":body
    })
}

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            w.simulate_next_frame(app);
        });
    }
}

fn window(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    (studio, cx)
}

fn mount(studio: &Entity<Studio>, cx: &mut VisualTestContext, wire: &Value, locale: Locale) {
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap() else {
        panic!("editable fixture");
    };
    let mut draft = Draft::new(flow);
    if wire["body"][0].is_object() {
        draft.selected = Some(Id::new("step").unwrap());
    }
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, c);
        w.activate_window();
        w.focus(&s.search_trigger, c);
        c.notify();
    });
    frame(cx);
}

/// Insert from the Actions picker, the way a step is added.
fn insert(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &'static str) {
    studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
    cx.simulate_keystrokes("a");
    cx.simulate_input(id);
    frame(cx);
    let selector: &'static str = format!("picker-{id}").leak();
    click(cx, selector);
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Value, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            serde_json::from_slice(&draft.workflow_bytes()).unwrap(),
            draft.editor().undo_depth(),
        )
    })
}

fn form(studio: &Studio) -> &BindingForm {
    let Some(Picker {
        phase: Phase::Bindings(form),
        ..
    }) = &studio.picker
    else {
        panic!("no configuration form");
    };
    form
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    // The list starts with what runs. A search for another action offers it.
    if selector.starts_with("picker-")
        && cx.debug_bounds(selector).is_none()
        && let Some(offer) = cx.debug_bounds("picker-show-every")
    {
        cx.simulate_click(offer.center(), Default::default());
        frame(cx);
    }
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    frame(cx);
}

fn focus(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    pick: impl Fn(&BindingForm, &App) -> FocusHandle,
) {
    studio.update_in(cx, |s, w, c| {
        let form = form(s);
        w.focus(&pick(form, c), c);
        form.reveal_focus(w, c);
        c.notify();
    });
    frame(cx);
}

/// Reach the control with the real Tab order, then press it.
fn browse(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize, key: &str) {
    focus(studio, cx, |form, c| {
        form.rows[index].literal().unwrap().focus_handle(c)
    });
    cx.simulate_keystrokes("tab");
    frame(cx);
    cx.update(|w, app| {
        let form = form(studio.read(app));
        let focus = form.path_browse.focus(index, &form.rows[index]).unwrap();
        assert!(focus.is_focused(w), "Browse follows its text editor");
        assert!(focus.is_rendered(w));
    });
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

fn text(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize) -> String {
    studio.read_with(cx, |s, c| {
        form(s).rows[index]
            .literal()
            .unwrap()
            .read(c)
            .value()
            .to_owned()
    })
}

fn on_text(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize) -> bool {
    cx.update(|w, app| {
        form(studio.read(app)).rows[index]
            .literal()
            .unwrap()
            .focus_handle(app)
            .is_focused(w)
    })
}

fn note(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<(usize, String)> {
    studio.read_with(cx, |s, _| {
        form(s)
            .path_browse
            .note
            .as_ref()
            .map(|(row, note)| (*row, note.to_string()))
    })
}

fn pick(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize) -> Option<Pick> {
    studio.read_with(cx, |s, _| {
        form(s).path_browse.rows[index]
            .as_ref()
            .map(|browse| browse.pick)
    })
}

fn choose(cx: &mut VisualTestContext, index: usize, key: &'static str, studio: &Entity<Studio>) {
    focus(studio, cx, |form, _| form.rows[index].focus.clone());
    let held = studio.read_with(cx, |s, _| form(s).rows[index].index);
    cx.simulate_keystrokes(key);
    if studio.read_with(cx, |s, _| form(s).rows[index].index) == held {
        // Some choices are staged when the key is released.
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
        });
    }
    frame(cx);
    assert_ne!(studio.read_with(cx, |s, _| form(s).rows[index].index), held);
}

#[gpui::test]
fn copy_uses_an_open_and_a_save_dialog_and_applies_as_one_edit(app: &mut TestAppContext) {
    let (studio, cx) = window(app);
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("nguồn Đ.txt");
    let target = folder.path().join("đích.txt");
    std::fs::write(&source, b"kept").unwrap();
    for locale in [Locale::En, Locale::Vi] {
        mount(&studio, cx, &flow(json!([])), locale);
        let before = snapshot(&studio, cx);
        insert(&studio, cx, "file.copy");
        assert_eq!(pick(&studio, cx, 0), Some(Pick::Open(None)));
        assert_eq!(pick(&studio, cx, 1), Some(Pick::Save("file")));
        assert_eq!(pick(&studio, cx, 2), None);
        assert_eq!(pick(&studio, cx, 3), None);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());

        // Cancelling keeps the text and the focus where they were.
        browse(&studio, cx, 0, "enter");
        assert!(studio.read_with(cx, |s, _| s.file_busy));
        cx.simulate_path_prompt_response(|options| {
            assert!(options.files && !options.directories && !options.multiple);
            None
        });
        frame(cx);
        assert!(!studio.read_with(cx, |s, _| s.file_busy));
        assert_eq!(text(&studio, cx, 0), "");
        cx.update(|w, app| {
            let form = form(studio.read(app));
            let focus = form.path_browse.focus(0, &form.rows[0]).unwrap();
            assert!(focus.is_focused(w), "a cancelled dialog returns here");
        });

        browse(&studio, cx, 0, "space");
        cx.simulate_path_prompt_response(|_| Some(vec![source.clone()]));
        frame(cx);
        assert_eq!(text(&studio, cx, 0), source.to_str().unwrap());
        assert!(on_text(&studio, cx, 0));

        browse(&studio, cx, 1, "enter");
        assert!(cx.did_prompt_for_new_path() && !cx.did_prompt_for_paths());
        cx.simulate_new_path_selection(|_| Some(target.clone()));
        frame(cx);
        assert_eq!(text(&studio, cx, 1), target.to_str().unwrap());
        assert_eq!(note(&studio, cx), None);
        assert_eq!(snapshot(&studio, cx), before, "only Apply edits");

        // A second Save starts beside what is already typed.
        browse(&studio, cx, 1, "enter");
        cx.simulate_new_path_selection(|directory| {
            assert_eq!(directory, folder.path());
            None
        });
        frame(cx);
        assert_eq!(text(&studio, cx, 1), target.to_str().unwrap());

        choose(cx, 2, "space", &studio);
        choose(cx, 3, "space", &studio);
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        let (saved, depth) = snapshot(&studio, cx);
        assert_eq!(depth, before.1 + 1);
        assert_eq!(
            saved["body"][0]["inputs"]["source"],
            json!({"kind":"literal","value":{"type":"FilePath","value":source}})
        );
        assert_eq!(
            saved["body"][0]["inputs"]["destination"],
            json!({"kind":"literal","value":{"type":"FilePath","value":target}})
        );
        cx.simulate_keystrokes("ctrl-z");
        frame(cx);
        assert_eq!(snapshot(&studio, cx).0["body"], before.0["body"]);
        assert!(!target.exists(), "choosing a destination creates nothing");
        assert_eq!(std::fs::read(&source).unwrap(), b"kept");
    }
}

#[gpui::test]
fn a_reply_never_replaces_newer_text_or_reaches_another_form(app: &mut TestAppContext) {
    let (studio, cx) = window(app);
    mount(&studio, cx, &flow(json!([])), Locale::En);
    let before = snapshot(&studio, cx);
    insert(&studio, cx, "file.copy");
    browse(&studio, cx, 0, "enter");
    focus(&studio, cx, |form, c| {
        form.rows[0].literal().unwrap().focus_handle(c)
    });
    cx.simulate_input("typed meanwhile");
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/late")]));
    frame(cx);
    assert_eq!(text(&studio, cx, 0), "typed meanwhile");
    assert_eq!(
        note(&studio, cx),
        Some((0, Locale::En.label(CHANGED).to_string()))
    );
    assert!(cx.debug_bounds("path-browse-note").is_some());

    browse(&studio, cx, 0, "enter");
    studio.update_in(cx, |s, w, c| s.close_picker(w, c));
    frame(cx);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/late")]));
    frame(cx);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    insert(&studio, cx, "file.copy");
    assert_eq!(text(&studio, cx, 0), "");
    assert_eq!(note(&studio, cx), None);
    assert!(!studio.read_with(cx, |s, _| s.file_busy));
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn zip_adds_files_to_the_list_and_folders_use_a_folder_dialog(app: &mut TestAppContext) {
    let (studio, cx) = window(app);
    crate::studio::step_shown::one_field_at_a_time::turn_off();
    cx.simulate_resize(size(px(640.), px(480.)));
    mount(&studio, cx, &flow(json!([])), Locale::Vi);
    let before = snapshot(&studio, cx);
    insert(&studio, cx, "file.zip");
    assert!(cx.debug_bounds("chosen-file-0").is_none());
    assert_eq!(pick(&studio, cx, 0), Some(Pick::OpenMany(None)));
    assert_eq!(pick(&studio, cx, 1), Some(Pick::Save("archive.zip")));
    for (chosen, all) in [
        (&["/a b", "/ c\né"][..], &["/a b", "/ c\né"][..]),
        (&["/a b", "/d"], &["/a b", "/ c\né", "/d"]),
    ] {
        click(cx, "path-browse-0");
        cx.simulate_path_prompt_response(|options| {
            assert!(options.files && options.multiple && !options.directories);
            Some(chosen.iter().map(PathBuf::from).collect())
        });
        frame(cx);
        let listed: Vec<String> = serde_json::from_str(&text(&studio, cx, 0)).unwrap();
        assert_eq!(listed, all);
    }
    assert!(cx.debug_bounds("chosen-file-2").is_some());
    // The first file can move down (Tab skips its unavailable Move up).
    cx.simulate_keystrokes("tab");
    frame(cx);
    cx.update(|w, app| {
        assert!(
            form(studio.read(app))
                .path_browse
                .file_controls(0)
                .next()
                .unwrap()
                .is_focused(w)
        );
    });
    cx.simulate_keystrokes("space");
    frame(cx);
    let listed = |cx: &mut VisualTestContext| -> Vec<String> {
        serde_json::from_str(&text(&studio, cx, 0)).unwrap()
    };
    assert_eq!(listed(cx), ["/a b", "/ c\né", "/d"]);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
    });
    frame(cx);
    assert_eq!(listed(cx), ["/ c\né", "/a b", "/d"]);
    click(cx, "chosen-file-up-2");
    assert_eq!(listed(cx), ["/ c\né", "/d", "/a b"]);
    click(cx, "chosen-file-remove-1");
    assert_eq!(listed(cx), ["/ c\né", "/a b"]);
    assert_eq!(snapshot(&studio, cx), before);

    // An unexpected name is said, not refused.
    browse(&studio, cx, 1, "enter");
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/out.rar")));
    frame(cx);
    assert_eq!(text(&studio, cx, 1), "/out.rar");
    let (row, said) = note(&studio, cx).unwrap();
    assert!(row == 1 && said.contains(".zip"), "{said}");

    studio.update_in(cx, |s, w, c| s.close_picker(w, c));
    frame(cx);
    assert_eq!(snapshot(&studio, cx), before);
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    insert(&studio, cx, "file.list");
    assert_eq!(pick(&studio, cx, 0), Some(Pick::Folder));
    browse(&studio, cx, 0, "enter");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![PathBuf::from("/thư mục")])
    });
    frame(cx);
    assert_eq!(text(&studio, cx, 0), "/thư mục");
}

#[gpui::test]
fn merge_pdf_saves_the_displayed_file_order_as_one_edit(app: &mut TestAppContext) {
    let (studio, cx) = window(app);
    crate::studio::step_shown::one_field_at_a_time::turn_off();
    mount(&studio, cx, &flow(json!([])), Locale::En);
    let before = snapshot(&studio, cx);
    insert(&studio, cx, "pdf.merge");

    focus(&studio, cx, |form, _| {
        form.path_browse.focus(0, &form.rows[0]).unwrap().clone()
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && options.multiple && !options.directories);
        Some(["/first.pdf", "/second.pdf"].map(PathBuf::from).to_vec())
    });
    frame(cx);
    click(cx, "chosen-file-up-1");
    browse(&studio, cx, 1, "enter");
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/merged.pdf")));
    frame(cx);
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let (wire, undo) = snapshot(&studio, cx);
    assert_eq!(undo, 1);
    assert_eq!(
        wire["body"][0]["inputs"]["files"],
        json!({"kind":"literal","value":{"type":"List","value":[
            {"type":"FilePath","value":"/second.pdf"},
            {"type":"FilePath","value":"/first.pdf"}
        ]}})
    );

    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    assert!(cx.debug_bounds("chosen-file-0").is_some());
    assert!(cx.debug_bounds("chosen-file-1").is_some());
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&text(&studio, cx, 0)).unwrap(),
        ["/second.pdf", "/first.pdf"]
    );
    assert_eq!(snapshot(&studio, cx), (wire, undo));
    cx.simulate_keystrokes("escape");
    frame(cx);
    cx.simulate_keystrokes("ctrl-z");
    frame(cx);
    let (mut wire, undo) = snapshot(&studio, cx);
    wire["revision"] = before.0["revision"].clone();
    assert_eq!((wire, undo), before);
}

#[gpui::test]
fn a_saved_path_is_browsed_and_a_variable_has_no_dialog(app: &mut TestAppContext) {
    let (studio, cx) = window(app);
    let lit = |ty: &str, value: &str| json!({"kind":"literal","value":{"type":ty,"value":value}});
    let step = json!([{"id":"step","kind":"action","action":"file.write_text","version":1,
        "inputs":{"path":lit("FilePath","/old/note.txt"),"text":lit("Text","body"),
            "collision":lit("Text","fail_if_exists"),"encoding":lit("Text","utf-8")},
        "outputs":{"file":"file_a"}}]);
    mount(&studio, cx, &flow(step), Locale::En);
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        frame(cx);
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        frame(cx);
    }
    let before = snapshot(&studio, cx);
    studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert_eq!(pick(&studio, cx, 0), Some(Pick::Save("output.txt")));
    browse(&studio, cx, 0, "enter");
    cx.simulate_new_path_selection(|directory| {
        assert_eq!(directory, Path::new("/old"));
        Some(PathBuf::from("/new/note.txt"))
    });
    frame(cx);
    assert_eq!(text(&studio, cx, 0), "/new/note.txt");
    click(cx, "commit-insert");
    let (saved, depth) = snapshot(&studio, cx);
    let mut expected = before.0.clone();
    expected["revision"] = saved["revision"].clone();
    expected["body"][0]["inputs"]["path"] = lit("FilePath", "/new/note.txt");
    assert_eq!((saved, depth), (expected, before.1 + 1));

    studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert!(cx.debug_bounds("path-browse-0").is_some());
    focus(&studio, cx, |form, _| form.rows[0].focus.clone());
    cx.simulate_keystrokes("space");
    frame(cx);
    studio.read_with(cx, |s, _| {
        let form = form(s);
        assert!(form.rows[0].literal().is_none(), "bound to a data item");
        assert!(form.path_browse.focus(0, &form.rows[0]).is_none());
    });
    assert!(cx.debug_bounds("path-browse-0").is_none());
}

#[test]
fn a_choice_becomes_exact_text_or_is_refused() {
    let one = [PathBuf::from("/ a\t.csv ")];
    assert_eq!(
        staged(Pick::Open(None), "old", &one).ok().as_deref(),
        Some("/ a\t.csv ")
    );
    let many = Pick::OpenMany(None);
    let refused = |current: &str, chosen: &[PathBuf]| {
        Locale::En.label(staged(many, current, chosen).err().unwrap())
    };
    let invalid = Locale::En.label(LIST_INVALID);
    assert_eq!(refused("not a list", &one), invalid);
    assert_eq!(refused(r#"["/b","/b"]"#, &one), invalid);
    assert!(staged(many, r#"["/b"]"#, &one).is_ok());
    let crowd: Vec<_> = (0..129).map(|n| PathBuf::from(format!("/{n}"))).collect();
    assert_eq!(refused("", &crowd), Locale::En.label(LIST_TOO_LONG));
    assert!(staged(many, "[]", &one).is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let raw = PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', 0xff]));
        assert!(staged(Pick::Open(None), "", &[raw]).is_err());
    }
    let csv = Pick::Open(Some("csv"));
    assert!(unexpected_extension(csv, &[PathBuf::from("/A.CSV")], Locale::En).is_none());
    assert!(
        unexpected_extension(
            csv,
            &[PathBuf::from("/a.txt"), PathBuf::from("/a.TSV")],
            Locale::En
        )
        .is_none()
    );
    assert!(unexpected_extension(csv, &[PathBuf::from("/a.xlsx")], Locale::En).is_some());
    assert!(unexpected_extension(Pick::Folder, &[PathBuf::from("/a")], Locale::En).is_none());
}
