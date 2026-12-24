//! The form of Join, up to the question "which orders are not paid?".
use super::*;
use lensweft_editor::workflow::typed_join::{
    JoinCompare, RowsAlone, SeveralPartners, TypedJoin, saved_typed_join,
};

const ORDERS: &str =
    "Order,Customer,Amount\nA-1,North,1500\nA-2,South,20\nA-3,East,7\nA-4,West,3\n";
const PAYMENTS: &str =
    "Order,Amount,Paid on\nA-1 ,1500,2026-12-01\nA-4,3,2026-12-02\nB-9,5,2026-12-03\n";

/// Two steps that read a file each, with the columns of both known.
pub(super) fn two_files<'a>(
    app: &'a mut TestAppContext,
    dir: &std::path::Path,
    texts: [&str; 2],
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, Locale::En);
    exit(cx);
    let names = ["orders", "payments"];
    let paths = [0, 1].map(|at| {
        let path = dir.join(format!("{}.csv", names[at]));
        std::fs::write(&path, texts[at]).unwrap();
        path.to_str().unwrap().to_owned()
    });
    let mut wire: Value = serde_json::from_slice(INPUT).unwrap();
    wire["variables"] = json!([
        {"id":"orders","name":"Orders","type":"DataTable","scope":"local"},
        {"id":"payments","name":"Payments","type":"DataTable","scope":"local"},
    ]);
    let read = |at: usize| {
        json!({"id":format!("read_{}", names[at]),"kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":paths[at]}}},
        "outputs":{"table":names[at]}})
    };
    wire["body"] = json!([read(0), read(1)]);
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Payments", w, c);
    });
    for (name, path) in names.iter().zip(&paths) {
        studio.update(cx, |s, c| {
            let step = Id::new(&format!("read_{name}")).unwrap();
            s.document.editable_mut().unwrap().selected = Some(step.clone());
            s.learn_file_columns(&step, Some(path.clone()), c);
        });
        settle(cx);
    }
    (studio, cx)
}

fn open_join(cx: &mut VisualTestContext) {
    picker(cx);
    click(cx, "picker-join-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

/// The rows of each pile, by its name.
fn piles(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<(&'static str, usize)> {
    form(studio, cx, |form, _| {
        let shown = form.preview.shown.as_ref().expect("rows are shown");
        let piles = shown.piles.iter();
        piles.map(|pile| (pile.name, pile.count)).collect()
    })
}

fn notes(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    form(studio, cx, |form, _| {
        let notes = form.preview.shown.iter().flat_map(|shown| &shown.notes);
        notes.map(ToString::to_string).collect()
    })
}

fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> TypedJoin {
    studio.read_with(cx, |s, _| {
        let body = s.document.editable().unwrap().document().body();
        let found = body.iter().find_map(|node| match node {
            Node::Action {
                action: Action::Catalog(node),
                ..
            } => saved_typed_join(node),
            _ => None,
        });
        found.expect("a Join of version 2")
    })
}

fn pair(key: usize, part: PairPart) -> Open {
    Open::Pair(key, part)
}

/// The whole way: two files, one form, and the orders without a payment in a
/// table of their own.
#[gpui::test]
fn the_orders_without_a_payment_are_one_press_away(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    open_join(cx);
    wait(cx);
    form(&studio, cx, |form, _| {
        let join = form.join().unwrap();
        assert_eq!(join.sources().map(Id::as_str), ["orders", "payments"]);
        // The column that both have is the first guess.
        assert!(join.pairs[0].columns.iter().all(Option::is_some));
        assert!(join.chooses, "Amount is there already");
    });
    // The space behind "A-1 " does not count until the user says so.
    assert_eq!(piles(&studio, cx), [("Result", 4), ("No match", 2)]);
    assert_eq!(
        notes(&studio, cx),
        ["1 row of Payments matches no row of Orders."]
    );
    assert_eq!(
        first_row(&studio, cx),
        ["A-1", "North", "1500", "2026-12-01"]
    );
    click(cx, "table-form-alone");
    settle(cx);
    assert_eq!(first_row(&studio, cx), ["A-2", "South", "20"]);
    click(cx, "pair-0-spaces");
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 4), ("No match", 3)]);
    click(cx, "pair-0-spaces");
    click(cx, "join-leave-out");
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 2), ("No match", 2)]);
    assert_eq!(
        studio.read_with(cx, |s, _| snapshot(s)),
        before,
        "only a look"
    );

    click(cx, APPLY);
    let join = saved(&studio, cx);
    assert_eq!(join.alone, RowsAlone::LeaveOut);
    assert_eq!(join.several, SeveralPartners::Refuse);
    assert_eq!(join.columns.as_ref().map(Vec::len), Some(1));
    let tables = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let variables = draft.document().variables().iter();
        variables.map(|v| v.name.clone()).collect::<Vec<_>>()
    });
    assert_eq!(
        tables,
        ["Orders", "Payments", "Joined rows", "Rows with no match"]
    );
    // One Undo takes the step and its two tables back.
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().undo().unwrap()
    });
    assert_eq!(body(&studio, cx).as_array().unwrap().len(), 2);
    let left = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().variables().len()
    });
    assert_eq!(left, 2);
}

