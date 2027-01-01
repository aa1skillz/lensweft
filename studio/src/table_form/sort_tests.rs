//! The form of Sort: keys, their directions, their order, and the rows in it.
use super::*;
use lensweft_editor::workflow::{
    column_identity::SortDirection::{self, Asc, Desc},
    typed_table::TypedSortKey,
};

const ORDERS: &str =
    "Order,Region,Amount\nA-1,North,1500\nA-2,South,20\nA-3,North,n/a\nA-4,East,300\n";

fn open_sort(cx: &mut VisualTestContext) {
    picker(cx);
    click(cx, "picker-sort-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

/// The columns of the keys by name, how they are read and their direction.
fn saved_keys(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Vec<(String, CellCompare, SortDirection)> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("one Sort")
        };
        let Some(TypedTableConfig::Sort(keys)) = saved_typed_table(node) else {
            panic!("a Sort of version 2")
        };
        let known = &s.tabular_metadata.as_ref().unwrap().attachment;
        let captions = known.column_captions();
        let name = |key: &TypedSortKey| {
            let mut all = captions.iter();
            let found = all.find(|(column, _)| column.same_identity(&key.column));
            found.map(|(_, name)| name.clone()).unwrap_or_default()
        };
        keys.iter()
            .map(|key| (name(key), key.compare, key.direction))
            .collect()
    })
}

/// Every row beside the form, and what is said of them.
pub(super) fn rows(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> (Vec<String>, String, Vec<String>) {
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    cx.executor().allow_parking();
    settle(cx);
    form(studio, cx, |form, c| {
        let shown = form.preview.shown.as_ref().expect("rows are shown");
        let view = shown.every.as_ref().expect("one table");
        (
            view.all(c),
            shown.total.clone(),
            shown.notes.iter().map(ToString::to_string).collect(),
        )
    })
}

/// The first cell of every row, and what is said of them.
fn shown(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> (Vec<String>, String, Vec<String>) {
    let (rows, total, notes) = rows(studio, cx);
    let first = |row: &String| row.split(',').next().unwrap_or_default().to_owned();
    (rows.iter().map(first).collect(), total, notes)
}

#[gpui::test]
fn the_rows_are_put_in_order_by_two_columns(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = join_tests::two_files(app, dir.path(), [ORDERS, "Order\nB\n"]);
    studio.update(cx, |s, c| {
        // The step stands after both files, and reads the orders.
        s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
        c.notify();
    });
    settle(cx);
    open_sort(cx);
    let (rows, total, notes) = shown(&studio, cx);
    assert_eq!(rows, ["A-1", "A-2", "A-3", "A-4"], "as they come in");
    assert_eq!((total.as_str(), notes.len()), ("4 rows come in", 0));

    // The largest amount first. The cell that is no number goes last.
    choose(&studio, cx, part(0, Part::Column), 2);
    choose(&studio, cx, part(0, Part::Reading), 2);
    choose(&studio, cx, Open::Option(0), 1);
    let (rows, total, notes) = shown(&studio, cx);
    assert_eq!(rows, ["A-1", "A-4", "A-2", "A-3"]);
    assert_eq!(total, "4 rows in the new order");
    assert_eq!(
        notes,
        ["Rows whose Amount cannot be read as number, 1234.5 come last: 1."]
    );

    // Then the region, which moves up and leads.
    click(cx, "sort-add-key");
    assert_eq!(shown(&studio, cx).1, "4 rows come in", "it is not finished");
    choose(&studio, cx, part(1, Part::Column), 1);
    click(cx, "sort-1-grip");
    cx.simulate_keystrokes("alt-up");
    wait(cx);
    let first = form(&studio, cx, |form, _| {
        let Kind::Sort(sort) = &form.kind else {
            panic!("a Sort is open")
        };
        sort.grip_focus(1).unwrap()
    });
    assert!(cx.update(|w, _| first.is_focused(w)));
    let (rows, _, notes) = shown(&studio, cx);
    assert_eq!(rows, ["A-4", "A-1", "A-3", "A-2"]);
    let among = "come last among those that agree in the columns before: 1.";
    assert!(notes[0].ends_with(among), "{notes:?}");

    click(cx, APPLY);
    let number = CellCompare::Number(NumberFormat::PLAIN);
    let text = CellCompare::Text { ignore_case: true };
    assert_eq!(
        saved_keys(&studio, cx),
        [
            ("Region".into(), text, Asc),
            ("Amount".into(), number, Desc)
        ]
    );
}

#[gpui::test]
fn one_column_is_no_order_twice_and_no_column_is_none(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    define(cx);
    exit(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    open_sort(cx);
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(0), "Choose a column")));
    choose(&studio, cx, part(0, Part::Column), 0);
    assert_eq!(
        problem(&studio, cx),
        None,
        "a change takes the problem away"
    );
    click(cx, "sort-add-key");
    choose(&studio, cx, part(1, Part::Column), 0);
    click(cx, APPLY);
    let twice = "This column gives the order already. Choose another one.";
    assert_eq!(problem(&studio, cx), Some((Some(1), twice)));
    click(cx, "sort-1-remove");
    click(cx, "sort-0-remove");
    click(cx, APPLY);
    let none = "Choose at least one column for the order.";
    assert_eq!(problem(&studio, cx), Some((None, none)));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

/// Tab goes through the form in the order it shows, at every size.
#[gpui::test]
fn every_control_is_reached_with_tab(app: &mut TestAppContext) {
    for (width, height) in SIZES {
        let (studio, cx) = fixture(app, Locale::En);
        define(cx);
        exit(cx);
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        open_sort(cx);
        presses::press(cx, "sort-add-key");
        let blocks = form(&studio, cx, |form, c| form.kind.blocks(c));
        let first = blocks[2][0].clone();
        cx.update(|w, c| w.focus(&first, c));
        settle(cx);
        for (at, stop) in blocks.iter().flatten().enumerate() {
            assert!(
                cx.update(|w, _| stop.is_focused(w)),
                "stop {at} at {width}x{height}"
            );
            cx.simulate_keystrokes("tab");
            settle(cx);
        }
    }
}

/// An empty text is before every other one. A number that is not there is last
/// both ways. The form says which of the two it is.
#[gpui::test]
fn it_says_where_the_rows_with_an_empty_cell_go(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let orders = "Order,Region\nA-1,South\nA-2,\nA-3,North\n";
    let (studio, cx) = join_tests::two_files(app, dir.path(), [orders, "Order\nB\n"]);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
        c.notify();
    });
    settle(cx);
    open_sort(cx);
    choose(&studio, cx, part(0, Part::Column), 1);
    let (rows, _, notes) = shown(&studio, cx);
    assert_eq!(rows, ["A-2", "A-3", "A-1"]);
    assert_eq!(notes, ["Rows with nothing in Region come first: 1."]);
    choose(&studio, cx, Open::Option(0), 1);
    let (rows, _, notes) = shown(&studio, cx);
    assert_eq!(rows, ["A-1", "A-3", "A-2"]);
    assert_eq!(notes, ["Rows with nothing in Region come last: 1."]);
}
