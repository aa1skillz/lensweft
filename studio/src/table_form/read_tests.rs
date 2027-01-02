//! The form of Read CSV: the file, how it is written, and its rows.
use super::*;

fn open_read(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    open_read_with(
        app,
        locale,
        json!([{"id":"where","name":"Where","type":"FilePath","scope":"input"}]),
    )
}

fn open_read_with(
    app: &mut TestAppContext,
    locale: Locale,
    variables: Value,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    exit(cx);
    let wire = json!({"schema_version":1,"workflow_id":"read","name":"Read","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
        "variables":variables});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Read", w, c);
    });
    settle(cx);
    add_read(cx);
    (studio, cx)
}

#[gpui::test]
fn an_unset_table_chooser_starts_on_its_first_row_from_the_keyboard(app: &mut TestAppContext) {
    let (studio, cx) = open_read_with(
        app,
        Locale::En,
        json!([
            {"id":"orders","name":"Orders","type":"DataTable","scope":"local"},
            {"id":"backup","name":"Backup","type":"DataTable","scope":"local"},
        ]),
    );
    let before = studio.read_with(cx, |s, _| snapshot(s));
    let place = Open::Result(0);
    let field = form(&studio, cx, |form, _| form.field_focus(place).unwrap());
    cx.update(|window, cx| window.focus(&field, cx));
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(form(&studio, cx, |form, _| form.open), Some(place));
    cx.simulate_keystrokes("enter");
    settle(cx);
    form(&studio, cx, |form, _| {
        assert_eq!(form.open, None);
        assert_eq!(
            form.result[0].variable.as_ref().map(Id::as_str),
            Some("orders")
        );
    });
    cx.update(|window, _| assert!(field.is_focused(window)));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

fn add_read(cx: &mut VisualTestContext) {
    picker(cx);
    cx.simulate_input("csv.read");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("read-path").is_some());
}

/// The look at the file, its name for the table and then its rows each wait for
/// the one before.
fn wait(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.executor().advance_clock(Duration::from_millis(300));
        settle(cx);
    }
}

fn browse(cx: &mut VisualTestContext, path: &std::path::Path) {
    click(cx, "read-browse");
    assert!(cx.did_prompt_for_paths());
    let path = path.to_owned();
    cx.simulate_path_prompt_response(move |_| Some(vec![path]));
    cx.executor().allow_parking();
    wait(cx);
}

fn result_name(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    form(studio, cx, |form, c| {
        form.result[0].input.read(c).value().to_owned()
    })
}

fn total(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    form(studio, cx, |form, _| {
        let Some(shown) = form.preview.shown.as_ref() else {
            let why = match &form.preview.state {
                preview::State::None(words) => words.to_string(),
                preview::State::Working => "still working".into(),
                preview::State::Stopped(_) => "stopped".into(),
                preview::State::Files => "a file is asked for".into(),
                preview::State::Waiting | preview::State::Shown => "nothing is said".into(),
            };
            panic!("no rows: {why}");
        };
        shown.total.clone()
    })
}

fn waits(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    form(studio, cx, |form, _| match &form.preview.state {
        preview::State::None(words) => words.to_string(),
        _ => String::new(),
    })
}

/// Two files, one after the other, and a step on the first of them.
#[gpui::test]
fn a_chosen_file_shows_its_rows_and_gives_its_name_and_columns(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders_december.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\nA-2,20\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    wait(cx);
    assert_eq!(waits(&studio, cx), "Choose a file to see its rows here.");
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "2 rows, 2 columns");
    assert_eq!(first_row(&studio, cx), ["A-1", "1500"]);
    assert_eq!(result_name(&studio, cx), "Orders december");
    assert!(
        cx.debug_bounds("run-file-other-0").is_none(),
        "the field for the file is in the form"
    );
    assert_eq!(
        studio.read_with(cx, |s, _| snapshot(s)),
        before,
        "only a look"
    );

    assert_eq!(presses::apply(&studio, cx), None);
    settle(cx);
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!(after.2, before.2 + 1, "one Undo");
    let step = &body(&studio, cx)[0];
    assert_eq!(
        (&step["action"], &step["version"]),
        (&json!("csv.read"), &json!(1))
    );
    let inputs = step["inputs"].as_object().unwrap();
    assert_eq!(
        inputs.len(),
        1,
        "what the program does by itself is not saved"
    );
    assert_eq!(inputs["path"]["value"]["value"], path.to_str().unwrap());
    // The columns are known, so the next step can use them at once.
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    assert_eq!(count(&studio, cx), [Some(2), None, None, None]);
    exit(cx);
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().undo().unwrap()
    });
    assert_eq!(body(&studio, cx), json!([]));
}

/// Studio finds out how the file is written. What the user sets stays.
#[gpui::test]
fn the_separator_and_the_letters_are_found(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.csv");
    let text = "Name;City;Note\nAn;Hue;a\nBinh;Hanoi;b\nChi;Vinh;c\n";
    let wide: Vec<u8> = [0xFEFF]
        .into_iter()
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&path, wide).unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "3 rows, 3 columns");
    assert_eq!(first_row(&studio, cx), ["An", "Hue", "a"]);
    choose(&studio, cx, Open::Option(0), 0);
    wait(cx);
    assert_eq!(total(&studio, cx), "3 rows, 1 column", "as the user says");
    let plain = dir.path().join("b.csv");
    std::fs::write(&plain, "Name;City\nAn;Hue\n").unwrap();
    browse(cx, &plain);
    assert_eq!(
        total(&studio, cx),
        "1 row, 1 column",
        "the comma of the user stays"
    );
    assert!(
        cx.debug_bounds("read-note-0").is_some(),
        "and the form says so"
    );
    choose(&studio, cx, Open::Option(0), 1);
    wait(cx);
    assert_eq!(first_row(&studio, cx), ["An", "Hue"]);
    assert_eq!(presses::apply(&studio, cx), None);
    let inputs = body(&studio, cx)[0]["inputs"].take();
    assert_eq!(inputs["delimiter"]["value"]["value"], ";");
    assert!(inputs.get("encoding").is_none(), "{inputs}");
}

