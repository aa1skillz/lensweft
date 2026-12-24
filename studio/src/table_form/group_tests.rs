//! The form of Group: the columns, the calculations and their names, and what
//! happens to cells that are no numbers.
use super::*;
use lensweft_editor::workflow::typed_table::{
    Calculation, EmptyKeys, TypedGroup, UnfitCells, Work,
};

const ORDERS: &str = "Order,Region,Amount\nA-1,North,\"1,500\"\nA-2,South,20\nA-3,north,n/a\nA-4,,300\nA-5,North,500\n";

fn open_group(cx: &mut VisualTestContext) {
    picker(cx);
    click(cx, "picker-group-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

fn names(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    form(studio, cx, |form, c| {
        let Kind::Group(group) = &form.kind else {
            panic!("a Group is open")
        };
        let names = group.works.iter();
        names
            .map(|row| row.name.input.read(c).value().to_owned())
            .collect()
    })
}

fn saved_group(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> TypedGroup {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("the new step is selected")
        };
        match saved_typed_table(node) {
            Some(TypedTableConfig::Group(group)) => group,
            _ => panic!("a Group of version 2"),
        }
    })
}

#[gpui::test]
fn a_count_and_a_total_for_each_region(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = join_tests::two_files(app, dir.path(), [ORDERS, "Order\nB\n"]);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
        c.notify();
    });
    settle(cx);
    open_group(cx);
    let (rows, total, _) = sort_tests::rows(&studio, cx);
    assert_eq!((rows.len(), total.as_str()), (5, "5 rows come in"));
    assert_eq!(names(&studio, cx), ["Count"], "the rows are counted");

    choose(&studio, cx, part(0, Part::Column), 1);
    let (rows, total, _) = sort_tests::rows(&studio, cx);
    assert_eq!(rows, ["North,2", "South,1", "north,1", ",1"]);
    assert_eq!(total, "4 rows from 5");
    click(cx, "group-0-case");
    assert_eq!(
        sort_tests::rows(&studio, cx).0,
        ["North,3", "South,1", ",1"]
    );
    click(cx, "group-leave-out");
    let (rows, _, notes) = sort_tests::rows(&studio, cx);
    assert_eq!(rows, ["North,3", "South,1"]);
    assert_eq!(notes, ["Rows with nothing in Region are left out: 1."]);
    click(cx, "group-share");

    // A total. Its name says what it is, and follows the column.
    presses::press(cx, "group-add-work");
    assert_eq!(names(&studio, cx), ["Count", "Total"]);
    choose(&studio, cx, part(2, Part::Column), 2);
    assert_eq!(names(&studio, cx), ["Count", "Total Amount"]);
    choose(&studio, cx, part(2, Part::Reading), 1);
    // The step would stop at the cell with no number, and says so.
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    let said = form(&studio, cx, |form, _| match &form.preview.state {
        preview::State::None(words) => words.to_string(),
        _ => String::new(),
    });
    assert_eq!(said, Locale::En.label(group::UNFIT));
    assert!(cx.debug_bounds("group-empty-cells").is_some());
    presses::press(cx, "group-pass-over");
    let (rows, _, notes) = sort_tests::rows(&studio, cx);
    assert_eq!(
        rows,
        ["North,3,2000", "South,1,20", ",1,300"],
        "a total has no sign between its thousands"
    );
    assert_eq!(
        notes,
        ["Cells of Amount that cannot be read as number, 1,234.5: 1. They are passed over."]
    );

    // A name of the user stays when the work changes.
    presses::name_work(&studio, cx, 1, "Sales");
    choose(&studio, cx, part(2, Part::Operator), 3);
    choose(&studio, cx, part(2, Part::Decimals), 0);
    assert_eq!(names(&studio, cx), ["Count", "Sales"]);
    assert_eq!(presses::apply(&studio, cx), None);
    let saved = saved_group(&studio, cx);
    assert_eq!(
        (saved.empty, saved.unfit),
        (EmptyKeys::Share, UnfitCells::PassOver)
    );
    assert_eq!((saved.keys.len(), saved.keys[0].ignore_case), (1, true));
    let works: Vec<_> = saved
        .calculations
        .iter()
        .map(|one| match &one.calculation {
            Calculation::CountRows => (one.name.as_str(), None),
            Calculation::Of { work, .. } => (one.name.as_str(), Some(*work)),
        })
        .collect();
    let average = Work::Average { decimals: 0 };
    assert_eq!(works, [("Count", None), ("Sales", Some(average))]);

    // The saved step says what is missing while a new column has no choice.
    click(cx, "saved-table-edit");
    assert_eq!(sort_tests::rows(&studio, cx).1, "3 rows from 5");
    presses::press(cx, "group-add-key");
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    let said = form(&studio, cx, |form, _| match &form.preview.state {
        preview::State::None(words) => words.to_string(),
        _ => String::new(),
    });
    assert_eq!(said, "Choose a column");
}