/// An order that is paid twice stops the step, and the form says which setting
/// answers that.
#[gpui::test]
fn several_matches_name_the_setting_that_answers_them(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let twice = "Order,Paid on\nA-1,2026-12-01\nA-1,2026-12-05\n";
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, twice]);
    open_join(cx);
    wait(cx);
    form(&studio, cx, |form, _| {
        let preview::State::None(words) = &form.preview.state else {
            panic!("the step would stop")
        };
        assert!(words.contains("When several rows match"));
        assert!(!form.join().unwrap().chooses, "no name is there twice");
    });
    click(cx, "join-first");
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 4), ("No match", 3)]);
    click(cx, "join-every");
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 5), ("No match", 3)]);
}

/// Each side of a number or a date is read in its own way.
#[gpui::test]
fn two_tables_can_write_one_day_in_two_ways(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let left = "Sent,Item\n31/12/2026,Pen\n01/12/2026,Ink\n";
    let right = "Day,Truck\n2026-12-31,Blue\nsoon,Red\n";
    let (studio, cx) = two_files(app, dir.path(), [left, right]);
    open_join(cx);
    wait(cx);
    // Nothing is guessed when no name is the same.
    form(&studio, cx, |form, _| {
        assert!(form.preview.shown.is_none());
        assert_eq!(form.join().unwrap().pairs[0].columns, [None, None]);
    });
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(0), "Choose a column")));
    choose(&studio, cx, pair(0, PairPart::Column(0)), 0);
    choose(&studio, cx, pair(0, PairPart::Column(1)), 0);
    // Two texts, four numbers, then the days: yyyy-MM-dd, dd/MM/yyyy.
    let row = form(&studio, cx, |_, _| {
        let ways = rules::readings(Scalar::Text);
        let day =
            |way: &CellCompare| *way == CellCompare::Date(DatePattern::new("dd/MM/yyyy").unwrap());
        ways.iter().position(day).unwrap()
    });
    choose(&studio, cx, pair(0, PairPart::Reading(0)), row);
    let second = form(&studio, cx, |form, _| {
        let compare = form.join().unwrap().pairs[0].compare;
        assert_eq!(compare.sides()[0], compare.sides()[1], "like the first one");
        let days = rules::readings(Scalar::Text);
        let mut days = days
            .iter()
            .filter(|way| matches!(way, CellCompare::Date(_)));
        let iso = CellCompare::Date(DatePattern::new("yyyy-MM-dd").unwrap());
        days.position(|way| *way == iso).unwrap()
    });
    choose(&studio, cx, pair(0, PairPart::Reading(1)), second);
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 2), ("No match", 1)]);
    let notes = notes(&studio, cx);
    assert_eq!(notes.len(), 2, "a row with no match and a cell: {notes:?}");
    click(cx, APPLY);
    let join = saved(&studio, cx);
    assert!(matches!(
        join.pairs[0].compare,
        JoinCompare::Date { left, right } if left.as_str() == "dd/MM/yyyy" && right.as_str() == "yyyy-MM-dd"
    ));
    assert_eq!(join.columns, None);
}

