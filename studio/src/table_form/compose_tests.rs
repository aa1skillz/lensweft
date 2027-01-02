//! The form that puts a text together: words and values, how a date is written,
//! one edit, and a step that is there already.
use super::*;
use lensweft_editor::recipe::{DateStyle, Piece, Pieces};

fn opened(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    opened_after(app, locale, vec![], None)
}

fn trim(step: &str, to: &str) -> Value {
    json!({"kind": "action", "id": step, "action": "text.trim", "version": 1,
        "inputs": {"text": {"kind": "literal", "value": {"type": "Text", "value": " x "}}},
        "outputs": {"text": to}})
}

/// The form for a step after this one, in a workflow with these steps.
fn opened_after<'a>(
    app: &'a mut TestAppContext,
    locale: Locale,
    body: Vec<Value>,
    after: Option<&str>,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    exit(cx);
    // Wide enough for Properties in both languages.
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    let variable = |id: &str, name: &str, ty: &str, scope: &str| json!({"id": id, "name": name, "type": ty, "scope": scope});
    let wire = json!({"schema_version": 1, "workflow_id": "letter", "name": "Letter", "revision": 1,
    "resources": [], "subflows": [], "layout": {"positions": {}}, "body": body,
    "variables": [
        variable("who", "Customer", "Text", "input"),
        variable("count", "Orders", "Integer", "input"),
        variable("due", "Due date", "Date", "input"),
        variable("yes", "Paid", "Boolean", "input"),
        variable("note", "Note", "Text", "local"),
        variable("later", "Later", "Text", "local"),
        variable("never", "Never", "Text", "local"),
        variable("maybe", "Maybe", "Text", "local"),
    ]});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Letter", w, c);
        if let Some(after) = after {
            s.document.editable_mut().unwrap().selected = Some(id(after));
        }
    });
    settle(cx);
    picker(cx);
    cx.simulate_input(match locale {
        Locale::En => "Put text together",
        Locale::Vi => "Ghép văn bản",
    });
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("compose-0-text").is_some());
    (studio, cx)
}

fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<Piece>, String) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("the step is selected")
        };
        let bindings = node.bindings();
        let Some(lensweft_editor::Input::Json(setting)) = bindings.inputs.get("pieces") else {
            panic!("the pieces")
        };
        let pieces = Pieces::from_setting(setting).unwrap().pieces().to_vec();
        let result = &bindings.outputs["text"];
        let variables = draft.document().variables();
        let result = variables.iter().find(|one| one.id == *result).unwrap();
        (pieces, result.name.clone())
    })
}

fn revision(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> u64 {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().revision()
    })
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

#[gpui::test]
fn words_and_values_are_one_step_that_comes_back_as_it_was(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::Vi);
    let before = revision(&studio, cx);
    click(cx, APPLY);
    let nothing = "Hãy nhập chữ hoặc thêm một giá trị.";
    assert_eq!(problem(&studio, cx), Some((Some(0), nothing)));
    cx.simulate_input("Chào ");
    presses::press(cx, "compose-add-value");
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(1), "Chọn giá trị")));
    // Text, whole number and date; the Boolean is not offered.
    choose(&studio, cx, part(1, Part::Column), 0);
    presses::press(cx, "compose-end");
    cx.simulate_input(",");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("hạn ");
    presses::press(cx, "compose-add-value");
    choose(&studio, cx, part(3, Part::Column), 2);
    assert_eq!(revision(&studio, cx), before, "nothing is changed so far");
    assert_eq!(presses::apply(&studio, cx), None);
    let expected = vec![
        Piece::Typed("Chào ".into()),
        Piece::Text(id("who")),
        Piece::Typed(",\nhạn ".into()),
        Piece::Date(id("due"), DateStyle::DayFirst),
    ];
    assert_eq!(saved(&studio, cx), (expected.clone(), "văn bản".to_owned()));

    let title = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let step = draft.selected_node().unwrap();
        draft.localized_title(step, Locale::Vi).to_owned()
    });
    assert_eq!(title, "Ghép văn bản");
    let due = lens_uses(&studio, cx, "due");
    assert!(due.iter().any(|(_, reads, _)| *reads), "{due:?}");

    // The same step again, and Apply changes nothing in it.
    assert!(presses::closed(cx));
    click(cx, "saved-text-edit");
    let same = revision(&studio, cx);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx).0, expected);
    assert_eq!(revision(&studio, cx), same);

    // Two changes are one edit.
    click(cx, "saved-text-edit");
    choose(&studio, cx, part(3, Part::Reading), 0);
    presses::press(cx, "compose-1-remove");
    presses::press(cx, "compose-3-earlier");
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(
        saved(&studio, cx).0,
        [
            Piece::Typed("Chào ".into()),
            Piece::Date(id("due"), DateStyle::YearFirst),
            Piece::Typed(",\nhạn ".into()),
        ]
    );
    assert_eq!(revision(&studio, cx), same + 1);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(saved(&studio, cx).0, expected);
}

