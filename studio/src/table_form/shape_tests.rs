//! The form of Map columns: a calculation, a text put together, a new name, the
//! order of the columns, and a step that is there already.
use super::*;
use lensweft_editor::workflow::typed_table::{
    ColumnList, ColumnValue, Operand, Operator, OtherColumns, RowCalculation, TextPart, UnfitResult,
};

const ORDERS: &str =
    "Order,Customer,Amount,Rate\nA-1,Le,\"1,500\",2\nA-2,Do,20,0\nA-3,Vu,n/a,3\nA-4,Ly,,3\n";

fn open_shape(cx: &mut VisualTestContext) {
    picker(cx);
    click(cx, "picker-map-columns-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
    presses::press(cx, "shape-add-calculation");
    presses::press(cx, "shape-more");
}

fn opened<'a>(
    app: &'a mut TestAppContext,
    folder: &std::path::Path,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, cx) = join_tests::two_files(app, folder, [ORDERS, "Order\nB\n"]);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
        c.notify();
    });
    settle(cx);
    open_shape(cx);
    (studio, cx)
}

fn shape<R>(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&shape::Shape, &App) -> R,
) -> R {
    form(studio, cx, |form, c| {
        let Kind::Shape(shape) = &form.kind else {
            panic!("Map columns is open")
        };
        read(shape, c)
    })
}

fn names(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    shape(studio, cx, |shape, c| {
        let names = shape.items.iter();
        names
            .map(|row| row.name.input.read(c).value().to_owned())
            .collect()
    })
}

pub(super) fn write_in(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    field: impl FnOnce(&shape::Shape) -> &ValueField,
    text: &str,
) {
    let input = shape(studio, cx, |shape, c| field(shape).input.focus_handle(c));
    cx.update(|w, c| w.focus(&input, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
}

fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> ColumnList {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("the step is selected")
        };
        match saved_typed_table(node) {
            Some(TypedTableConfig::Columns(list)) => list,
            _ => panic!("Map columns of version 2"),
        }
    })
}

fn none(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    form(studio, cx, |form, _| match &form.preview.state {
        preview::State::None(words) => words.to_string(),
        _ => String::new(),
    })
}

/// The new form has one calculation: item 2 with the sides 0 and 1.
#[gpui::test]
fn a_calculation_is_named_shown_and_saved(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened(app, dir.path());
    let (rows, total, _) = sort_tests::rows(&studio, cx);
    assert_eq!((rows.len(), total.as_str()), (4, "4 rows come in"));
    assert_eq!(names(&studio, cx), ["Calculation"]);

    // The first row of the list is a number, then the columns.
    choose(&studio, cx, part(0, Part::Column), 3);
    choose(&studio, cx, part(0, Part::Reading), 1);
    assert_eq!(names(&studio, cx), ["New Amount"]);
    choose(&studio, cx, part(1, Part::Column), 4);
    assert_eq!(names(&studio, cx), ["Amount × Rate"]);
    assert_eq!(none(&studio, cx), Locale::En.label(shape::UNFIT));
    presses::press(cx, "shape-leave-empty");
    let (rows, total, notes) = sort_tests::rows(&studio, cx);
    assert_eq!(total, "4 rows, 5 columns");
    assert_eq!(
        rows,
        [
            "A-1,Le,1,500,2,3000",
            "A-2,Do,20,0,0",
            "A-3,Vu,n/a,3,",
            "A-4,Ly,,3,"
        ]
    );
    assert_eq!(notes.len(), 1);
    assert!(notes[0].starts_with("Cells of Amount "), "{notes:?}");

    // A division rounds, and a zero is a cell that it cannot work with.
    choose(&studio, cx, part(2, Part::Operator), 3);
    assert_eq!(names(&studio, cx), ["Amount ÷ Rate"]);
    let (rows, _, notes) = sort_tests::rows(&studio, cx);
    assert_eq!(rows[0], "A-1,Le,1,500,2,750.00");
    assert_eq!(rows[1], "A-2,Do,20,0,");
    assert_eq!(notes.len(), 2, "{notes:?}");

    // A typed number in place of the column, as the other column writes it.
    choose(&studio, cx, part(1, Part::Column), 0);
    assert_eq!(names(&studio, cx), ["New Amount"]);
    click(cx, APPLY);
    let wrong =
        "Type a number, like 1234.5 or as the column writes it. Nothing can be divided by zero.";
    assert_eq!(problem(&studio, cx), Some((Some(0), wrong)));
    write_in(
        &studio,
        cx,
        |shape| &shape.items[0].what.pieces()[1].given,
        "0",
    );
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(0), wrong)));
    write_in(
        &studio,
        cx,
        |shape| &shape.items[0].what.pieces()[1].given,
        "1,000",
    );
    write_in(&studio, cx, |shape| &shape.items[0].name, "Thousands");
    choose(&studio, cx, part(2, Part::Decimals), 1);
    choose(&studio, cx, part(2, Part::Operator), 3);
    assert_eq!(
        names(&studio, cx),
        ["Thousands"],
        "the name of the user stays"
    );
    assert_eq!(presses::apply(&studio, cx), None);
    let list = saved(&studio, cx);
    assert_eq!(
        (list.others, list.unfit),
        (OtherColumns::Keep, UnfitResult::Empty)
    );
    let [one] = &list.columns[..] else {
        panic!("one column")
    };
    assert_eq!(one.name.as_deref(), Some("Thousands"));
    let ColumnValue::Calculation(RowCalculation {
        left: Operand::Cell { .. },
        operator: Operator::Divide,
        right: Operand::Given(RuleValue::Literal(number)),
        decimals: Some(1),
    }) = &one.value
    else {
        panic!("{one:?}")
    };
    assert_eq!(number, "1000", "saved in the plain form");

    // The saved step comes back as it was, and Apply changes nothing in it.
    click(cx, "saved-table-edit");
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "A-1,Le,1,500,2,1.5");
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx), list);
}