/// A path that was only typed is asked for, and one that is not whole refused.
#[gpui::test]
fn a_typed_path_waits_for_a_choice(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, APPLY);
    assert_eq!(
        problem(&studio, cx),
        Some((Some(0), "Choose the file to read."))
    );
    let input = form(&studio, cx, |form, c| form.kind.wrong_part(0, c).unwrap());
    cx.update(|w, _| assert!(input.is_focused(w)));
    cx.simulate_input("orders.csv");
    settle(cx);
    click(cx, APPLY);
    let (_, words) = problem(&studio, cx).unwrap();
    assert!(words.starts_with("Give the whole path"), "{words}");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(path.to_str().unwrap());
    cx.executor().allow_parking();
    wait(cx);
    assert!(form(&studio, cx, |form, _| form.preview.shown.is_none()));
    click(cx, "table-form-see-rows");
    wait(cx);
    assert_eq!(
        total(&studio, cx),
        "1 row, 2 columns",
        "the separator was found"
    );
    assert_eq!(presses::apply(&studio, cx), None);
}

/// The path can come from a variable, and then the run asks for it.
#[gpui::test]
fn the_path_can_come_from_a_variable(app: &mut TestAppContext) {
    let (studio, cx) = open_read(app, Locale::Vi);
    choose(&studio, cx, Open::File, 0);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(body(&studio, cx)[0]["inputs"]["path"]["id"], "where");
}

fn path_choices_fixture(
    app: &mut TestAppContext,
    saved: bool,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, if saved { Locale::Vi } else { Locale::En });
    exit(cx);
    let mut wire = json!({
        "schema_version":1,"workflow_id":"read","name":"Orders","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"input_file","name":"Orders file","type":"FilePath","scope":"input"},
            {"id":"computed","name":"Prepared path","type":"Text","scope":"output"},
            {"id":"local_file","name":"Picked local file","type":"FilePath","scope":"local"},
            {"id":"output_file","name":"Picked output file","type":"FilePath","scope":"output"},
            {"id":"text_input","name":"Raw text input","type":"Text","scope":"input"},
            {"id":"late_path","name":"Later path","type":"Text","scope":"output"},
            {"id":"branch_file","name":"Branch file","type":"FilePath","scope":"local"},
            {"id":"late_file","name":"Later file","type":"FilePath","scope":"output"},
            {"id":"unmade_file","name":"Unassigned file","type":"FilePath","scope":"local"},
            {"id":"rows","name":"Orders rows","type":"DataTable","scope":"output"}
        ],
        "body":[
            {"id":"choose_local","kind":"action","action":"system.choose_file","version":1,
             "inputs":{},"outputs":{"file":"local_file"}},
            {"id":"choose_output","kind":"action","action":"system.choose_file","version":1,
             "inputs":{},"outputs":{"file":"output_file"}},
            {"id":"branch","kind":"if","version":2,
             "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
             "then":[{"id":"choose_branch","kind":"action","action":"system.choose_file","version":1,
                      "inputs":{},"outputs":{"file":"branch_file"}}],"else":[]},
            {"id":"prepare","kind":"action","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"variable","id":"text_input"}},"outputs":{"text":"computed"}},
            {"id":"later","kind":"action","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"variable","id":"text_input"}},"outputs":{"text":"late_path"}},
            {"id":"choose_late","kind":"action","action":"system.choose_file","version":1,
             "inputs":{},"outputs":{"file":"late_file"}}
        ]
    });
    if saved {
        wire["body"].as_array_mut().unwrap().insert(
            4,
            json!({"id":"read","kind":"action","action":"csv.read","version":1,
                   "inputs":{"path":{"kind":"variable","id":"input_file"}},"outputs":{"table":"rows"}}),
        );
    }
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Orders", w, c);
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new(if saved { "read" } else { "prepare" }).unwrap());
        // Check the same insert/edit command against a detached Editor for each candidate.
        for (id, accepted) in [
            ("input_file", true),
            ("computed", true),
            ("local_file", true),
            ("output_file", true),
            ("text_input", false),
            ("late_path", false),
            ("branch_file", false),
            ("late_file", false),
            ("unmade_file", false),
            ("rows", false),
        ] {
            let document = draft.document();
            let (Action::Catalog(action), _) = read::read_action(
                vec![(
                    "path".to_owned(),
                    lensweft_editor::Input::Variable(Id::new(id).unwrap()),
                )],
                &[Id::new("rows").unwrap()],
                Vec::new(),
            )
            .unwrap() else {
                unreachable!();
            };
            let command = if saved {
                lensweft_editor::Command::SetBinding {
                    workflow: document.id().clone(),
                    revision: document.revision(),
                    node_id: Id::new("read").unwrap(),
                    binding: lensweft_editor::Binding::Catalog(action),
                }
            } else {
                lensweft_editor::Command::InsertAction {
                    slot: draft.target_after_selection().slot,
                    node_id: Id::new("read").unwrap(),
                    action: Action::Catalog(action),
                }
            };
            let mut editor = lensweft_editor::EditorSession::new(document.clone());
            assert_eq!(editor.dispatch(command).is_ok(), accepted, "{id}");
        }
    });
    settle(cx);
    if saved {
        cx.simulate_resize(size(px(1200.), px(760.)));
        settle(cx);
        click(cx, "saved-read-edit");
    } else {
        add_read(cx);
    }
    cx.simulate_resize(size(px(640.), px(480.)));
    settle(cx);
    if saved {
        // The panel of a small window is shown when it is asked for.
        click(cx, "saved-read-edit");
    }
    (studio, cx)
}