#[gpui::test]
fn one_column_is_read_in_one_way_and_a_name_is_used_once(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    define(cx);
    exit(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    open_group(cx);
    presses::press(cx, "group-0-remove");
    presses::press(cx, "work-1-remove");
    click(cx, APPLY);
    let none = "Add at least one calculation.";
    assert_eq!(problem(&studio, cx), Some((None, none)));

    // Without a column all rows are one row.
    for key in [2, 3] {
        presses::press(cx, "group-add-work");
        // Until something counts the rows, that is what a new one does.
        choose(&studio, cx, part(key, Part::Operator), 2);
        choose(&studio, cx, part(key, Part::Column), 1);
    }
    choose(&studio, cx, part(3, Part::Reading), 3);
    let read = form(&studio, cx, |form, c| {
        let Ok(Config::Table(TypedTableConfig::Group(group))) = form.kind.config(Locale::En, c)
        else {
            panic!("finished")
        };
        let works = group.calculations.iter();
        works.map(|one| one.column().unwrap().1).collect::<Vec<_>>()
    });
    assert_eq!(read[0], read[1], "both follow the last choice");

    click(cx, APPLY);
    let same = "The result has a column with this name already. Use another one.";
    assert_eq!(problem(&studio, cx), Some((Some(1), same)));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    presses::name_work(&studio, cx, 1, "  ");
    click(cx, APPLY);
    let name = "Give this column a name of one line that is not too long.";
    assert_eq!(problem(&studio, cx), Some((Some(1), name)));
    presses::name_work(&studio, cx, 1, "Again");
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(saved_group(&studio, cx).keys.is_empty());
}

/// Tab goes through both lists in the order they show, at every size.
#[gpui::test]
fn every_control_of_group_is_reached_with_tab(app: &mut TestAppContext) {
    for (width, height) in SIZES {
        let (studio, cx) = fixture(app, Locale::En);
        define(cx);
        exit(cx);
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        open_group(cx);
        presses::press(cx, "group-add-work");
        choose(&studio, cx, part(2, Part::Operator), 3);
        let blocks = form(&studio, cx, |form, c| form.kind.blocks(c));
        let stops: Vec<_> = blocks.into_iter().flatten().collect();
        assert!(stops.len() > 14, "{} stops", stops.len());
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

/// A total cannot read days. The first day that is there already stays as it
/// is, and the new calculation says why it cannot have this column.
#[gpui::test]
fn a_new_calculation_does_not_change_the_one_that_is_there(cx: &mut TestAppContext) {
    let compares = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        form(studio, cx, |form, _| {
            let Kind::Group(group) = &form.kind else {
                panic!("a Group is open")
            };
            let works = group.works.iter();
            works.map(|row| row.compare).collect::<Vec<_>>()
        })
    };
    let (studio, cx) = fixture(cx, Locale::En);
    define(cx);
    exit(cx);
    open_group(cx);
    presses::press(cx, "group-0-remove");
    // The smallest of the second column, as a day.
    choose(&studio, cx, part(1, Part::Operator), 4);
    choose(&studio, cx, part(1, Part::Column), 1);
    choose(&studio, cx, part(1, Part::Reading), 4);
    let day = compares(&studio, cx)[0];
    assert!(matches!(day, CellCompare::Date(_)), "{day:?}");

    presses::press(cx, "group-add-work");
    choose(&studio, cx, part(2, Part::Operator), 2);
    choose(&studio, cx, part(2, Part::Column), 1);
    assert_eq!(compares(&studio, cx)[0], day, "the day stays");
    let why = Locale::En.label(group::READ_AS_DAYS);
    assert!(
        cx.debug_bounds("work-problem").is_some(),
        "it says so at once"
    );
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(1), why)));
    let column = form(&studio, cx, |form, _| {
        form.field_focus(part(2, Part::Column))
    });
    assert!(cx.update(|w, _| column.unwrap().is_focused(w)));
    // Another way to read numbers is for the new one alone.
    choose(&studio, cx, part(2, Part::Reading), 1);
    assert_eq!(compares(&studio, cx)[0], day);
    // Numbers for the first one are numbers for both.
    choose(&studio, cx, part(1, Part::Reading), 2);
    let both = compares(&studio, cx);
    assert_eq!(both[0], both[1]);
    assert!(matches!(both[0], CellCompare::Number(_)));
    assert!(cx.debug_bounds("work-problem").is_none());
    assert_eq!(presses::apply(&studio, cx), None);
}