#[gpui::test]
fn texts_new_names_and_the_order_of_the_columns(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened(app, dir.path());
    presses::press(cx, "shape-2-remove");
    presses::press(cx, "shape-leave-out");
    click(cx, APPLY);
    assert_eq!(
        problem(&studio, cx),
        Some((None, "Add at least one column."))
    );

    // Item 4 with the part 3: a column, then a text and one more column.
    presses::press(cx, "shape-add-text");
    choose(&studio, cx, part(3, Part::Column), 1);
    assert_eq!(names(&studio, cx), ["Customer 2"], "a column has that name");
    presses::press(cx, "shape-4-add-text");
    cx.simulate_input(" / ");
    settle(cx);
    presses::press(cx, "shape-4-add-column");
    choose(&studio, cx, part(6, Part::Column), 0);
    assert_eq!(names(&studio, cx), ["Customer Order"]);
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "Le / A-1");

    // A column that keeps its name, and moves before the text.
    presses::press(cx, "shape-add-column");
    choose(&studio, cx, part(7, Part::Column), 1);
    click(cx, "shape-8-earlier");
    cx.simulate_keystrokes("alt-up");
    settle(cx);
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "Le,Le / A-1");
    // Every other column is one press.
    presses::press(cx, "shape-add-others");
    assert_eq!(
        sort_tests::rows(&studio, cx).0[0],
        "Le,Le / A-1,A-1,1,500,2"
    );
    assert!(cx.debug_bounds("shape-add-others").is_none());

    // Two columns with one name.
    write_in(&studio, cx, |shape| &shape.items[1].name, "Customer");
    click(cx, APPLY);
    let same = "The result has a column with this name already. Use another one.";
    assert_eq!(problem(&studio, cx), Some((Some(1), same)));
    write_in(&studio, cx, |shape| &shape.items[1].name, "Label");
    assert_eq!(presses::apply(&studio, cx), None);
    let list = saved(&studio, cx);
    assert_eq!(list.others, OtherColumns::LeaveOut);
    let kept = list.columns.iter().map(|one| one.name.as_deref());
    assert_eq!(
        kept.collect::<Vec<_>>(),
        [None, Some("Label"), None, None, None]
    );
    let ColumnValue::Text(parts) = &list.columns[1].value else {
        panic!("a text")
    };
    assert!(
        matches!(&parts[..], [TextPart::Cell(_), TextPart::Given(RuleValue::Literal(text)), TextPart::Cell(_)] if text == " / ")
    );
    click(cx, "saved-table-edit");
    assert_eq!(
        sort_tests::rows(&studio, cx).0[0],
        "Le,Le / A-1,A-1,1,500,2"
    );
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx), list);
}