fn check_compact_read_settings(cx: &mut VisualTestContext) {
    let separator = cx.debug_bounds("read-separator").unwrap();
    let encoding = cx.debug_bounds("read-encoding").unwrap();
    let result = cx.debug_bounds("table-form-result").unwrap();
    let settings = cx.debug_bounds("table-form-settings").unwrap();
    assert_eq!(separator.top(), encoding.top());
    assert!(separator.right() < encoding.left());
    assert!(encoding.right() <= settings.right());
    assert!(result.top() > separator.bottom() && result.bottom() <= settings.bottom());
}

fn check_path_choices(cx: &mut VisualTestContext, expected: &[&str]) {
    cx.simulate_accessibility_activation();
    settle(cx);
    click(cx, "read-path-variable");
    assert!(cx.debug_bounds("dropdown-menu").is_some());
    let tree: Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let mut choices: Vec<_> = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .map(|node| &node["aria"])
        .filter(|aria| aria["role"] == "MenuItemRadio")
        .filter_map(|aria| aria["label"].as_str())
        .collect();
    choices.sort_unstable();
    assert_eq!(choices, expected);
    cx.simulate_keystrokes("escape");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
}

#[gpui::test]
fn add_read_path_picker_matches_editor_admission(app: &mut TestAppContext) {
    let (studio, cx) = path_choices_fixture(app, false);
    check_compact_read_settings(cx);
    check_path_choices(
        cx,
        &[
            "Orders file · Workflow input",
            "Picked local file · Earlier step result",
            "Picked output file · Earlier step result",
            "Prepared path · Earlier step result",
        ],
    );
    choose(&studio, cx, Open::File, 2);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(body(&studio, cx)[4]["inputs"]["path"]["id"], "local_file");
}

#[gpui::test]
fn saved_read_path_picker_matches_editor_admission(app: &mut TestAppContext) {
    let (studio, cx) = path_choices_fixture(app, true);
    let before = body(&studio, cx);
    check_compact_read_settings(cx);
    check_path_choices(
        cx,
        &[
            "Nhập đường dẫn",
            "Orders file · Đầu vào quy trình",
            "Picked local file · Kết quả bước trước",
            "Picked output file · Kết quả bước trước",
            "Prepared path · Kết quả bước trước",
        ],
    );
    choose(&studio, cx, Open::File, 3);
    assert_eq!(presses::apply(&studio, cx), None);
    let after = body(&studio, cx);
    assert_eq!(after[4]["inputs"]["path"]["id"], "output_file");
    assert_eq!(after[4]["outputs"], before[4]["outputs"]);
}

/// Everything fits and can be reached with Tab at every size.
#[gpui::test]
fn every_control_of_read_is_reached_with_tab(app: &mut TestAppContext) {
    let (studio, cx) = open_read(app, Locale::Vi);
    for (width, height) in SIZES.into_iter().chain([(352., 320.)]) {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let sheet = cx.debug_bounds("table-form").unwrap();
        let button = cx.debug_bounds("read-browse").unwrap();
        assert!(button.right() < sheet.right() && sheet.right() <= px(width));
        if width == 352. {
            let separator = cx.debug_bounds("read-separator").unwrap();
            let encoding = cx.debug_bounds("read-encoding").unwrap();
            assert_eq!(separator.left(), encoding.left());
            assert!(separator.bottom() < encoding.top());
        }
        let blocks = form(&studio, cx, |form, c| form.blocks(c));
        let mut stops: Vec<_> = blocks.into_iter().flatten().collect();
        cx.update(|w, _| stops.retain(|stop| stop.is_rendered(w)));
        assert!(stops.len() >= 5, "{}", stops.len());
        cx.update(|w, c| w.focus(&stops[0], c));
        settle(cx);
        for (at, stop) in stops.iter().enumerate() {
            assert!(cx.update(|w, _| stop.is_focused(w)), "stop {at} at {width}");
            cx.simulate_keystrokes("tab");
            settle(cx);
        }
    }
}

/// What was found in one file is not said of another one.
#[gpui::test]
fn another_path_forgets_what_was_found_in_the_file_before(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.csv"), dir.path().join("b.csv"));
    std::fs::write(&first, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &first);
    assert_eq!(total(&studio, cx), "1 row, 2 columns");
    assert_eq!(result_name(&studio, cx), "A");
    cx.simulate_keystrokes("ctrl-a");
    // As Windows copies a path.
    cx.simulate_input(&format!("\"{}\"", second.to_str().unwrap()));
    wait(cx);
    let asked = form(&studio, cx, |form, _| {
        let files = form.preview.files.as_ref().unwrap();
        files.controls().count()
    });
    assert_eq!(asked, 1, "to use this file, and no other one");
    assert_eq!(result_name(&studio, cx), "Table", "not of the first file");
    assert_eq!(presses::apply(&studio, cx), None);
    let inputs = body(&studio, cx)[0]["inputs"].take();
    assert_eq!(inputs["path"]["value"]["value"], second.to_str().unwrap());
    let names = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap().document();
        let names = draft.variables().iter().map(|one| one.name.clone());
        names.collect::<Vec<_>>()
    });
    assert_eq!(names, ["Where", "Table"], "not the name of the first file");
    assert!(inputs.get("delimiter").is_none(), "{inputs}");
}