/// The tables can change places. The columns then start again.
#[gpui::test]
fn the_tables_change_places(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    open_join(cx);
    choose(&studio, cx, Open::Source(0), 1);
    form(&studio, cx, |form, _| {
        let join = form.join().unwrap();
        assert_eq!(join.sources().map(Id::as_str), ["payments", "orders"]);
        assert_eq!(
            join.sides
                .each_ref()
                .map(|side| side.name.split(' ').next().unwrap()),
            ["Payments", "Orders"]
        );
    });
    wait(cx);
    assert_eq!(piles(&studio, cx), [("Result", 3), ("No match", 1)]);
    click(cx, APPLY);
    let step = &body(&studio, cx)[2];
    assert_eq!(step["inputs"]["left"]["id"], "payments");
    assert_eq!(step["inputs"]["right"]["id"], "orders");
}

/// A saved step opens with what it says, and an Apply without a change is no
/// edit of its settings.
#[gpui::test]
fn a_saved_join_opens_with_its_settings(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    open_join(cx);
    click(cx, "join-every");
    click(cx, "join-add-pair");
    choose(&studio, cx, pair(1, PairPart::Column(0)), 2);
    choose(&studio, cx, pair(1, PairPart::Column(1)), 1);
    click(cx, APPLY);
    let first = saved(&studio, cx);
    assert_eq!(first.pairs.len(), 2);
    click(cx, "saved-table-edit");
    assert!(cx.debug_bounds("table-form").is_some());
    form(&studio, cx, |form, _| {
        let join = form.join().unwrap();
        assert_eq!(join.several, SeveralPartners::Every);
        assert_eq!(join.pairs.len(), 2);
        let mut result = form.result.iter();
        assert!(result.all(|field| field.variable.is_some()));
    });
    click(cx, "pair-1-remove");
    click(cx, APPLY);
    let now = saved(&studio, cx);
    assert_eq!(now.pairs, first.pairs[..1]);
    assert_eq!(now.columns, first.columns);
}

/// The file has another shape by now. The form names the column that is gone,
/// and without it the step is fine again.
#[gpui::test]
fn a_chosen_column_that_is_gone_is_named(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    cx.simulate_accessibility_activation();
    open_join(cx);
    click(cx, APPLY);
    let join = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().selected.clone().unwrap()
    });
    let path = dir.path().join("payments.csv");
    std::fs::write(&path, "Order,Amount,Sum\nA-1,1500,1\n").unwrap();
    studio.update(cx, |s, c| {
        let step = Id::new("read_payments").unwrap();
        s.document.editable_mut().unwrap().selected = Some(step.clone());
        s.learn_file_columns(&step, Some(path.to_str().unwrap().to_owned()), c);
    });
    settle(cx);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(join);
        c.notify();
    });
    settle(cx);
    click(cx, "saved-table-edit");
    wait(cx);
    let lost = form(&studio, cx, |form, _| {
        let preview::State::None(words) = &form.preview.state else {
            panic!("the reason stands there")
        };
        assert!(words.contains("no longer has a column"), "{words}");
        let join = form.join().unwrap();
        assert_eq!(join.names_lost().len(), 1);
        join.added.iter().position(|one| one.lost).unwrap()
    });
    click(cx, APPLY);
    let at = form(&studio, cx, |form, _| form.problem.as_ref().unwrap().at);
    assert_eq!(at, Spot::Columns);
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Take away its tick: Paid on"), "{tree}");
    assert_eq!(lost, 0, "what was chosen comes first");
    presses::press(cx, "join-column-0");
    wait(cx);
    form(&studio, cx, |form, _| {
        assert!(form.join().unwrap().names_lost().is_empty());
        assert!(form.problem.is_none());
    });
    click(cx, APPLY);
    assert_eq!(saved(&studio, cx).columns, Some(Vec::new()));
}

/// Each result needs a table of its own.
#[gpui::test]
fn two_results_cannot_share_one_name(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    open_join(cx);
    name_result(&studio, cx, "rows with no match");
    click(cx, APPLY);
    let problem = form(&studio, cx, |form, _| {
        let problem = form.problem.as_ref().unwrap();
        (problem.at, problem.words)
    });
    assert_eq!(problem.0, Spot::Result(1));
    assert!(cx.debug_bounds("table-form-problem").is_some());
    for (width, height) in SIZES {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let sheet = cx.debug_bounds("table-form").unwrap();
        let apply = cx.debug_bounds(APPLY).unwrap();
        assert!(apply.bottom() <= sheet.bottom() && sheet.right() <= px(width));
    }
}