fn typed_number(studio: &Entity<Studio>, cx: &mut VisualTestContext, side: usize) -> String {
    shape(studio, cx, |shape, c| {
        let given = &shape.items[0].what.pieces()[side].given;
        given.input.read(c).value().to_owned()
    })
}

/// The signs of a typed number follow the column beside it, so it never becomes
/// another number, and the same column again changes nothing.
#[gpui::test]
fn a_typed_number_stays_the_same_when_the_column_is_read_in_another_way(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened(app, dir.path());
    // Amount is read with a comma for the decimals and a point between thousands.
    choose(&studio, cx, part(0, Part::Column), 3);
    choose(&studio, cx, part(0, Part::Reading), 3);
    choose(&studio, cx, part(0, Part::Column), 3);
    let format = shape(&studio, cx, |shape, _| shape.items[0].what.written_words());
    assert_eq!(
        format, "as number, 1.234,5",
        "the same column keeps its reading"
    );

    // Another calculation has its number before its column.
    presses::press(cx, "shape-2-remove");
    presses::press(cx, "shape-add-calculation");
    choose(&studio, cx, part(4, Part::Column), 0);
    write_in(
        &studio,
        cx,
        |shape| &shape.items[0].what.pieces()[1].given,
        "1.125",
    );
    choose(&studio, cx, part(3, Part::Column), 3);
    choose(&studio, cx, part(3, Part::Reading), 3);
    assert_eq!(typed_number(&studio, cx, 1), "1,125");
    choose(&studio, cx, part(3, Part::Reading), 0);
    assert_eq!(typed_number(&studio, cx, 1), "1.125");

    // Another table has whole numbers in that column, with one way to read
    // them. The typed number is written that way and stays the same one.
    choose(&studio, cx, part(3, Part::Reading), 3);
    assert_eq!(typed_number(&studio, cx, 1), "1,125");
    studio.update(cx, |s, c| {
        let known = s.table_form().unwrap().place.known.as_ref();
        let table = known.unwrap().0.clone();
        let mut other = s.columns_of(&table, true).unwrap();
        other.columns[2].kind = Scalar::Integer;
        let picker = s.picker.as_mut().unwrap();
        let form = picker.table_form.as_mut().unwrap();
        let Kind::Shape(shape) = &mut form.kind else {
            panic!("Map columns is open")
        };
        shape.take_table(other, Locale::En, c);
    });
    let format = shape(&studio, cx, |shape, _| shape.items[0].what.written());
    assert_eq!(format, CellCompare::Number(NumberFormat::PLAIN));
    assert_eq!(typed_number(&studio, cx, 1), "1.125");
}

#[gpui::test]
fn the_places_of_a_division_go_with_it(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened(app, dir.path());
    let places = |cx: &mut VisualTestContext| {
        shape(&studio, cx, |shape, _| match shape.items[0].what {
            shape::What::Calculation { decimals, .. } => decimals,
            _ => panic!("a calculation"),
        })
    };
    choose(&studio, cx, part(2, Part::Operator), 3);
    assert_eq!(places(cx), Some(2));
    choose(&studio, cx, part(2, Part::Operator), 2);
    assert_eq!(places(cx), None);
    // Those of the user stay.
    choose(&studio, cx, part(2, Part::Decimals), 2);
    choose(&studio, cx, part(2, Part::Operator), 3);
    choose(&studio, cx, part(2, Part::Operator), 2);
    assert_eq!(places(cx), Some(1));
}

/// A column with cells that can be missing cannot be counted with, but it can
/// be passed on.
#[gpui::test]
fn every_kind_of_column_can_be_passed_on(app: &mut TestAppContext) {
    let (studio, cx) = fixture(app, Locale::En);
    click(cx, "define-columns-source");
    for caption in ["Alpha", "Beta"] {
        click(cx, "schema-add");
        cx.simulate_input(caption);
        settle(cx);
    }
    click(cx, "schema-nullable");
    click(cx, "schema-apply");
    exit(cx);
    open_shape(cx);
    choose(&studio, cx, part(0, Part::Column), 1);
    let reads = shape(&studio, cx, |shape, _| {
        let columns = shape.table.columns.iter();
        columns
            .map(|column| (column.caption.clone(), column.reads))
            .collect::<Vec<_>>()
    });
    assert_eq!(reads, [("Alpha".into(), true), ("Beta".into(), false)]);
    presses::press(cx, "shape-2-remove");
    presses::press(cx, "shape-leave-out");
    presses::press(cx, "shape-add-others");
    assert!(cx.debug_bounds("shape-add-others").is_none());
    assert_eq!(presses::apply(&studio, cx), None);
    let list = saved(&studio, cx);
    assert_eq!(list.columns.len(), 2, "{list:?}");
    click(cx, "saved-table-edit");
    let missing = shape(&studio, cx, |shape, _| {
        let pieces = shape.items.iter().flat_map(|row| row.what.pieces());
        pieces
            .filter(|piece| piece.chosen.missing.is_some())
            .count()
    });
    assert_eq!(missing, 0);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx), list);
}