/// The user saves the file again and chooses it again.
#[gpui::test]
fn the_same_file_chosen_again_is_read_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.csv");
    std::fs::write(&path, "Order\nA-1\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "1 row, 1 column");
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, "Order;Amount\nA-1;1500\nA-2;20\n").unwrap();
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "2 rows, 2 columns");
}

/// Apply does not go before the look at the file, and its name is there.
#[gpui::test]
fn apply_right_after_a_choice_has_the_name_and_waits_for_the_look(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    studio.update_in(cx, |s, w, c| {
        s.take_read_file(path.to_str().unwrap().to_owned(), w, c);
        let early = s.edit_with_read_form(w, c).unwrap_err();
        assert!(early.words.starts_with("Studio is still looking"));
    });
    assert_eq!(result_name(&studio, cx), "Orders");
    cx.executor().allow_parking();
    wait(cx);
    assert_eq!(presses::apply(&studio, cx), None);
    let inputs = body(&studio, cx)[0]["inputs"].take();
    assert_eq!(inputs["delimiter"]["value"]["value"], ";");
}

/// The steps before have nothing to do with the rows of a file.
#[gpui::test]
fn the_rows_do_not_wait_for_the_steps_before(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    exit(cx);
    let wire = json!({"schema_version":1,"workflow_id":"read","name":"Read","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"who","name":"Who","type":"Text","scope":"input"},
            {"id":"clean","name":"Clean","type":"Text","scope":"local"}],
        "body":[{"id":"trim","kind":"action","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"who"}},"outputs":{"text":"clean"}}]});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Read", w, c);
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("trim").unwrap());
    });
    settle(cx);
    add_read(cx);
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "1 row, 2 columns");
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(body(&studio, cx).as_array().unwrap().len(), 2);
}

/// "Use this file" takes a moment on a slow drive.
#[gpui::test]
fn apply_waits_while_a_confirmed_file_is_still_opening(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    cx.simulate_input(path.to_str().unwrap());
    cx.executor().allow_parking();
    wait(cx);
    studio.update_in(cx, |s, w, c| {
        let files = s.picker.as_ref().unwrap().table_form.as_ref().unwrap();
        let files = files.preview.files.as_ref().unwrap();
        let confirm = files.controls().next().unwrap().1.clone();
        s.open_run_file(&confirm, w, c);
        let early = s.edit_with_read_form(w, c).unwrap_err();
        assert!(early.words.starts_with("Studio is still looking"));
    });
    wait(cx);
    assert_eq!(presses::apply(&studio, cx), None);
    let inputs = body(&studio, cx)[0]["inputs"].take();
    assert_eq!(inputs["delimiter"]["value"]["value"], ";");
}

/// The last look was at the other file.
#[gpui::test]
fn apply_after_going_back_to_an_earlier_file_looks_at_it_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.csv"), dir.path().join("b.csv"));
    std::fs::write(&first, "Order;Amount\nA-1;1500\n").unwrap();
    std::fs::write(&second, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &first);
    browse(cx, &second);
    let back = |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
        let form = s.picker.as_ref().unwrap().table_form.as_ref().unwrap();
        let Kind::Read(read) = &form.kind else {
            unreachable!()
        };
        let input = read.path.input.clone();
        let first = first.to_str().unwrap();
        input.update(c, |input, c| input.restore_value(first, w, c));
        s.edit_with_read_form(w, c)
    };
    studio.update_in(cx, |s, w, c| {
        let early = back(s, w, c).unwrap_err();
        assert!(early.words.starts_with("Studio is still looking"));
    });
    wait(cx);
    assert_eq!(presses::apply(&studio, cx), None);
    let inputs = body(&studio, cx)[0]["inputs"].take();
    assert_eq!(inputs["path"]["value"]["value"], first.to_str().unwrap());
    assert_eq!(inputs["delimiter"]["value"]["value"], ";");
}