/// Settings that cannot be applied show why in place of rows that they would
/// not make.
#[gpui::test]
fn refused_settings_say_why_there_are_no_rows(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    open_join(cx);
    wait(cx);
    assert!(form(&studio, cx, |form, _| form.preview.shown.is_some()));
    let words = |cx: &mut VisualTestContext| {
        wait(cx);
        form(&studio, cx, |form, _| {
            assert!(form.preview.shown.is_none(), "no old rows");
            let preview::State::None(words) = &form.preview.state else {
                panic!("the reason stands there")
            };
            words.to_string()
        })
    };
    // Every column of Payments, with an Amount that Orders has too.
    click(cx, "join-all-columns");
    assert!(words(cx).contains("name"), "{}", words(cx));
    click(cx, APPLY);
    settle(cx);
    assert_eq!(
        form(&studio, cx, |form, _| form.problem.as_ref().unwrap().at),
        Spot::Columns
    );
    assert!(cx.debug_bounds("columns-problem").is_some());
    click(cx, "join-some-columns");
    wait(cx);
    assert!(form(&studio, cx, |form, _| form.preview.shown.is_some()));
    click(cx, "pair-0-remove");
    assert!(!words(cx).is_empty());
}

/// Tab goes through both columns, the ways to read them, the choices and every
/// column to add, and each comes into view.
#[gpui::test]
fn the_keyboard_reaches_everything_in_join(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    cx.simulate_resize(size(px(640.), px(430.)));
    settle(cx);
    open_join(cx);
    let mut stops = form(&studio, cx, |form, c| form.stops(c));
    cx.update(|w, _| stops.retain(|stop| stop.is_rendered(w)));
    cx.update(|w, c| w.focus(&stops[0], c));
    settle(cx);
    for (at, stop) in stops.iter().enumerate().skip(1) {
        cx.simulate_keystrokes("tab");
        settle(cx);
        cx.update(|w, _| assert!(stop.is_focused(w), "stop {at}"));
    }
    let settings = cx.debug_bounds("table-form-settings").unwrap();
    let last = cx.debug_bounds("join-column-2").unwrap();
    let last = last.center();
    let seen = settings.contains(&last);
    // The last box has had the keyboard, so the settings stand at their end.
    assert!(seen, "{last:?} in {settings:?}");
}

/// Both files have a Date, so that is the first guess. The user takes the order
/// number for the pair. The second Date is left out, and Apply works.
#[gpui::test]
fn another_pair_leaves_out_the_column_with_a_name_that_is_taken(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let orders = "Order,Date\nA-1,2026-12-01\nA-2,2026-12-02\n";
    let payments = "For order,Date\nA-1,2026-12-05\n";
    let (studio, cx) = two_files(app, dir.path(), [orders, payments]);
    open_join(cx);
    wait(cx);
    form(&studio, cx, |form, _| {
        assert!(!form.join().unwrap().chooses, "Date is only in the pair");
    });
    choose(&studio, cx, pair(0, PairPart::Column(0)), 0);
    choose(&studio, cx, pair(0, PairPart::Column(1)), 0);
    wait(cx);
    form(&studio, cx, |form, _| {
        let join = form.join().unwrap();
        assert!(join.chooses);
        assert!(join.names_twice().is_empty());
    });
    assert_eq!(piles(&studio, cx), [("Result", 2), ("No match", 1)]);
    assert_eq!(first_row(&studio, cx), ["A-1", "2026-12-01"]);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx).pairs.len(), 1);
}

/// Apply gives the keyboard back to a field of the step before, which is not
/// drawn any more. The next key works all the same.
#[gpui::test]
fn the_keyboard_works_after_apply(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = two_files(app, dir.path(), [ORDERS, PAYMENTS]);
    let field = studio.read_with(cx, |s, _| s.file_focus[0].clone());
    cx.update(|w, c| {
        w.activate_window();
        w.focus(&field, c);
    });
    settle(cx);
    cx.update(|w, _| assert!(field.is_rendered(w)));
    open_join(cx);
    wait(cx);
    choose(&studio, cx, pair(0, PairPart::Column(0)), 0);
    assert_eq!(presses::apply(&studio, cx), None);
    settle(cx);
    cx.update(|w, c| {
        assert!(!field.is_rendered(w), "the new step has other fields");
        assert!(w.focused(c).is_some_and(|focused| focused.is_rendered(w)));
    });
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    picker(cx);
    assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
}