/// Tab goes through every control in the order they show, at every size.
#[gpui::test]
fn every_control_of_map_columns_is_reached_with_tab(app: &mut TestAppContext) {
    for (width, height) in SIZES {
        let (studio, cx) = fixture(app, Locale::En);
        define(cx);
        exit(cx);
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        open_shape(cx);
        choose(&studio, cx, part(1, Part::Column), 0);
        presses::press(cx, "shape-add-text");
        presses::press(cx, "shape-4-add-text");
        presses::press(cx, "shape-add-column");
        presses::press(cx, "shape-leave-out");
        let blocks = form(&studio, cx, |form, c| form.kind.blocks(c));
        let mut stops: Vec<_> = blocks.into_iter().flatten().collect();
        // This workflow has no whole number to take in place of the typed one.
        cx.update(|w, _| stops.retain(|stop| stop.is_rendered(w)));
        assert!(stops.len() > 20, "{} stops", stops.len());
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

/// The form with a text of one typed part, item 4, and no other column.
fn opened_with_text<'a>(
    app: &'a mut TestAppContext,
    folder: &std::path::Path,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, cx) = opened(app, folder);
    presses::press(cx, "shape-2-remove");
    presses::press(cx, "shape-leave-out");
    presses::press(cx, "shape-add-text");
    presses::press(cx, "shape-4-add-text");
    cx.simulate_input("x");
    settle(cx);
    presses::press(cx, "shape-3-remove");
    (studio, cx)
}

#[gpui::test]
fn a_text_that_was_emptied_is_not_saved(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened_with_text(app, dir.path());
    assert_eq!(presses::apply(&studio, cx), None);
    click(cx, "saved-table-edit");
    write_in(
        &studio,
        cx,
        |shape| &shape.items[0].what.pieces()[0].given,
        "",
    );
    cx.simulate_keystrokes("ctrl-a backspace");
    settle(cx);
    click(cx, APPLY);
    let none = "Add a column or some text to put together.";
    assert_eq!(problem(&studio, cx), Some((Some(0), none)));
}

/// The keyboard goes to what has to change: here a name, not the column.
#[gpui::test]
fn a_column_whose_name_is_taken_asks_for_a_name(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened_with_text(app, dir.path());
    write_in(&studio, cx, |shape| &shape.items[0].name, "Order");
    presses::press(cx, "shape-add-column");
    let key = shape(&studio, cx, |shape, _| shape.first_piece(1));
    choose(&studio, cx, part(key, Part::Column), 0);
    click(cx, APPLY);
    let same = "The result has a column with this name already. Use another one.";
    assert_eq!(problem(&studio, cx), Some((Some(1), same)));
    let name = shape(&studio, cx, |shape, c| {
        shape.items[1].name.input.focus_handle(c)
    });
    assert!(cx.update(|w, _| name.is_focused(w)));
}

/// The cells of a column can be missing after the step was made.
#[gpui::test]
fn a_calculation_asks_again_for_a_column_it_cannot_read(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = opened(app, dir.path());
    choose(&studio, cx, part(0, Part::Column), 3);
    choose(&studio, cx, part(1, Part::Column), 4);
    studio.update(cx, |s, c| {
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        form.shape_mut().unwrap().table.columns[3].reads = false;
        c.notify();
    });
    settle(cx);
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(0), "Choose a column")));
    let second = shape(&studio, cx, |shape, _| {
        shape.part_focus(1, Part::Column).unwrap()
    });
    assert!(cx.update(|w, _| second.is_focused(w)));
}