/// A look that failed is an end: the step can be added for a later run.
#[gpui::test]
fn a_file_that_cannot_be_read_does_not_hold_apply(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.csv");
    std::fs::write(&path, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    std::fs::remove_file(&path).unwrap();
    browse(cx, &path);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(body(&studio, cx).as_array().unwrap().len(), 1);
}

/// A file that takes long: what is read, a way to stop, and one to go on.
#[gpui::test]
fn a_long_look_can_be_stopped_and_started_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    cx.simulate_accessibility_activation();
    settle(cx);
    let hold = |cx: &mut VisualTestContext, long: Duration| {
        studio.update(cx, |s, _| {
            let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
            form.preview.hold = long;
        });
    };
    let says = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
    };
    assert!(cx.debug_bounds("table-form-waits").is_none());
    hold(cx, Duration::from_secs(20));
    browse(cx, &path);
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    assert!(says(cx, "Reading orders.csv"));
    assert!(!says(cx, "ends by itself"));
    cx.executor().advance_clock(Duration::from_secs(9));
    settle(cx);
    assert!(says(
        cx,
        "Reading orders.csv. It ends by itself if it takes too long."
    ));
    click(cx, "table-form-rows-stop");
    assert!(cx.debug_bounds("table-form-waits").is_none());
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    // The second half of a double click is not another press, and a new name
    // for the table is no reason to read the file.
    click(cx, "table-form-rows-stop");
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    let name = form(&studio, cx, |form, _| form.result[0].input.clone());
    cx.update(|w, c| w.focus(&name.focus_handle(c), c));
    cx.simulate_input("s");
    // The work that ends now says nothing.
    cx.executor().advance_clock(Duration::from_secs(20));
    settle(cx);
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    // Stopped at once, before the work begins and while the old one goes on.
    for ahead in [0, 300] {
        click(cx, "table-form-rows-stop");
        cx.executor()
            .advance_clock(Duration::from_millis(400 + ahead));
        settle(cx);
        assert!(cx.debug_bounds("table-form-waits").is_some(), "{ahead}");
        choose(&studio, cx, Open::Option(0), 1);
        settle(cx);
        click(cx, "table-form-rows-stop");
        cx.executor().advance_clock(Duration::from_secs(60));
        settle(cx);
        assert!(cx.debug_bounds("table-form-stopped").is_some(), "{ahead}");
        choose(&studio, cx, Open::Option(0), 0);
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(cx);
        click(cx, "table-form-rows-stop");
        cx.executor().advance_clock(Duration::from_secs(60));
        settle(cx);
        assert!(cx.debug_bounds("table-form-stopped").is_some(), "{ahead}");
    }
    hold(cx, Duration::ZERO);
    // The button acts when the key is let go.
    cx.simulate_keystrokes("enter");
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    wait(cx);
    assert_eq!(first_row(&studio, cx), ["A-1", "1500"]);
    assert!(cx.debug_bounds("table-form-stopped").is_none());
    assert!(cx.debug_bounds("table-form-waits").is_none());
    // The button is gone, and the rows have its keyboard.
    cx.update(|w, c| {
        let form = studio.read(c).table_form().unwrap();
        let rows = form.preview.rows().unwrap().focus_handle(c);
        assert!(rows.contains_focused(w, c));
    });
}

/// The user stops while a file that was chosen before is still being opened. It
/// arrives later, and nobody asked for its rows.
#[gpui::test]
fn a_file_that_opens_after_stop_does_not_start_the_look_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    cx.simulate_input(path.to_str().unwrap());
    cx.executor().allow_parking();
    wait(cx);
    studio.update_in(cx, |s, w, c| {
        let form = s.table_form().unwrap();
        let files = form.preview.files.as_ref().unwrap();
        let confirm = files.controls().next().unwrap().1.clone();
        s.open_run_file(&confirm, w, c);
        s.preview_begins(false, c);
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        assert_eq!(form.preview.files.as_ref().unwrap().opening().count(), 1);
        form.preview.halt();
    });
    wait(cx);
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    let opening = form(&studio, cx, |form, _| {
        form.preview.files.as_ref().unwrap().opening().count()
    });
    assert_eq!(opening, 0, "it is there for the next look");
    // The step can be added with what Studio found in the file, and a file that
    // the user picks now shows its rows.
    browse(cx, &path);
    assert_eq!(total(&studio, cx), "1 row, 2 columns");
}

/// Windows repeats a key half a second after it went down, or later.
#[gpui::test]
fn a_held_key_on_stop_does_not_start_the_look_again(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    studio.update(cx, |s, _| {
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        form.preview.hold = Duration::from_secs(20);
    });
    browse(cx, &path);
    for key in ["enter", "space"] {
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(cx);
        assert!(cx.debug_bounds("table-form-waits").is_some(), "{key}");
        let press = form(&studio, cx, |form, _| form.preview.press.clone());
        cx.update(|w, c| w.focus(&press, c));
        settle(cx);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        for at in 0..4 {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: at > 0,
                prefer_character_input: false,
            });
            cx.executor().advance_clock(Duration::from_millis(500));
            settle(cx);
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
        assert!(cx.debug_bounds("table-form-stopped").is_some(), "{key}");
        cx.executor().advance_clock(Duration::from_secs(1));
        click(cx, "table-form-rows-stop");
    }
}

fn chosen_wire(studio: &Entity<Studio>, cx: &VisualTestContext) -> serde_json::Value {
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    serde_json::from_slice(&bytes).unwrap()
}

/// The form that added the step changes it, too, with one Undo.
#[gpui::test]
fn a_saved_step_opens_in_the_form_that_added_it(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("orders.csv"), dir.path().join("late.csv"));
    std::fs::write(&first, "Order;Amount\nA-1;1500\n").unwrap();
    std::fs::write(&second, "Order,Amount\nB-1,7\nB-2,8\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &first);
    assert_eq!(presses::apply(&studio, cx), None);
    let before = chosen_wire(&studio, cx);
    settle(cx);
    assert!(presses::closed(cx), "{before}");

    // Nothing is another one: the step is the same after Apply.
    click(cx, "saved-read-edit");
    wait(cx);
    assert_eq!(total(&studio, cx), "1 row, 2 columns");
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(chosen_wire(&studio, cx)["body"], before["body"]);

    // Another file is written another way, and goes to the same table.
    click(cx, "saved-read-edit");
    wait(cx);
    browse(cx, &second);
    assert_eq!(total(&studio, cx), "2 rows, 2 columns");
    assert_eq!(first_row(&studio, cx), ["B-1", "7"]);
    assert_eq!(presses::apply(&studio, cx), None);
    let after = chosen_wire(&studio, cx);
    let (old, new) = (&before["body"][0], &after["body"][0]);
    assert_eq!(after["body"].as_array().unwrap().len(), 1);
    assert_eq!(new["id"], old["id"]);
    assert_eq!(new["outputs"], old["outputs"]);
    assert_eq!(after["variables"], before["variables"]);
    let path = second.to_str().unwrap();
    assert_eq!(new["inputs"]["path"]["value"]["value"], path);
    assert!(new["inputs"].get("delimiter").is_none(), "{new}");
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(chosen_wire(&studio, cx)["body"], before["body"]);
}