/// Only what is there for certain when the step runs can be chosen: not what a
/// later step makes, no step makes, or one side of an If makes.
#[gpui::test]
fn only_values_that_were_made_before_can_be_chosen(app: &mut TestAppContext) {
    let branch = json!({"kind": "if", "version": 2, "id": "if",
        "condition": {"kind": "literal", "value": {"type": "Boolean", "value": true}},
        "then": [trim("one", "maybe")], "else": []});
    let body = vec![trim("first", "note"), branch, trim("last", "later")];
    let (studio, cx) = opened_after(app, Locale::En, body, Some("if"));
    presses::press(cx, "compose-add-value");
    let offered = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let values = s.values_for_text(s.table_form().unwrap()).into_iter();
            values
                .map(|(id, ..)| id.as_str().to_owned())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(offered(cx), ["who", "count", "due", "note"]);
    choose(&studio, cx, part(1, Part::Column), 3);
    assert_eq!(presses::apply(&studio, cx), None);
    let wanted = vec![Piece::Text(id("note"))];
    assert_eq!(saved(&studio, cx).0, wanted);
    let steps: Vec<_> = body_ids(&studio, cx);
    assert_eq!((&*steps[1], &*steps[3]), ("if", "last"));

    // The saved step offers the same, and says what is wrong with another one.
    click(cx, "saved-text-edit");
    assert_eq!(offered(cx), ["who", "count", "due", "note"]);
    let before = revision(&studio, cx);
    cx.simulate_accessibility_activation();
    presses::press(cx, "compose-add-value");
    choose(&studio, cx, part(1, Part::Column), 0);
    for (lost, name) in [("never", "Never"), ("later", "Later"), ("maybe", "Maybe")] {
        studio.update(cx, |s, c| {
            let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
            form.compose_mut().unwrap().show_value(id(lost));
            c.notify();
        });
        settle(cx);
        assert!(cx.debug_bounds("compose-problem").is_some());
        click(cx, APPLY);
        let words = "No step before this one always makes this value. Choose another one.";
        assert_eq!(problem(&studio, cx), Some((Some(0), words)));
        let tree: Value =
            cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
        assert!(
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .map(|n| &n["aria"])
                .any(|a| a["role"] == "Alert"
                    && a["label"].as_str().is_some_and(|line| line.contains(name))),
            "{name}"
        );
        assert_eq!(revision(&studio, cx), before);
    }
    choose(&studio, cx, part(0, Part::Column), 0);
    assert!(cx.debug_bounds("compose-problem").is_none());
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(
        saved(&studio, cx).0,
        [Piece::Text(id("who")), Piece::Text(id("who"))]
    );
}

fn body_ids(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    let steps = body(studio, cx);
    let steps = steps.as_array().unwrap().iter();
    steps
        .map(|step| step["id"].as_str().unwrap().to_owned())
        .collect()
}

#[gpui::test]
fn a_text_without_parts_is_wrong_as_a_whole(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    presses::press(cx, "compose-0-remove");
    click(cx, APPLY);
    let nothing = "Type some text or add a value.";
    assert_eq!(problem(&studio, cx), Some((None, nothing)));
}

/// The text would read its own result.
#[gpui::test]
fn the_result_cannot_be_one_of_the_values(app: &mut TestAppContext) {
    let body = vec![trim("first", "note")];
    let (studio, cx) = opened_after(app, Locale::En, body, Some("first"));
    presses::press(cx, "compose-add-value");
    // Customer, Orders, Due date, Note.
    choose(&studio, cx, part(1, Part::Column), 3);
    choose(&studio, cx, Open::Result(0), 0);
    click(cx, APPLY);
    let own = "The text uses this data item. Choose another one for the result.";
    assert_eq!(
        form(&studio, cx, |form, _| form
            .problem
            .as_ref()
            .map(|p| p.words)),
        Some(own)
    );
    choose(&studio, cx, part(1, Part::Column), 1);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(
        saved(&studio, cx),
        (vec![Piece::Number(id("count"))], "Note".to_owned())
    );
}

/// Tab goes through every control in the order they show, at every size.
#[gpui::test]
fn every_control_of_a_text_is_reached_with_tab(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    presses::press(cx, "compose-add-value");
    choose(&studio, cx, part(1, Part::Column), 2);
    presses::press(cx, "compose-add-text");
    for (width, height) in SIZES {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let stops: Vec<_> = form(&studio, cx, |form, c| form.kind.blocks(c)).concat();
        assert_eq!(stops.len(), 11);
        cx.update(|w, c| w.focus(&stops[0], c));
        settle(cx);
        for (at, stop) in stops.iter().enumerate() {
            assert!(
                cx.update(|w, _| stop.is_focused(w) && stop.is_rendered(w)),
                "stop {at} at {width}x{height}"
            );
            cx.simulate_keystrokes("tab");
            settle(cx);
        }
    }
}

fn empty_error(app: &mut TestAppContext, locale: Locale, suffix: &str) {
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let (_studio, cx) = opened(app, locale);
    click(cx, APPLY);
    let line = cx.debug_bounds("compose-problem").unwrap();
    assert!(line.size.width >= px(240.), "{line:?}");
    if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
        cx.update(|w, _| w.render_to_image())
            .unwrap()
            .save(std::path::PathBuf::from(dir).join(format!("empty-{suffix}.png")))
            .unwrap();
    }
}

#[gpui::test]
fn empty_compose_error_en(app: &mut TestAppContext) {
    empty_error(app, Locale::En, "en");
}
#[gpui::test]
fn empty_compose_error_vi(app: &mut TestAppContext) {
    empty_error(app, Locale::Vi, "vi");
}