/// The step that is edited is still seen, and the canvas goes back after that.
#[gpui::test]
fn the_form_stands_beside_the_step(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let (studio, cx) = open_read(app, Locale::En);
    browse(cx, &path);
    assert_eq!(presses::apply(&studio, cx), None);
    for (width, height) in [(1920., 1080.), (1440., 900.), (1200., 760.)] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        assert!(presses::closed(cx), "only the step at {width}");
        click(cx, "saved-read-edit");
        wait(cx);
        let form = cx.debug_bounds("table-form").unwrap();
        let card = studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            let id = s.document.editable().unwrap().selected.clone().unwrap();
            controls[&format!("node-{}", id.as_str())].bounds.get()
        });
        assert!(card.right() <= form.left(), "{width}: {card:?} {form:?}");
        assert!(
            card.left() >= px(0.) && card.top() >= px(0.),
            "{width}: {card:?} {form:?}"
        );
        cx.simulate_keystrokes("escape");
        wait(cx);
        assert!(presses::closed(cx));
        // The keyboard is with the steps again.
        cx.update(|w, c| assert!(!studio.read(c).step_form_has_keys(w, c), "{width}"));
    }
}

fn read_switch_fixture(
    app: &mut TestAppContext,
    locale: Locale,
    view: View,
    bounds: (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    cx.simulate_accessibility_activation();
    exit(cx);
    let steps = ["read-one", "read-two"].map(|id| {
        let label = if id == "read-one" {
            "Read CSV 1"
        } else {
            "Read CSV 2"
        };
        json!({"id":id,"kind":"action","label":label,"action":"csv.read","version":1,
            "inputs":{"path":{"kind":"variable","id":"path"}},
            "outputs":{"table":format!("{id}-rows")}})
    });
    let wire = json!({"schema_version":1,"workflow_id":"switch-steps","name":"Orders","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"path","name":"CSV path","type":"FilePath","scope":"input"},
                     {"id":"read-one-rows","name":"First rows","type":"DataTable","scope":"local"},
                     {"id":"read-two-rows","name":"Second rows","type":"DataTable","scope":"local"}],
        "body":[&steps[0],&steps[1],&json!({"id":"finish","kind":"stop","version":1})]});
    cx.simulate_resize(size(px(bounds.0), px(bounds.1)));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            fresh_document(&serde_json::to_vec(&wire).unwrap()),
            "Orders",
            w,
            c,
        );
        let draft = s.document.editable_mut().unwrap();
        draft.view = view;
        draft.selected = Some(Id::new("read-one").unwrap());
        c.notify();
    });
    settle(cx);
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    assert_read_switch_step(&studio, cx, "read-one");
    cx.update(|w, c| assert!(studio.read(c).step_form_has_keys(w, c)));
    (studio, cx)
}

fn assert_read_switch_step(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) {
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            id
        );
        let saved = s.picker.as_ref().unwrap().saved_table.as_ref().unwrap();
        assert_eq!(saved.node_id.as_str(), id);
        let form = s.table_form().unwrap();
        assert!(matches!(form.kind, Kind::Read(_)));
    });
}

fn write_switch_path(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    path: &str,
) -> FocusHandle {
    let field = form(studio, cx, |f, c| {
        let Kind::Read(read) = &f.kind else {
            unreachable!()
        };
        read.path.input.focus_handle(c)
    });
    // Switch away from the variable binding through the path choice first.
    let typed = form(studio, cx, |f, _| match &f.kind {
        Kind::Read(read) => read.path.variable.is_none(),
        _ => false,
    });
    if !typed {
        choose(studio, cx, Open::File, 1);
    }
    cx.update(|w, c| w.focus(&field, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(path);
    settle(cx);
    assert!(cx.update(|w, _| field.is_focused(w)));
    field
}

fn prompt_for_switch(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("form-leave-question").is_some()
}

#[gpui::test]
fn form_switch_read_clean_flowchart_and_steps_keep_history(app: &mut TestAppContext) {
    for view in [View::Flowchart, View::Steps] {
        let (studio, cx) = read_switch_fixture(app, Locale::En, view, (1440., 900.));
        let (wire, history, depth, _) = studio.read_with(cx, |s, _| snapshot(s));
        press_step_for_switch(&studio, cx, "read-one");
        assert_read_switch_step(&studio, cx, "read-one");
        assert!(!prompt_for_switch(cx));
        press_step_for_switch(&studio, cx, "read-two");
        assert_read_switch_step(&studio, cx, "read-two");
        assert!(!prompt_for_switch(cx));
        let (after, head, count, _) = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!((after, head, count), (wire, history, depth));
    }
}

#[gpui::test]
fn form_switch_read_protects_an_explicit_default_separator(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Steps, (1440., 900.));
    assert!(
        chosen_wire(&studio, cx)["body"][0]["inputs"]
            .get("delimiter")
            .is_none()
    );
    choose(&studio, cx, Open::Option(0), 1);
    choose(&studio, cx, Open::Option(0), 0);
    press_step_for_switch(&studio, cx, "read-two");
    assert!(
        prompt_for_switch(cx),
        "the explicitly chosen comma still changes the saved step"
    );
    click(cx, APPLY);
    assert_read_switch_step(&studio, cx, "read-two");
    assert_eq!(
        chosen_wire(&studio, cx)["body"][0]["inputs"]["delimiter"]["value"]["value"],
        ","
    );
}

#[gpui::test]
fn form_switch_read_keep_escape_then_discard(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::Vi, View::Steps, (1280., 720.));
    let before = studio.read_with(cx, |s, _| snapshot(s));
    let focus = write_switch_path(&studio, cx, "/orders.csv");
    press_step_for_switch(&studio, cx, "read-two");
    assert!(prompt_for_switch(cx));
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Giữ thay đổi cho Read CSV 1?"), "{tree}");
    assert!(cx.update(|w, c| studio.read(c).picker.as_ref().unwrap().cancel.is_focused(w)));
    click(cx, "form-keep");
    assert!(cx.update(|w, _| focus.is_focused(w)));
    assert!(!prompt_for_switch(cx));
    press_step_for_switch(&studio, cx, "read-two");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!prompt_for_switch(cx));
    assert!(cx.update(|w, _| focus.is_focused(w)));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    press_step_for_switch(&studio, cx, "read-two");
    click(cx, "form-discard");
    assert_read_switch_step(&studio, cx, "read-two");
    let (after, history, depth, _) = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after, history, depth), (before.0, before.1, before.2));
}

#[gpui::test]
fn form_switch_read_refuses_then_applies_as_one_undo(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Flowchart, (1440., 900.));
    let before = studio.read_with(cx, |s, _| snapshot(s));
    let focus = write_switch_path(&studio, cx, "orders.csv");
    press_step_for_switch(&studio, cx, "read-two");
    click(cx, APPLY);
    assert!(prompt_for_switch(cx));
    assert!(cx.update(|w, _| focus.is_focused(w)));
    assert!(form(&studio, cx, |f, _| f.problem.is_some()));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    write_switch_path(&studio, cx, "/orders.csv");
    click(cx, APPLY);
    assert_read_switch_step(&studio, cx, "read-two");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s).2), before.2 + 1);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    let restored = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!(restored.2, before.2);
    let nodes = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["body"].clone();
    assert_eq!(nodes(&restored.0), nodes(&before.0));
}

#[gpui::test]
fn form_switch_read_blank_blocked_and_properties(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Flowchart, (1440., 900.));
    let blank = studio.read_with(cx, |s, _| {
        let bounds = s.clear_view();
        point(bounds.left() + px(18.), bounds.center().y)
    });
    let bar = point(px(400.), px(24.));
    // A step that is only looked at stands in nobody's way.
    cx.simulate_click(bar, Modifiers::default());
    settle(cx);
    assert!(cx.debug_bounds("form-blocked").is_none());
    write_switch_path(&studio, cx, "/orders.csv");
    cx.simulate_click(bar, Modifiers::default());
    settle(cx);
    assert!(cx.debug_bounds("form-blocked").is_some());
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Apply or cancel first."));
    assert_read_switch_step(&studio, cx, "read-one");
    click(cx, "cancel-insert");
    cx.simulate_click(blank, Modifiers::default());
    settle(cx);
    assert!(presses::closed(cx));
    assert!(cx.update(|w, c| studio.read(c).focus.is_focused(w)));

    // The empty canvas takes the choice away.
    studio.update_in(cx, |s, w, c| {
        assert!(s.document.editable().unwrap().selected.is_none());
        s.document.editable_mut().unwrap().selected = Some(Id::new("read-one").unwrap());
        s.edit_step(w, c);
    });
    settle(cx);
    write_switch_path(&studio, cx, "/orders.csv");
    cx.simulate_click(blank, Modifiers::default());
    settle(cx);
    assert!(prompt_for_switch(cx));
    click(cx, "form-discard");
    assert!(presses::closed(cx));
    // The empty canvas takes the choice away.
    studio.update_in(cx, |s, w, c| {
        assert!(s.document.editable().unwrap().selected.is_none());
        s.document.editable_mut().unwrap().selected = Some(Id::new("read-one").unwrap());
        s.edit_step(w, c);
    });
    settle(cx);
    press_step_for_switch(&studio, cx, "finish");
    assert!(presses::closed(cx));
    assert!(cx.update(|w, c| {
        let studio = studio.read(c);
        assert_eq!(
            studio
                .document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            "finish"
        );
        studio.show_panel(Panel::Properties, w)
            && studio.canvas_controls.borrow()["node-finish"]
                .focus
                .is_focused(w)
    }));
}

#[gpui::test]
fn form_switch_read_ignores_inferred_separator(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("orders.csv");
    std::fs::write(&file, "Order;Amount\nA-1;1500\n").unwrap();
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Steps, (1440., 900.));
    exit(cx);
    studio.update_in(cx, |s, w, c| {
        let mut wire: Value =
            serde_json::from_slice(&s.document.editable().unwrap().workflow_bytes()).unwrap();
        wire["body"][0]["inputs"]["path"] =
            json!({"kind":"literal","value":{"type":"FilePath","value":file}});
        s.replace_document(
            fresh_document(&serde_json::to_vec(&wire).unwrap()),
            "Orders",
            w,
            c,
        );
        let draft = s.document.editable_mut().unwrap();
        draft.view = View::Steps;
        draft.selected = Some(Id::new("read-one").unwrap());
        s.edit_step(w, c);
    });
    settle(cx);
    browse(cx, &file);
    assert!(form(&studio, cx, |f, c| {
        f.kind.config(f.place.locale, c).ok().is_some_and(|config| {
            matches!(config, Config::Read(inputs) if inputs.iter().any(|(_, input)| matches!(input, lensweft_editor::Input::Text(delimiter) if delimiter == ";")))
        })
    }));
    press_step_for_switch(&studio, cx, "read-two");
    assert_read_switch_step(&studio, cx, "read-two");
}

#[gpui::test]
fn form_switch_read_keeps_the_form_during_a_return_drag_and_blocked_press(
    app: &mut TestAppContext,
) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Flowchart, (1440., 900.));
    let blank = studio.read_with(cx, |s, _| {
        let b = s.clear_view();
        point(b.left() + px(18.), b.center().y)
    });
    write_switch_path(&studio, cx, "/orders.csv");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: blank,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    for position in [blank + point(px(32.), px(0.)), blank] {
        cx.simulate_event(gpui::MouseMoveEvent {
            position,
            pressed_button: Some(gpui::MouseButton::Left),
            modifiers: Modifiers::default(),
        });
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: blank,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    settle(cx);
    assert_read_switch_step(&studio, cx, "read-one");
    assert!(!prompt_for_switch(cx));
    press_step_for_switch(&studio, cx, "read-two");
    cx.simulate_click(point(px(16.), px(24.)), Modifiers::default());
    settle(cx);
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Answer the question first."));
    assert!(!tree.contains("Apply or cancel first."));
    assert!(prompt_for_switch(cx));
}

#[gpui::test]
fn form_switch_read_scrolls_to_a_step_outside_the_viewport(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Steps, (1440., 900.));
    exit(cx);
    studio.update_in(cx, |s, w, c| {
        let mut wire: Value =
            serde_json::from_slice(&s.document.editable().unwrap().workflow_bytes()).unwrap();
        let body = wire["body"].as_array_mut().unwrap();
        let second = body.remove(1);
        body.extend((0..30).map(|at| json!({"kind":"stop","version":1,"id":format!("step-{at}")})));
        body.push(second);
        s.replace_document(
            fresh_document(&serde_json::to_vec(&wire).unwrap()),
            "Orders",
            w,
            c,
        );
        let draft = s.document.editable_mut().unwrap();
        draft.view = View::Steps;
        draft.selected = Some(Id::new("read-one").unwrap());
        s.edit_step(w, c);
    });
    settle(cx);
    let (position, before) =
        studio.read_with(cx, |s, _| (s.scroll.bounds().center(), s.scroll.offset()));
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-10000.))),
        ..Default::default()
    });
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.scroll.offset().y < before.y));
    press_step_for_switch(&studio, cx, "read-two");
    assert_read_switch_step(&studio, cx, "read-two");
}

#[gpui::test]
fn form_switch_read_connection_is_not_blank_canvas(app: &mut TestAppContext) {
    let (studio, cx) = read_switch_fixture(app, Locale::En, View::Flowchart, (1440., 900.));
    write_switch_path(&studio, cx, "/orders.csv");
    let sheet = cx.debug_bounds("table-form").unwrap();
    let point = studio.read_with(cx, |s, _| {
        let graph = s.flow_graph(s.document.editable().unwrap());
        let controls = s.canvas_controls.borrow();
        graph
            .segments
            .iter()
            .flat_map(|segment| {
                let ((ax, ay), (bx, by)) = (segment.from, segment.to);
                (1..20).map(move |at| {
                    let t = at as f32 / 20.;
                    (ax + (bx - ax) * t, ay + (by - ay) * t)
                })
            })
            .filter_map(|position| s.world_to_screen(position))
            .find(|at| {
                s.clear_view().contains(at)
                    && !sheet.contains(at)
                    && !s.over_buttons(*at)
                    && !controls
                        .values()
                        .any(|control| control.drawn && control.bounds.get().contains(at))
            })
            .expect("a visible connector outside all cards and controls")
    });
    cx.simulate_click(point, Modifiers::default());
    settle(cx);
    assert_read_switch_step(&studio, cx, "read-one");
    assert!(cx.debug_bounds("form-blocked").is_some());
}

#[gpui::test]
fn mounted_w2_csv(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in crate::ui::form_controls::field::gallery::w2_locales() {
        csv_case(app, locale);
    }
}

fn csv_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(
        &path,
        "Order,City,Amount,State
A-1024,Hue,750,Paid
A-1025,Hanoi,320,Open
A-1026,Da Nang,880,Paid
A-1027,Hue,410,Open
A-1028,Hanoi,900,Paid
A-1029,Hue,760,Paid
A-1030,Hue,110,Open
A-1031,Hanoi,520,Paid
A-1032,Hue,680,Open
A-1033,Hanoi,90,Open
",
    )
    .unwrap();
    let (studio, cx) = open_read(app, locale);
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_scale_factor_change(1.);
    studio.update(cx, |s, c| {
        s.workbench.prefs[Side::Right as usize].open = true;
        s.workbench.prefs[Side::Right as usize].size = 340;
        c.notify();
    });
    let before = studio.read_with(cx, |s, _| snapshot(s));
    settle(cx);
    // The native headless platform has no system chooser. Admit the synthetic
    // path through the same handler as a completed dialog.
    studio.update_in(cx, |s, w, c| {
        s.take_read_file(path.to_str().unwrap().to_owned(), w, c);
    });
    cx.executor().allow_parking();
    wait(cx);
    assert_eq!(
        total(&studio, cx),
        locale.label(Msg::Source("10 rows, 4 columns", "10 hàng, 4 cột"))
    );
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    settle(cx);
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    crate::ui::form_controls::field::gallery::w2_frame(cx, ("read-csv", locale), |dark, cx| {
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        crate::ui::form_controls::field::gallery::draw(cx);
        cx.debug_bounds("table-form").unwrap()
    });
    assert!(cx.debug_bounds("read-file-tile").is_some());
    assert!(cx.debug_bounds("read-inline-sample").is_none());
}
