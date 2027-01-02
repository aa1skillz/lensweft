use super::*;

#[test]
fn accepts_one_or_two_files_in_order_and_rejects_the_whole_invalid_drop() {
    let csv = PathBuf::from(r"C:\Dữ liệu\đơn hàng.CSV");
    let xlsx = PathBuf::from(r"C:\Dữ liệu\hóa đơn.xlsx");
    let check = |paths: &[PathBuf]| kinds(paths, false);
    assert_eq!(check(std::slice::from_ref(&csv)), Ok(vec![Kind::Csv]));
    assert_eq!(
        check(&[xlsx.clone(), csv.clone()]),
        Ok(vec![Kind::Excel, Kind::Csv])
    );
    assert_eq!(
        check(&[csv.clone(), xlsx.clone()]),
        Ok(vec![Kind::Csv, Kind::Excel])
    );
    assert_eq!(check(&[csv.clone(), csv.clone()]), Ok(vec![Kind::Csv; 2]));
    assert_eq!(check(&[csv.clone(), xlsx.clone(), csv.clone()]), Err(COUNT));
    assert_eq!(check(&[csv, PathBuf::from("unknown.txt")]), Err(TYPE));
}

mod workbook {
    include!("../../../crates/lensweft-runtime/tests/support/workbook.rs");
}

use inspect::{Kind, Source};
use lensweft_editor::workflow::typed_join::saved_compare;
use lensweft_runtime::{csv::Delimiter, runtime_v1::Terminal, table_intake::Format};

/// A path as the Windows shell gives it. The temporary folder of a build
/// machine can stand under a short 8.3 name, which a selection refuses.
fn place(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let folder = folder.path().canonicalize().unwrap();
    let long = folder.to_str().unwrap();
    Path::new(long.trim_start_matches(r"\\?\")).join(name)
}

fn csv(folder: &tempfile::TempDir, name: &str) -> Source {
    let path = place(folder, name);
    std::fs::write(&path, "ID,Amount\nA,10\nB,20\n").unwrap();
    Source::new(path, Kind::Csv).unwrap()
}

fn excel(folder: &tempfile::TempDir, sheets: &[(&str, &str)]) -> Source {
    let path = place(folder, "Hóa đơn.xlsx");
    std::fs::write(&path, workbook::xlsx(sheets, &[])).unwrap();
    Source::new(path, Kind::Excel).unwrap()
}

fn prepared(sources: &mut [Source]) -> (Vec<Table>, Option<Advice>) {
    let outcome = inspect::inspect(sources, Locale::En, &Cancel::default(), |_| {})
        .ok()
        .unwrap();
    let Outcome::Ready(ready) = outcome else {
        panic!("expected a ready preview")
    };
    (ready.tables, ready.advice)
}

fn wide_csv(columns: usize) -> String {
    let headings = (1..columns)
        .map(|i| format!(",Amount{i}"))
        .collect::<String>();
    let values = ",10".repeat(columns - 1);
    format!("ID{headings}\nA{values}\nB{values}\n")
}

#[test]
fn drop_compares_at_33_and_256_source_columns() {
    let folder = tempfile::tempdir().unwrap();
    for columns in [33, 256] {
        let mut sources = [csv(&folder, "before.csv"), csv(&folder, "after.csv")];
        for source in &sources {
            std::fs::write(&source.path, wide_csv(columns)).unwrap();
        }
        let (tables, advice) = prepared(&mut sources);
        let advice = advice.unwrap();
        let mut draft = Draft::sample();
        let slot = draft.root().target(0).slot;
        assert_eq!(
            author::author(
                &mut draft,
                slot,
                &sources,
                &tables,
                &advice.keys,
                &advice.values,
                Locale::En
            )
            .unwrap()
            .len(),
            3,
            "{columns} columns"
        );
    }
}

#[test]
fn drop_suggests_leading_zeros_for_keys_even_if_number_would_match_more() {
    let folder = tempfile::tempdir().unwrap();
    let mut sources = [csv(&folder, "before.csv"), csv(&folder, "after.csv")];
    for (source, data) in sources.iter_mut().zip(["ID\n0001\n2.0\n", "ID\n1\n2\n"]) {
        std::fs::write(&source.path, data).unwrap();
        *source = Source::new(source.path.clone().into(), Kind::Csv).unwrap();
    }
    let (_, advice) = prepared(&mut sources);
    let advice = advice.unwrap();
    assert!(advice.keys.is_empty());
    let (name, pairs) = advice.rule.unwrap();
    assert_eq!(name, "Ignore leading zeros · 1 more");
    assert!(matches!(
        pairs[0].1,
        JoinCompare::Text {
            ignore_leading_zeros: true,
            ..
        }
    ));

    std::fs::write(&sources[0].path, "ID\n0001\n1\n2.0\n").unwrap();
    sources[0] = Source::new(sources[0].path.clone().into(), Kind::Csv).unwrap();
    let (_, advice) = prepared(&mut sources);
    let advice = advice.unwrap();
    assert!(advice.rule.is_none());
    assert!(
        advice
            .info
            .unwrap()
            .contains("“0001” (row 2) / “1” (row 3)")
    );
}

#[test]
fn mixed_files_and_same_file_twice_make_one_undoable_edit_in_order() {
    let folder = tempfile::tempdir().unwrap();
    let a = csv(&folder, "Đơn hàng.csv");
    let rows = workbook::rows(&[&["ID", "Amount"], &["A", "15"], &["B", "20"]]);
    let b = excel(&folder, &[("Data", &rows)]);
    for (mut sources, expected) in [
        ([a.clone(), b.clone()], ["csv.read", "excel.read_file"]),
        ([b, a.clone()], ["excel.read_file", "csv.read"]),
        ([a.clone(), a], ["csv.read", "csv.read"]),
    ] {
        let (tables, advice) = prepared(&mut sources);
        let advice = advice.unwrap();
        assert_eq!(advice.percentage, Some(100));
        assert_eq!(advice.keys[0].0, ["ID", "ID"]);
        let mut draft = Draft::sample();
        let depth = draft.editor().undo_depth();
        let route = draft.document().body().to_vec();
        let slot = draft.root().target(0).slot;
        let ids = author::author(
            &mut draft,
            slot,
            &sources,
            &tables,
            &advice.keys,
            &advice.values,
            Locale::Vi,
        )
        .unwrap();
        assert_eq!(ids.len(), 3);
        let body = draft.document().body();
        let step = |at: usize| match &body[at] {
            Node::Action { action, .. } => action,
            _ => panic!("expected file or Compare action"),
        };
        assert_eq!([step(0).id(), step(1).id()], expected);
        let Action::Catalog(compare) = step(2) else {
            panic!()
        };
        assert!(saved_compare(compare).is_some());
        assert_eq!(&body[3..], route);
        let names: Vec<_> = draft
            .document()
            .variables()
            .iter()
            .map(|v| v.name.as_str())
            .collect();
        assert!(names.contains(&"Đơn hàng"));
        assert!(names.contains(&if expected[0] == expected[1] {
            "Đơn hàng 2"
        } else {
            "Hóa đơn"
        }));
        let findings = lensweft_runtime::runtime_v1::check(draft.document(), &[], true);
        assert!(findings.is_empty(), "{findings:?}");
        assert_eq!(draft.editor().undo_depth(), depth + 1);
        let inserted = body.to_vec();
        draft.undo().unwrap();
        assert_eq!(draft.document().body(), route);
        draft.redo_if_edit().unwrap();
        assert_eq!(draft.document().body(), inserted);
    }
}

#[test]
fn compare_keeps_a_renamed_value_suggested_by_matching() {
    let folder = tempfile::tempdir().unwrap();
    let mut sources = [csv(&folder, "old.csv"), csv(&folder, "new.csv")];
    for (source, name, amount) in [
        (&sources[0], "OldAmount", 20),
        (&sources[1], "NewAmount", 25),
    ] {
        std::fs::write(&source.path, format!("ID,{name}\nA,10\nB,{amount}\n")).unwrap();
    }
    let (tables, advice) = prepared(&mut sources);
    let advice = advice.unwrap();
    assert_eq!(advice.values[0].0, ["OldAmount", "NewAmount"]);
    let mut draft = Draft::sample();
    let slot = draft.root().target(0).slot;
    author::author(
        &mut draft,
        slot,
        &sources,
        &tables,
        &advice.keys,
        &advice.values,
        Locale::En,
    )
    .unwrap();
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = &draft.document().body()[2]
    else {
        panic!("expected Compare action");
    };
    let compare = saved_compare(step).unwrap();
    assert_eq!(compare.values.len(), 1);
    assert_eq!(compare.values[0].left_name, "OldAmount (old)");
    assert_eq!(compare.values[0].right_name, "NewAmount (new)");
}

#[test]
fn single_file_and_stale_gap() {
    let folder = tempfile::tempdir().unwrap();
    let mut inputs = [csv(&folder, "one.csv")];
    let (tables, _) = prepared(&mut inputs);
    let mut draft = Draft::sample();
    let original = draft.root().target(0).slot;
    let saved = author::author(
        &mut draft,
        original.clone(),
        &inputs,
        &tables,
        &[],
        &[],
        Locale::En,
    )
    .unwrap();
    assert_eq!(saved.len(), 1);
    let edited = draft.editor().history_state();
    assert!(author::author(&mut draft, original, &inputs, &tables, &[], &[], Locale::En).is_err());
    assert_eq!(draft.editor().history_state(), edited);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn choosing_sku_also_compares_ids_from_the_original_suggestion() {
    let folder = tempfile::tempdir().unwrap();
    let mut sources = [csv(&folder, "old.csv"), csv(&folder, "new.csv")];
    for (source, rows) in sources.iter().zip(["1,A\n2,B\n", "2,A\n1,B\n"]) {
        std::fs::write(&source.path, format!("ID,SKU\n{rows}")).unwrap();
    }
    let (tables, advice) = prepared(&mut sources);
    let advice = advice.unwrap();
    assert_eq!(advice.keys[0].0, ["ID", "ID"]);
    let mut draft = Draft::sample();
    let slot = draft.root().target(0).slot;
    author::author(
        &mut draft,
        slot,
        &sources,
        &tables,
        &[(["SKU".into(), "SKU".into()], inspect::EXACT)],
        &advice.values,
        Locale::En,
    )
    .unwrap();
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = &draft.document().body()[2]
    else {
        panic!("expected Compare action");
    };
    let compare = saved_compare(step).unwrap();
    assert_eq!(compare.values.len(), 1);
    assert_eq!(compare.values[0].left_name, "ID (old)");
}

#[test]
fn folder_vanished_file_and_cancel_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = place(&folder, "folder.csv");
    std::fs::create_dir(&path).unwrap();
    let dir = Source::new(path, Kind::Csv).unwrap();
    assert!(inspect::inspect(&mut [dir], Locale::En, &Cancel::default(), |_| {}).is_err());
    let mut input = [csv(&folder, "gone.csv")];
    prepared(&mut input);
    std::fs::remove_file(&input[0].path).unwrap();
    assert_eq!(inspect::verify(&input, &Cancel::default()), Err(CHANGED));
    assert!(matches!(
        inspect::inspect(&mut input, Locale::En, &Cancel::default(), |_| {}),
        Err(CHANGED)
    ));
    let cancel = Cancel::default();
    cancel.stop();
    assert!(matches!(
        inspect::inspect(&mut input, Locale::En, &cancel, |_| {}),
        Err(CANCELLED)
    ));
}

#[test]
fn damaged_workbook_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = place(&folder, "damaged.xlsx");
    std::fs::write(&path, b"invalid workbook").unwrap();
    let source = Source::new(path, Kind::Excel).unwrap();
    assert!(matches!(
        inspect::inspect(&mut [source], Locale::En, &Cancel::default(), |_| {}),
        Err(UNREADABLE)
    ));
}

#[test]
fn sheet_and_separator_questions_are_explicit() {
    let folder = tempfile::tempdir().unwrap();
    let rows = workbook::rows(&[&["ID", "Amount"], &["A", "15"]]);
    let mut book = [excel(
        &folder,
        &[("First", &rows), ("Empty", ""), ("Dữ liệu", &rows)],
    )];
    let look = |source: &mut [Source]| {
        inspect::inspect(source, Locale::En, &Cancel::default(), |_| {})
            .ok()
            .unwrap()
    };
    assert!(
        matches!(look(&mut book), Outcome::Ask(Question::Sheet(0, names)) if names == ["First", "Dữ liệu"])
    );
    book[0].sheet = Some("Dữ liệu".into());
    let (tables, _) = prepared(&mut book);
    assert!(matches!(&tables[0].format, Format::Excel { sheet } if sheet == "Dữ liệu"));

    let mut input = [csv(&folder, "ambiguous.csv")];
    std::fs::write(&input[0].path, "ID,Amount;Value\nA,10;15\nB,20;25\n").unwrap();
    assert!(matches!(
        look(&mut input),
        Outcome::Ask(Question::Separator(0))
    ));
    input[0].separator = Some(Delimiter::Semicolon);
    let (tables, _) = prepared(&mut input);
    assert_eq!(tables[0].columns, ["ID,Amount", "Value"]);
}

fn mounted_frame(cx: &mut gpui::VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
    }
}

#[gpui::test]
fn home_keyboard_does_not_create_steps_until_review_is_accepted(app: &mut gpui::TestAppContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
    });
    let folder = tempfile::tempdir().unwrap();
    let a = csv(&folder, "before.csv");
    let b = csv(&folder, "after.csv");
    // One changed row and one equal row exercise the sheet and its full view.
    std::fs::write(&b.path, "ID,Amount\nA,11\nB,20\n").unwrap();
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio
    });
    cx.update(|window, _| window.activate_window());
    mounted_frame(cx);
    assert!(cx.debug_bounds("home-compare-files").is_some());
    cx.simulate_keystrokes("ctrl-shift-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![a.path.clone().into(), b.path.clone().into()]));
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.nothing_open);
        assert_eq!(studio.drop_visit.as_ref().map(|v| v.tables.len()), Some(2));
    });
    cx.simulate_keystrokes("escape");
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.nothing_open);
        assert!(studio.drop_visit.is_none());
    });
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.simulate_path_prompt_response(|_| Some(vec![a.path.into(), b.path.into()]));
    mounted_frame(cx);
    cx.deactivate_window();
    cx.simulate_keystrokes("enter");
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.home.is_none());
        assert_eq!(
            studio.document.editable().unwrap().document().body().len(),
            3
        );
    });
    // Nothing runs behind another window, and nothing is asked there.
    studio.read_with(cx, |studio, _| {
        assert!(studio.in_memory.is_none() && studio.unasked.is_some());
        assert!(studio.last_report().is_none());
    });
    cx.update(|window, _| window.activate_window());
    // The press on Home is the one press: what it found is there.
    wait_for_dropped_run(&studio, cx);
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        let report = studio.last_report().expect("the comparison ran");
        assert_eq!(report.terminal, Terminal::Succeeded);
    });
    assert!(cx.debug_bounds("difference-answer").is_some());
    assert!(cx.debug_bounds("difference-row-0").is_some());
    assert!(cx.debug_bounds("difference-cloth").is_none());
    studio.read_with(cx, |studio, _| {
        let comparison = studio.results.as_ref().unwrap().comparison().unwrap();
        assert_eq!((comparison.different, comparison.same), (1, 1));
    });
    studio.update_in(cx, |s, w, c| s.open_results_table(w, c));
    mounted_frame(cx);
    assert!(cx.debug_bounds("difference-cloth").is_some());
}

/// A review of these two files on Home.
fn reviewed<'a>(
    app: &'a mut gpui::TestAppContext,
    folder: &tempfile::TempDir,
    rows: [&str; 2],
) -> (gpui::Entity<Studio>, &'a mut gpui::VisualTestContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
    });
    let files = [csv(folder, "orders.csv"), csv(folder, "invoices.csv")];
    for (file, rows) in files.iter().zip(rows) {
        std::fs::write(&file.path, rows).unwrap();
    }
    let paths = files.map(|file| PathBuf::from(file.path));
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio.drop_paths(
            &ExternalPaths(paths.into_iter().collect()),
            None,
            window,
            cx,
        );
        studio
    });
    cx.simulate_resize(size(px(1280.), px(720.)));
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.activate_window());
    mounted_frame(cx);
    (studio, cx)
}

fn detail(studio: &gpui::Entity<Studio>, cx: &gpui::VisualTestContext) -> String {
    studio.read_with(cx, |studio, _| {
        let visit = studio.drop_visit.as_ref().unwrap();
        visit.page.detail().to_owned()
    })
}

fn pick(
    studio: &gpui::Entity<Studio>,
    cx: &mut gpui::VisualTestContext,
    wanted: impl Fn(&Pick) -> bool,
) {
    studio.update_in(cx, |studio, window, cx| {
        let page = &studio.drop_visit.as_ref().unwrap().page;
        let at = (0..).map_while(|at| page.pick(at));
        let at = { at.into_iter() }.position(|pick| wanted(&pick)).unwrap();
        studio.intake_pick(at, window, cx);
    });
    mounted_frame(cx);
}

#[gpui::test]
fn the_review_counts_real_rows_and_a_rule_changes_them_before_anything_is_made(
    app: &mut gpui::TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let orders = "No,Amount,Note\n1,10,a\n2,20,b\n3,30,c\n0004,40,d\n5,50,e\n";
    let invoices = "No,Amount\n1,10\n2,20\n3,31\n4,40\n9,90\n";
    let (studio, cx) = reviewed(app, &folder, [orders, invoices]);
    let says = detail(&studio, cx);
    assert!(
        says.contains("3 of 5 rows match · 2 only in orders · 2 only in invoices"),
        "{says}"
    );
    assert!(says.contains("Columns compared\nAmount"), "{says}");
    assert!(
        says.contains("Note"),
        "what is left out has its name: {says}"
    );
    pick(&studio, cx, |pick| matches!(pick, Pick::Rule));
    let says = detail(&studio, cx);
    assert!(
        says.contains("4 of 5 rows match · 1 only in orders · 1 only in invoices"),
        "{says}"
    );
    // One press takes a value as text, the next one as a number again.
    let numbers = |cx: &gpui::VisualTestContext| {
        studio.read_with(cx, |studio, _| {
            let visit = studio.drop_visit.as_ref().unwrap();
            visit.suggested_values()[0].1 != inspect::EXACT
        })
    };
    assert!(numbers(cx));
    pick(&studio, cx, |pick| matches!(pick, Pick::AsText(_)));
    assert!(!numbers(cx));
    pick(&studio, cx, |pick| matches!(pick, Pick::AsText(_)));
    assert!(numbers(cx));
    studio.read_with(cx, |studio, _| assert!(studio.nothing_open));
    pick(&studio, cx, |pick| matches!(pick, Pick::Apply(_)));
    wait_for_dropped_run(&studio, cx);
    mounted_frame(cx);
    // What Compare found is what the review promised.
    let says = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    let words = "Different: 1, Only in orders: 1, Only in invoices: 1, Same: 3";
    assert!(says.contains(words), "{says}");
}

/// The rule that ties more rows is offered in the head of Results too. One press
/// changes the key and compares again, and one Undo takes only that back.
#[gpui::test]
fn the_rule_in_the_head_of_results_is_one_edit_and_compares_again(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let orders = "No,Amount\n1,10\n2,20\n3,30\n0004,40\n5,50\n";
    let invoices = "No,Amount\n1,10\n2,20\n3,31\n4,40\n9,90\n";
    let (studio, cx) = reviewed(app, &folder, [orders, invoices]);
    pick(&studio, cx, |pick| matches!(pick, Pick::Apply(_)));
    wait_for_dropped_run(&studio, cx);
    mounted_frame(cx);
    let says = |cx: &mut gpui::VisualTestContext| {
        cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()))
    };
    let first = "Different: 1, Only in orders: 2, Only in invoices: 2, Same: 2";
    assert!(says(cx).contains(first));
    let edits = |cx: &gpui::VisualTestContext| {
        studio.read_with(cx, |studio, _| {
            let draft = studio.document.editable().unwrap();
            (draft.editor().undo_depth(), draft.document().clone())
        })
    };
    let (depth, before) = edits(cx);
    assert_eq!(depth, 1);
    assert!(says(cx).contains("Ignore leading zeros · 1 more"));
    let button = cx.debug_bounds("results-use-rule").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.simulate_click(button.center(), Default::default());
    let second = "Different: 1, Only in orders: 1, Only in invoices: 1, Same: 3";
    wait_until(cx, second, |cx| says(cx).contains(second));
    assert!(cx.debug_bounds("results-use-rule").is_none());
    studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form(), "the form of the step was not left");
    });
    assert_eq!(edits(cx).0, 2);
    studio.update_in(cx, |studio, window, cx| studio.undo(window, cx));
    mounted_frame(cx);
    let (depth, now) = edits(cx);
    assert_eq!(depth, 1);
    assert_eq!(now.body(), before.body());
    // What the rows say is of another key now, so nothing is offered on them.
    assert!(cx.debug_bounds("results-use-rule").is_none());
}

/// Beside a narrow table the chosen row stands with both values large, and it
/// goes where there is no room for it.
#[gpui::test]
fn the_chosen_row_stands_beside_the_differences(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    // Short numeric changes fit in the grid. Long notes need the detail beside it.
    let orders = "No,Note\n1,same\n2,Delivery on Monday\n3,same\n5,Delivery on Friday\n";
    let invoices = "No,Note\n1,same\n2,Delivery on Sunday\n3,same\n9,Delivery on Monday\n";
    let (studio, cx) = reviewed(app, &folder, [orders, invoices]);
    compare_by_no(&studio, cx);
    wait_for_dropped_run(&studio, cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    mounted_frame(cx);
    let table = cx.debug_bounds("result-rows").unwrap();
    let chosen = cx.debug_bounds("difference-chosen").unwrap();
    assert!(table.right() <= chosen.left());
    // Without a choice it is the first row, which differs in one column.
    assert!(cx.debug_bounds("difference-chosen-key-0-0").is_some());
    assert!(cx.debug_bounds("difference-chosen-0").is_some());
    let values = studio.read_with(cx, |studio, cx| {
        let shown = studio.results.as_ref().unwrap().differences().unwrap();
        assert!(
            shown
                .caption(crate::studio::Locale::En, cx)
                .ends_with("matched by No")
        );
        shown.large(0, cx).1.map(|(text, _)| text)
    });
    assert_eq!(values, ["Delivery on Monday", "Delivery on Sunday"]);
    cx.simulate_resize(size(px(1366.), px(768.)));
    mounted_frame(cx);
    let detail = cx.debug_bounds("difference-chosen").unwrap();
    for side in ["difference-chosen-0-0", "difference-chosen-0-1"] {
        let note = cx.debug_bounds(side).unwrap();
        assert_eq!(detail.intersect(&note), note, "{side} needs scrolling");
    }
    let other = cx.debug_bounds("difference-row-1").unwrap();
    cx.simulate_click(other.center(), Default::default());
    mounted_frame(cx);
    assert!(cx.debug_bounds("difference-chosen").is_some());
    assert!(cx.debug_bounds("difference-chosen-key-1-0").is_some());
    assert!(cx.debug_bounds("difference-chosen-0").is_none());
    cx.simulate_resize(size(px(480.), px(720.)));
    mounted_frame(cx);
    assert!(cx.debug_bounds("result-rows").is_some());
    assert!(cx.debug_bounds("difference-chosen").is_none());
}

/// Many wide letters before the place that differs: the value begins later, and
/// the place is on one of its three lines at every width.
#[gpui::test]
fn the_difference_in_a_large_value_is_in_sight(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let rows = ["5", "8"].map(|last| {
        let long = "W".repeat(80);
        format!("No,Code,Shop,Note\n1,{long}{last},Shop {last},Note {last}\n2,same,A,B\n")
    });
    let (studio, cx) = reviewed(app, &folder, [&rows[0], &rows[1]]);
    compare_by_no(&studio, cx);
    wait_for_dropped_run(&studio, cx);
    let mut narrow = f32::MAX;
    for width in [
        1920., 1440., 1280., 1160., 1100., 1060., 1020., 980., 940., 900.,
    ] {
        cx.simulate_resize(size(px(width), px(900.)));
        mounted_frame(cx);
        let Some(value) = cx.debug_bounds("difference-chosen-0-0") else {
            continue;
        };
        let room = f32::from(value.size.width);
        narrow = narrow.min(room);
        let (measured, values) = studio.read_with(cx, |studio, cx| {
            let shown = studio.results.as_ref().unwrap().differences().unwrap();
            shown.large(0, cx)
        });
        assert!((room - measured).abs() < 1., "{room} is not {measured}");
        for ((text, line), last) in values.into_iter().zip(["5", "8"]) {
            assert!(text.ends_with(last));
            assert!(line < 3, "{room} px: {text} differs on line {line}");
        }
    }
    assert!(narrow < 160., "a narrow place was not tried: {narrow}");
}

/// Where the names come from waits behind a mark. The words come at once when
/// the last run did not find a column that the steps know.
#[gpui::test]
fn the_names_from_the_workflow_are_news_only_when_they_are_old(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let orders = "No,Amount\n1,10\n2,20\n";
    let (studio, cx) = reviewed(app, &folder, [orders, "No,Amount\n1,10\n2,21\n"]);
    pick(&studio, cx, |pick| matches!(pick, Pick::Apply(_)));
    wait_for_dropped_run(&studio, cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    mounted_frame(cx);
    let mark = cx.debug_bounds("columns-from-workflow").unwrap();
    assert_eq!(mark.size, size(px(16.), px(16.)));
    assert!(cx.debug_bounds("columns-out-of-date").is_none());
    let renamed = orders.replace("Amount", "Total");
    std::fs::write(folder.path().join("orders.csv"), renamed).unwrap();
    studio.update(cx, |studio, _| studio.results = None);
    run_dropped_workflow(&studio, cx);
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| assert!(studio.last_report().is_some()));
    assert!(cx.debug_bounds("columns-out-of-date").is_some());
}

#[gpui::test]
fn a_key_that_repeats_says_why_it_cannot_be_used(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let rows = "No,Shop\n1,A\n2,A\n3,B\n";
    let (studio, cx) = reviewed(app, &folder, [rows, rows]);
    pick(&studio, cx, |pick| matches!(pick, Pick::ReviewKey));
    for side in 0..2 {
        pick(
            &studio,
            cx,
            |pick| matches!(pick, Pick::KeyColumn(at, name) if *at == side && name == "Shop"),
        );
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    mounted_frame(cx);
    let says = detail(&studio, cx);
    assert!(
        says.contains("One value of Shop stands in more than one row of orders"),
        "{says}"
    );
    studio.read_with(cx, |studio, _| {
        let page = &studio.drop_visit.as_ref().unwrap().page;
        let applies = |pick: Pick| matches!(pick, Pick::Apply(_));
        assert!(!(0..).map_while(|at| page.pick(at)).any(applies));
    });
    pick(&studio, cx, |pick| matches!(pick, Pick::UseSuggestion));
    assert!(detail(&studio, cx).contains("3 of 3 rows match"));
}

#[gpui::test]
fn pairs_beyond_the_limit_are_seen_before_the_press(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let rows = wide_csv(20);
    let (studio, cx) = reviewed(app, &folder, [&rows, &rows]);
    studio.read_with(cx, |studio, _| {
        assert!(studio.drop_visit.as_ref().unwrap().page.shows_left_out());
    });
    let says = detail(&studio, cx);
    assert!(
        says.contains("Amount17") && says.contains("Amount19"),
        "{says}"
    );
}

#[gpui::test]
fn home_asks_for_two_files_among_its_starts(app: &mut gpui::TestAppContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio
    });
    for (width, height) in [(1440., 900.), (640., 430.)] {
        cx.simulate_resize(size(px(width), px(height)));
        mounted_frame(cx);
        let button = cx.debug_bounds("home-compare-files").unwrap();
        assert!(
            button.left() >= px(0.) && button.right() <= px(width),
            "{width}"
        );
    }
    cx.simulate_resize(size(px(1440.), px(900.)));
    mounted_frame(cx);
    let button = cx.debug_bounds("home-compare-files").unwrap();
    cx.simulate_click(button.center(), Default::default());
    assert!(cx.did_prompt_for_paths());
    let _ = studio;
}

#[gpui::test]
fn review_disables_create_above_the_source_schema_limit(app: &mut gpui::TestAppContext) {
    use lensweft_editor::workflow::column_identity::authoring_provider::MAX_SESSION_SCHEMA_COLUMNS;

    app.update(crate::ui::init_studio_kit);
    let folder = tempfile::tempdir().unwrap();
    let [a, b] = [csv(&folder, "wide.csv"), csv(&folder, "short.csv")];
    let columns = MAX_SESSION_SCHEMA_COLUMNS + 1;
    std::fs::write(&a.path, wide_csv(columns)).unwrap();
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        let paths = ExternalPaths([a.path.into(), b.path.into()].into_iter().collect());
        studio.drop_paths(&paths, None, window, cx);
        studio
    });
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        let visit = studio.drop_visit.as_ref().unwrap();
        assert!(matches!(visit.page.pick(0), Some(Pick::Cancel)));
        assert!(visit.page.pick(1).is_none());
        let detail = visit.page.detail();
        for word in [
            "wide".to_owned(),
            columns.to_string(),
            MAX_SESSION_SCHEMA_COLUMNS.to_string(),
        ] {
            assert!(detail.contains(&word), "{detail}");
        }
    });
}

#[gpui::test]
fn manual_key_picker_can_restore_the_complete_suggestion(app: &mut gpui::TestAppContext) {
    app.update(crate::ui::init_studio_kit);
    let folder = tempfile::tempdir().unwrap();
    let [a, b] = [csv(&folder, "first.csv"), csv(&folder, "second.csv")];
    for file in [&a, &b] {
        std::fs::write(&file.path, "Part,Batch\nA,1\nA,2\nB,1\nB,2\n").unwrap();
    }
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        let paths = ExternalPaths([a.path.into(), b.path.into()].into_iter().collect());
        studio.drop_paths(&paths, None, window, cx);
        studio
    });
    mounted_frame(cx);
    cx.update(|window, app| {
        studio.update(app, |studio, cx| {
            let visit = studio.drop_visit.as_ref().unwrap();
            let Some(Pick::Apply(original)) = visit.page.pick(0) else {
                panic!("expected the initial key suggestion");
            };
            assert_eq!(original.len(), 2);
            studio.intake_pick(1, window, cx);
            studio.intake_pick(0, window, cx);
            // Two right columns, then the route back to the suggestion.
            studio.intake_pick(2, window, cx);
            let visit = studio
                .drop_visit
                .as_ref()
                .expect("review should remain open");
            let Some(Pick::Apply(restored)) = visit.page.pick(0) else {
                panic!("expected the complete suggestion");
            };
            assert_eq!(restored, original);
            assert!(
                visit
                    .page
                    .detail()
                    .contains("Only missing rows will be found.")
            );
            assert!(visit.manual_left.is_none());
            studio.intake_pick(1, window, cx);
            studio.intake_pick(0, window, cx);
            studio.intake_pick(0, window, cx);
            let visit = studio.drop_visit.as_ref().unwrap();
            assert!(matches!(visit.page.pick(0), Some(Pick::Apply(key)) if key.len() == 1));
            assert!(visit.page.detail().contains("Columns compared\nBatch"));
            studio.intake_pick(1, window, cx);
            let visit = studio.drop_visit.as_ref().unwrap();
            assert!(matches!(visit.page.pick(0), Some(Pick::Apply(key)) if key == original));
            assert!(studio.nothing_open);
        });
    });
}

#[gpui::test]
fn a_second_drop_cannot_replace_a_reading_visit_and_escape_cancels_it(
    app: &mut gpui::TestAppContext,
) {
    app.update(crate::ui::init_studio_kit);
    let folder = tempfile::tempdir().unwrap();
    let first = csv(&folder, "first.csv");
    let second = csv(&folder, "second.csv");
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio
    });
    cx.update(|window, app| {
        studio.update(app, |studio, cx| {
            let drop = |source: Source| ExternalPaths([source.path.into()].into_iter().collect());
            studio.drop_paths(&drop(first), None, window, cx);
            let visit = studio.drop_visit.as_ref().unwrap();
            let token = visit.token.clone();
            studio.drop_paths(&drop(second), None, window, cx);
            assert!(Rc::ptr_eq(
                &studio.drop_visit.as_ref().unwrap().token,
                &token
            ));
            studio.intake_key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("escape").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            assert!(studio.drop_visit.is_none());
        })
    });
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.nothing_open && studio.drop_visit.is_none());
    });
}

#[gpui::test]
fn home_preserves_an_open_draft_and_opens_the_comparison_in_a_second_window(
    app: &mut gpui::TestAppContext,
) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
    });
    let folder = tempfile::tempdir().unwrap();
    let a = csv(&folder, "before.csv");
    let b = csv(&folder, "after.csv");
    let mut inputs = [csv(&folder, "unsaved.csv")];
    let (tables, _) = prepared(&mut inputs);
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        let workflow = onboarding::Example::Blank.draft().unwrap();
        let mut draft = Draft::from_template(workflow);
        let slot = draft.root().target(0).slot;
        author::author(&mut draft, slot, &inputs, &tables, &[], &[], Locale::En).unwrap();
        studio.replace_document(Document::Editable(Box::new(draft)), "", window, cx);
        studio.open_home(window, cx);
        studio
    });
    let before = studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.document().clone()
    });
    mounted_frame(cx);
    cx.update(|window, app| {
        studio.update(app, |studio, cx| {
            let paths = ExternalPaths([a.path.into(), b.path.into()].into_iter().collect());
            studio.drop_paths(&paths, None, window, cx);
        })
    });
    mounted_frame(cx);
    cx.simulate_keystrokes("enter");
    mounted_frame(cx);
    let new = cx.update(|window, app| {
        let original = studio.read(app);
        assert!(original.home.is_some() && original.in_memory.is_none());
        let draft = original.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(draft.document(), &before);
        let windows = app.windows();
        assert_eq!(windows.len(), 2);
        let new = { windows.into_iter() }.find(|id| *id != window.window_handle());
        new.unwrap().downcast::<Studio>().unwrap()
    });
    // Compare was pressed for these two files, so the comparison runs, but only
    // in its own window and as soon as that is in front.
    let mut front = gpui::VisualTestContext::from_window(new.into(), cx);
    let studio = new.root(&mut front).unwrap();
    mounted_frame(&mut front);
    studio.read_with(&front, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(draft.document().body().len(), 3);
    });
    front.update(|window, _| window.activate_window());
    wait_for_dropped_run(&studio, &mut front);
    studio.read_with(&front, |studio, _| {
        let report = studio.last_report().expect("the comparison ran");
        assert_eq!(report.terminal, Terminal::Succeeded);
    });
}

#[gpui::test]
fn canvas_accepts_gpui_external_paths_at_a_painted_gap(app: &mut gpui::TestAppContext) {
    use gpui::{FileDropEvent, InputEvent};
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
    });
    let folder = tempfile::tempdir().unwrap();
    let source = csv(&folder, "one.csv");
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        let workflow = onboarding::Example::Blank.draft().unwrap();
        studio.replace_document(
            Document::Editable(Box::new(Draft::from_template(workflow))),
            "",
            window,
            cx,
        );
        studio
    });
    cx.simulate_resize(size(px(1280.), px(720.)));
    cx.update(|window, _| window.activate_window());
    mounted_frame(cx);
    let bounds = cx.debug_bounds("designer-scroll").unwrap();
    let position = point(bounds.center().x, bounds.top() + px(24.));
    cx.update(|window, cx| {
        assert!(Bounds::new(point(px(0.), px(0.)), window.viewport_size()).contains(&position));
        window.dispatch_event(
            FileDropEvent::Entered {
                position,
                paths: ExternalPaths([source.path.into()].into_iter().collect()),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(FileDropEvent::Pending { position }.to_platform_input(), cx);
    });
    mounted_frame(cx);
    assert!(cx.debug_bounds("file-drop-message").is_some());
    cx.update(|window, cx| {
        window.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
    });
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert_eq!(
            studio.document.editable().unwrap().document().body().len(),
            1
        );
        assert!(studio.in_memory.is_none());
    });
    // Only a workflow of two files and their comparison starts without its Run.
    studio.update_in(cx, |studio, window, cx| {
        studio.compare_once(dropped_run::GivenFiles::default(), window, cx);
        assert!(studio.unasked.is_none() && studio.in_memory.is_none());
    });
    run_dropped_workflow(&studio, cx);
    studio.read_with(cx, |studio, _| {
        use lensweft_runtime::runtime_v1::Value;
        let report = studio.last_report().unwrap();
        assert_eq!(report.terminal, Terminal::Succeeded);
        let (_, Value::Table(table)) = report.outputs.last().unwrap() else {
            panic!("expected the dropped table")
        };
        assert_eq!(table.rows()[0].cells(), ["A", "10"]);
    });
}

#[gpui::test]
fn dropped_csv_and_xlsx_keep_the_renamed_pair_and_run_setup_files(app: &mut gpui::TestAppContext) {
    use lensweft_runtime::{
        file_grants::FileGrants,
        runtime_v1::{Host, Request, RunKey, Terminal, Value, run_up_to},
    };
    use lensweft_wait::{Deadline, StopSignal};
    use sha2::{Digest, Sha256};
    use std::time::Duration;

    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
    });
    let folder = tempfile::tempdir().unwrap();
    let before = csv(&folder, "Đơn hàng.csv");
    std::fs::write(
        &before.path,
        "ID,OldAmount,OldNote,SKU\nA,10,alpha,0001\nB,20,beta,2\n",
    )
    .unwrap();
    let rows = workbook::rows(&[
        &["ID", "NewAmount", "NewNote", "SKU"],
        &["A", "10", "gamma", "1"],
        &["B", "25", "delta", "2"],
    ]);
    let after = excel(&folder, &[("Data", &rows)]);
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio
    });
    cx.simulate_resize(size(px(1280.), px(720.)));
    cx.update(|window, _| window.activate_window());
    cx.update(|window, _| window.activate_window());
    mounted_frame(cx);
    cx.update(|window, app| {
        studio.update(app, |studio, cx| {
            let paths = ExternalPaths(
                [before.path.into(), after.path.into()]
                    .into_iter()
                    .collect(),
            );
            studio.drop_paths(&paths, None, window, cx);
        });
    });
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        let detail = studio.drop_visit.as_ref().unwrap().page.detail();
        assert!(
            detail.contains("OldAmount = NewAmount · Number"),
            "{detail}"
        );
        assert!(
            detail.contains("Columns compared\nSKU · Exact text\n"),
            "{detail}"
        );
        assert!(detail.contains("Absent cells read as blank"), "{detail}");
        assert!(
            detail.contains("Left out of the first table (1) · OldNote"),
            "{detail}"
        );
        assert!(
            detail.contains("Left out of the second table (1) · NewNote"),
            "{detail}"
        );
    });
    // Compare is a press that asks for the answer, and the two files were given
    // to this window a moment ago. So it runs once by itself: only from this
    // dialog, only while the workflow has nothing but the two reads and their
    // comparison, and one Undo still takes all three steps away.
    cx.simulate_keystrokes("enter");
    mounted_frame(cx);
    // The next run asks as always.
    wait_for_dropped_run(&studio, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    mounted_frame(cx);
    cx.simulate_keystrokes("ctrl-f5");
    mounted_frame(cx);
    assert!(cx.debug_bounds("run-file-0").is_some());
    assert!(cx.debug_bounds("run-file-1").is_some());
    // A remembered literal path no longer offers confirmation when ready.
    let restored = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("run-file-confirm-0").is_none()
            && cx.debug_bounds("run-file-confirm-1").is_none()
    };
    wait_until(cx, "both dropped files", |cx| restored(cx));
    assert!(!cx.has_pending_prompt());

    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        let body = draft.document().body();
        assert_eq!(body.len(), 3);
        assert_eq!(studio.read_file_choices.len(), 2);
        let Node::Action {
            id,
            action: Action::Catalog(compare),
        } = &body[2]
        else {
            panic!("expected Compare action");
        };
        let differences = &compare.bindings().outputs["table"];
        let wire = draft.portable_test_wire().unwrap();
        let key = RunKey {
            workflow_id: draft.document().id().clone(),
            revision: draft.document().revision(),
            revision_hash: Sha256::digest(&wire).into(),
            generation: 1,
        };
        let mut files = FileGrants::for_run(key.clone());
        let control = Arc::new(StopSignal::default().control());
        let deadline = Deadline::after(Duration::from_secs(30)).unwrap();
        for (node, file) in &studio.read_file_choices {
            let selected = file.reopen(control.clone(), deadline).unwrap();
            files.grant(node.clone(), file.scope().to_owned(), selected);
        }
        let run = run_up_to(
            Request {
                workflow: &wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &Default::default(),
                control: &control,
                deadline,
            },
            Host {
                files: &files,
                ..Host::default()
            },
            id,
            &|_| {},
        );
        let report = run.report;
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert!(run.reached);
        let (_, Value::Table(table)) = report
            .outputs
            .iter()
            .find(|(id, _)| id == differences)
            .unwrap()
        else {
            panic!("expected the differences table");
        };
        assert_eq!(table.rows().len(), 2);
        assert_eq!(&table.rows()[0].cells()[..3], ["A", "0001", "1"]);
        assert_eq!(&table.rows()[1].cells()[..5], ["B", "2", "2", "20", "25"]);
    });
}

/// The files of a dropped comparison are being opened, and nothing ran yet.
fn opening<'a>(
    app: &'a mut gpui::TestAppContext,
    folder: &tempfile::TempDir,
) -> (gpui::Entity<Studio>, &'a mut gpui::VisualTestContext) {
    let (studio, cx) = reviewed(app, folder, ["No,Amount\n1,10\n", "No,Amount\n1,11\n"]);
    studio.update_in(cx, |studio, window, cx| {
        let page = &studio.drop_visit.as_ref().unwrap().page;
        let mut picks = (0..).map_while(|at| page.pick(at));
        let at = picks.position(|pick| matches!(pick, Pick::Apply(_)));
        studio.intake_pick(at.unwrap(), window, cx);
    });
    cx.run_until_parked();
    // The next frame begins the run, and no file has answered.
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx);
    });
    studio.read_with(cx, |studio, _| {
        let panel = studio.in_memory.as_ref().expect("the run began");
        assert!(panel.execution_status(studio).is_some());
        assert!(studio.last_report().is_none());
    });
    (studio, cx)
}

fn add_log(studio: &mut Studio) {
    let draft = studio.document.editable_mut().unwrap();
    let target = draft.root().target(3);
    let action = Action::Log {
        message: "added".into(),
    };
    draft.insert_action(&target, action).unwrap();
}

fn away_and_back(cx: &mut gpui::VisualTestContext) {
    cx.deactivate_window();
    mounted_frame(cx);
    cx.update(|window, _| window.activate_window());
    for _ in 0..10 {
        mounted_frame(cx);
        std::thread::sleep(std::time::Duration::from_millis(5));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
}

/// "Compare" is a yes to one run of the workflow that it made. What the user
/// left or changed meanwhile never starts by itself.
#[gpui::test]
fn a_dropped_run_that_was_left_never_starts_by_itself(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = opening(app, &folder);
    studio.update_in(cx, |studio, window, cx| {
        studio.leave_run(window, cx);
        assert!(studio.in_memory.is_none());
        add_log(studio);
    });
    away_and_back(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.last_report().is_none(), "it ran by itself");
        assert!(studio.in_memory.is_none(), "it asks by itself");
    });
}

/// The same without an edit: leaving it was the answer.
#[gpui::test]
fn a_dropped_run_that_was_closed_stays_closed(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = opening(app, &folder);
    studio.update_in(cx, |studio, window, cx| studio.leave_run(window, cx));
    away_and_back(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.last_report().is_none() && studio.in_memory.is_none());
    });
}

/// The window was behind another one, and the workflow is another one now. Undo
/// gives the steps back, not the permission.
#[gpui::test]
fn an_edit_ends_a_dropped_run_that_still_waits(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = reviewed(app, &folder, ["No,Amount\n1,10\n", "No,Amount\n1,11\n"]);
    cx.deactivate_window();
    pick(&studio, cx, |pick| matches!(pick, Pick::Apply(_)));
    studio.update_in(cx, |studio, window, cx| {
        assert!(studio.in_memory.is_none() && studio.last_report().is_none());
        add_log(studio);
        studio.undo(window, cx);
        assert_eq!(
            studio.document.editable().unwrap().document().body().len(),
            3
        );
    });
    away_and_back(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.last_report().is_none() && studio.in_memory.is_none());
    });
}

/// A disk that takes its time is not waited for in silence. The setup shows
/// what it is about, and it still starts by itself.
#[gpui::test]
fn a_slow_disk_shows_the_setup_that_starts_by_itself(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = reviewed(app, &folder, ["No,Amount\n1,10\n", "No,Amount\n1,11\n"]);
    studio.update(cx, |studio, _| {
        studio.fake_slow_disk = std::time::Duration::from_secs(2);
    });
    cx.simulate_keystrokes("enter");
    mounted_frame(cx);
    let wait = |cx: &mut gpui::VisualTestContext, time| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(time));
        mounted_frame(cx);
    };
    assert!(cx.debug_bounds("run-file-0").is_none(), "it asks at once");
    wait(cx, 600);
    assert!(
        cx.debug_bounds("run-file-0").is_some(),
        "it waits in silence"
    );
    assert!(spoken(cx).contains("The run starts when the files are open."));
    wait(cx, 1_500);
    says(cx, "Different: 1");
    assert_eq!(runs(&studio, cx), 1);
}

/// A drive that never answers ends in words and not in a wait.
#[gpui::test]
fn a_disk_that_never_answers_is_said_and_nothing_runs(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, _, cx) = compared_with_another(app, &folder);
    let before = runs(&studio, cx);
    studio.update(cx, |studio, _| {
        studio.fake_slow_disk = std::time::Duration::from_secs(3_600);
    });
    click(cx, "results-use-rule");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    says(cx, "april.csv · Table: invoices");
    says(cx, "the disk does not answer. Choose a file.");
    assert_eq!(runs(&studio, cx), before);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.in_memory.as_ref().unwrap().opens_files());
    });
}

/// Files that are dropped while it runs are not lost without a word.
#[gpui::test]
fn files_dropped_during_a_run_are_answered(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = opening(app, &folder);
    let (worker_reached, resume) =
        studio.read_with(cx, |studio, _| studio.in_memory.as_ref().unwrap().hold());
    cx.run_until_parked();
    let patience = std::time::Duration::from_secs(30);
    worker_reached.recv_timeout(patience).unwrap();
    let paths = ["orders.csv", "invoices.csv"].map(|name| folder.path().join(name));
    studio.update_in(cx, |studio, window, cx| {
        let paths = ExternalPaths(paths.into_iter().collect());
        studio.drop_paths(&paths, None, window, cx);
        assert!(studio.drop_visit.is_none());
    });
    says(cx, "Drop the files again when the run has ended.");
    resume.send(()).unwrap();
    wait_for_dropped_run(&studio, cx);
}

/// Stop while it runs by itself is an end like any other.
#[gpui::test]
fn stop_ends_a_dropped_run_for_good(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = opening(app, &folder);
    let (worker_reached, resume) =
        studio.read_with(cx, |studio, _| studio.in_memory.as_ref().unwrap().hold());
    cx.run_until_parked();
    let patience = std::time::Duration::from_secs(30);
    worker_reached.recv_timeout(patience).unwrap();
    mounted_frame(cx);
    cx.simulate_keystrokes("shift-f5");
    resume.send(()).unwrap();
    wait_until(cx, "the end of the run", |cx| {
        studio.read_with(cx, |studio, _| studio.in_memory.is_none())
    });
    let ended = |cx: &gpui::VisualTestContext| {
        studio.read_with(cx, |studio, _| {
            assert!(studio.in_memory.is_none(), "it is still running");
            studio.last_run().map(|(_, run)| run.run)
        })
    };
    let run = ended(cx);
    assert!(run.is_some());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    away_and_back(cx);
    assert_eq!(ended(cx), run, "another run came by itself");
}

/// The result of the two dropped files, and then of the first one and another.
fn compared_with_another<'a>(
    app: &'a mut gpui::TestAppContext,
    folder: &tempfile::TempDir,
) -> (
    gpui::Entity<Studio>,
    PathBuf,
    &'a mut gpui::VisualTestContext,
) {
    compared_before(app, folder, |_| {})
}

/// The same, with more steps after the comparison. They are not run.
fn compared_before<'a>(
    app: &'a mut gpui::TestAppContext,
    folder: &tempfile::TempDir,
    more: impl FnOnce(&mut Studio),
) -> (
    gpui::Entity<Studio>,
    PathBuf,
    &'a mut gpui::VisualTestContext,
) {
    let orders = "No,Amount\n1,10\n2,20\n3,30\n0004,40\n5,50\n";
    let invoices = "No,Amount\n1,10\n2,20\n3,31\n4,40\n9,90\n";
    let (studio, cx) = reviewed(app, folder, [orders, invoices]);
    pick(&studio, cx, |pick| matches!(pick, Pick::Apply(_)));
    wait_for_dropped_run(&studio, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    mounted_frame(cx);
    // Two of its keys are only written in another way, and all amounts differ.
    let other = place(folder, "april.csv");
    std::fs::write(&other, "No,Amount\n1,11\n2,21\n0003,31\n4,41\n").unwrap();
    studio.update_in(cx, |studio, window, cx| {
        more(studio);
        let body = studio.document.editable().unwrap().document().body();
        let compare = body[2].id().clone();
        studio.run_as(in_memory_run::Reach::UpTo(compare), None, window, cx);
    });
    mounted_frame(cx);
    click(cx, "run-file-browse-1");
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    mounted_frame(cx);
    click(cx, "runtime-v1-submit");
    says(cx, "Different: 2, Only in orders: 3, Only in invoices: 2");
    says(cx, "Ignore leading zeros · 2 more");
    (studio, other, cx)
}

fn click(cx: &mut gpui::VisualTestContext, id: &'static str) {
    if id == "runtime-v1-submit" {
        wait_until(cx, "the files of the setup to open", |cx| {
            cx.update(|window, cx| {
                let studio = window.root::<Studio>().flatten();
                let panel = studio.as_ref().map(|studio| &studio.read(cx).in_memory);
                !matches!(panel, Some(Some(panel)) if panel.opens_files())
            })
        });
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let at = cx.debug_bounds(id).unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::default());
    mounted_frame(cx);
}

fn says(cx: &mut gpui::VisualTestContext, words: &str) {
    wait_until(cx, words, |cx| spoken(cx).contains(words));
}

fn spoken(cx: &mut gpui::VisualTestContext) -> String {
    cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()))
}

/// Waits for what a disk or the thread of a run still has to give, and not for
/// a time. A slow computer only needs longer.
fn wait_until(
    cx: &mut gpui::VisualTestContext,
    what: &str,
    mut there: impl FnMut(&mut gpui::VisualTestContext) -> bool,
) {
    let begun = std::time::Instant::now();
    loop {
        mounted_frame(cx);
        if there(cx) {
            return;
        }
        if begun.elapsed() > std::time::Duration::from_secs(10) {
            let screen = cx.update(|w, _| w.debug_a11y_tree_json());
            let screen = screen.map(|tree| crate::ui::spoken(Some(tree)));
            panic!("waited 10 s for: {what}. On the screen: {screen:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
}

/// The rule goes on with the files that the shown result was made from, also
/// where the user chose another one than the step names.
#[gpui::test]
fn the_rule_compares_the_files_that_are_shown(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (_, _, cx) = compared_with_another(app, &folder);
    click(cx, "results-use-rule");
    says(cx, "Different: 4, Only in orders: 1");
}

fn runs(studio: &gpui::Entity<Studio>, cx: &gpui::VisualTestContext) -> u64 {
    studio.read_with(cx, |studio, _| studio.in_memory_generation)
}

/// One of them is another file by now, so the user is asked. The question is
/// about that file and never about the one that the step names.
#[gpui::test]
fn the_rule_asks_for_a_file_that_changed(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, other, cx) = compared_with_another(app, &folder);
    let before = runs(&studio, cx);
    std::fs::write(&other, "No,Amount\n1,10\n2,20\n").unwrap();
    click(cx, "results-use-rule");
    away_and_back(cx);
    says(cx, "april.csv · Table: invoices");
    says(
        cx,
        "This file has changed since the results that are shown.",
    );
    assert_eq!(runs(&studio, cx), before, "it ran with a file that changed");
    // It stays the choice, and Run is the yes to it.
    click(cx, "runtime-v1-submit");
    says(cx, "Only in orders: 3, Same: 2");
    assert_eq!(runs(&studio, cx), before + 1);
}

/// It is gone, and no other one takes its place.
#[gpui::test]
fn the_rule_says_which_file_is_gone(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, other, cx) = compared_with_another(app, &folder);
    let before = runs(&studio, cx);
    std::fs::remove_file(&other).unwrap();
    click(cx, "results-use-rule");
    away_and_back(cx);
    says(cx, "april.csv · Table: invoices");
    says(cx, "but it is not there any more. Choose a file.");
    click(cx, "runtime-v1-submit");
    away_and_back(cx);
    says(cx, "but it is not there any more. Choose a file.");
    assert_eq!(runs(&studio, cx), before, "it ran with another file");
    // The file of the workflow is one press away, and called by its name.
    says(cx, "Use workflow file · ");
    click(cx, "run-file-browse-1");
    std::fs::write(&other, "No,Amount\n1,10\n2,20\n").unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    mounted_frame(cx);
    click(cx, "runtime-v1-submit");
    says(cx, "Only in orders: 3, Same: 2");
}

/// The file of the second read is given to each run.
fn path_is_given(studio: &mut Studio) {
    let draft = studio.document.editable().unwrap();
    let mut wire: serde_json::Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
    wire["body"][1]["inputs"]["path"] = serde_json::json!({"kind": "variable", "id": "which"});
    let which = serde_json::json!({"id": "which", "name": "Which file", "type": "FilePath", "scope": "input"});
    wire["variables"].as_array_mut().unwrap().push(which);
    let wire = serde_json::to_vec(&wire).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("given.lwflow");
    std::fs::write(&path, wire).unwrap();
    studio.document = Document::open(path).unwrap();
    assert!(studio.document.editable().is_some());
}

/// A read whose path is given to the run keeps the file that was given.
#[gpui::test]
fn the_rule_keeps_the_file_that_was_given_to_the_run(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, other, cx) = compared_before(app, &folder, path_is_given);
    let before = runs(&studio, cx);
    std::fs::write(&other, "No,Amount\n1,10\n2,20\n").unwrap();
    click(cx, "results-use-rule");
    away_and_back(cx);
    says(cx, "april.csv · Table: invoices");
    says(
        cx,
        "This file has changed since the results that are shown.",
    );
    assert_eq!(runs(&studio, cx), before, "it ran with a file that changed");
    click(cx, "runtime-v1-submit");
    says(cx, "Only in orders: 3, Same: 2");
    assert_eq!(runs(&studio, cx), before + 1);
}

/// Unchanged, it is compared again with the one press.
#[gpui::test]
fn the_rule_compares_the_file_that_was_given_to_the_run(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, _, cx) = compared_before(app, &folder, path_is_given);
    let before = runs(&studio, cx);
    click(cx, "results-use-rule");
    says(cx, "Different: 4, Only in orders: 1");
    assert_eq!(runs(&studio, cx), before + 1);
}

/// Another workflow asks as with its Run button, for the files that are shown.
#[gpui::test]
fn the_rule_in_a_longer_workflow_asks_for_the_files_that_are_shown(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, _, cx) = compared_before(app, &folder, add_log);
    let before = runs(&studio, cx);
    click(cx, "results-use-rule");
    away_and_back(cx);
    says(cx, "orders.csv · Table: orders");
    says(cx, "april.csv · Table: invoices");
    assert_eq!(runs(&studio, cx), before);
    click(cx, "runtime-v1-submit");
    says(cx, "Different: 4, Only in orders: 1");
    assert_eq!(runs(&studio, cx), before + 1);
}

/// A step that sends something asks about it, after the rule as always.
#[gpui::test]
fn the_rule_never_sends_a_request_without_its_question(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, _, cx) = compared_before(app, &folder, |studio| {
        let answer = Id::new("answer").unwrap();
        let draft = studio.document.editable_mut().unwrap();
        let bindings = lensweft_editor::Bindings {
            inputs: [
                (
                    "host".into(),
                    lensweft_editor::Input::Text("orders.example.invalid".into()),
                ),
                (
                    "path".into(),
                    lensweft_editor::Input::Text("/orders".into()),
                ),
            ]
            .into(),
            outputs: [("text".into(), answer.clone())].into(),
        };
        let action = Action::catalog(
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_GET_VERSION,
            bindings,
        );
        let variable = lensweft_editor::Variable {
            id: answer,
            name: "Answer".into(),
            ty: lensweft_editor::Scalar::Text,
            scope: lensweft_editor::Scope::Local,
        };
        let target = draft.root().target(3);
        { draft.insert_action_with_local(&target, action.unwrap(), variable) }.unwrap();
        // Nothing may go out here, and other systems have no web steps.
        studio.fake_web = Some(web_run::FakeWeb {
            store: std::sync::Arc::new(lensweft_connections::MemoryStore::default()),
            send: |_, _, _, _| panic!("a request went out"),
        });
    });
    let before = runs(&studio, cx);
    click(cx, "results-use-rule");
    away_and_back(cx);
    says(cx, "april.csv · Table: invoices");
    assert!(!cx.has_pending_prompt());
    click(cx, "runtime-v1-submit");
    wait_until(cx, "the question about the request", |cx| {
        cx.has_pending_prompt()
    });
    assert_eq!(runs(&studio, cx), before);
}

/// The second press of a double press finds nothing left to do.
#[gpui::test]
fn the_rule_pressed_twice_runs_once(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, _, cx) = compared_with_another(app, &folder);
    let before = runs(&studio, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let at = cx.debug_bounds("results-use-rule").unwrap().center();
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.simulate_click(at, gpui::Modifiers::default());
    mounted_frame(cx);
    cx.simulate_click(at, gpui::Modifiers::default());
    says(cx, "Different: 4, Only in orders: 1");
    away_and_back(cx);
    assert_eq!(runs(&studio, cx), before + 1);
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 2);
    });
}

/// A key of two pairs of columns has a rule like a key of one.
#[gpui::test]
fn the_rule_changes_a_key_of_two_pairs(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let orders = "Shop,No,Amount\nA,1,10\nA,0002,20\nB,1,30\nB,0002,40\n";
    let invoices = "Shop,No,Amount\nA,1,10\nA,2,21\nB,1,30\nB,2,40\n";
    let (studio, cx) = reviewed(app, &folder, [orders, invoices]);
    studio.update_in(cx, |studio, window, cx| {
        let key = ["Shop", "No"].map(|name| ([name, name].map(str::to_owned), inspect::EXACT));
        studio.apply_intake(key.into(), window, cx);
    });
    says(cx, "Only in orders: 2, Only in invoices: 2, Same: 2");
    says(cx, "Ignore leading zeros · 2 more");
    click(cx, "results-use-rule");
    says(cx, "Different: 1, Same: 3");
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 2);
    });
}

/// The user chooses "No" as the key of both tables.
fn compare_by_no(studio: &gpui::Entity<Studio>, cx: &mut gpui::VisualTestContext) {
    wait_until(cx, "the review of the two files", |cx| {
        studio.read_with(cx, |studio, _| {
            { studio.drop_visit.as_ref() }.is_some_and(|visit| visit.page.pick(0).is_some())
        })
    });
    let asks = studio.read_with(cx, |studio, _| {
        let page = &studio.drop_visit.as_ref().unwrap().page;
        let mut picks = (0..).map_while(|at| page.pick(at));
        picks.any(|pick| matches!(pick, Pick::KeyColumn(..)))
    });
    if !asks {
        pick(studio, cx, |pick| matches!(pick, Pick::ReviewKey));
    }
    for side in 0..2 {
        pick(
            studio,
            cx,
            |pick| matches!(pick, Pick::KeyColumn(at, name) if *at == side && name == "No"),
        );
    }
    pick(studio, cx, |pick| matches!(pick, Pick::Apply(_)));
}

/// Two comparisons in one run. The offer is for the one that is shown, and it
/// changes that one.
#[gpui::test]
fn the_rule_is_for_the_comparison_that_is_shown(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let rows = ["No,Amount\nA,10\nB,20\n", "No,Amount\nX,10\nY,20\n"];
    let (studio, cx) = reviewed(app, &folder, rows);
    compare_by_no(&studio, cx);
    wait_for_dropped_run(&studio, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    mounted_frame(cx);
    assert!(cx.debug_bounds("differences-unmatched").is_some());
    let later = tempfile::tempdir().unwrap();
    let rows = [
        ("march.csv", "No,Amount\n1,10\n2,20\n0004,40\n"),
        ("april.csv", "No,Amount\n1,10\n2,20\n4,40\n"),
    ];
    let paths = rows.map(|(name, rows)| {
        let path = place(&later, name);
        std::fs::write(&path, rows).unwrap();
        path
    });
    studio.update_in(cx, |studio, window, cx| {
        studio.drop_paths(
            &ExternalPaths(paths.into_iter().collect()),
            None,
            window,
            cx,
        );
    });
    mounted_frame(cx);
    compare_by_no(&studio, cx);
    let compares = |cx: &gpui::VisualTestContext| {
        studio.read_with(cx, |studio, _| {
            let body = studio.document.editable().unwrap().document().body();
            assert_eq!(body.len(), 6);
            [2, 5].map(|at| match &body[at] {
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => action.clone(),
                _ => panic!("expected Compare"),
            })
        })
    };
    let before = compares(cx);
    let names = before
        .each_ref()
        .map(|one| one.bindings().outputs["table"].clone());
    studio.update(cx, |studio, _| studio.results = None);
    run_dropped_workflow(&studio, cx);
    let offers = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..20 {
            mounted_frame(cx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.debug_bounds("results-use-rule").map(|at| at.center())
    };
    says(cx, "Ignore leading zeros · ");
    assert!(offers(cx).is_some());
    // No row of the first one matched, and no rule would help.
    studio.update_in(cx, |studio, window, cx| {
        studio.open_result_named(names[0].as_str(), window, cx);
    });
    assert!(offers(cx).is_none(), "the offer is of the other comparison");
    assert!(cx.debug_bounds("differences-unmatched").is_some());
    studio.update_in(cx, |studio, window, cx| {
        studio.open_result_named(names[1].as_str(), window, cx);
    });
    says(cx, "Ignore leading zeros · ");
    let button = offers(cx).expect("its own offer is back");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.simulate_click(button, Default::default());
    mounted_frame(cx);
    let after = compares(cx);
    assert_eq!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
}

/// Two comparisons that each have a rule. The head has the one of the result
/// that is open, also beside the name of a result that is not the main one.
#[gpui::test]
fn each_open_comparison_has_its_rule(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let rows = [
        "No,Amount\n1,10\n2,20\n0003,30\n",
        "No,Amount\n1,10\n2,20\n3,30\n",
    ];
    let (studio, cx) = reviewed(app, &folder, rows);
    compare_by_no(&studio, cx);
    wait_for_dropped_run(&studio, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    mounted_frame(cx);
    let later = tempfile::tempdir().unwrap();
    let rows = [
        ("march.csv", "No,Amount\n1,10\n2,20\n0004,40\n0005,50\n"),
        ("april.csv", "No,Amount\n1,10\n2,20\n4,40\n5,50\n"),
    ];
    let paths = rows.map(|(name, rows)| {
        let path = place(&later, name);
        std::fs::write(&path, rows).unwrap();
        path
    });
    studio.update_in(cx, |studio, window, cx| {
        let paths = ExternalPaths(paths.into_iter().collect());
        studio.drop_paths(&paths, None, window, cx);
    });
    mounted_frame(cx);
    compare_by_no(&studio, cx);
    studio.update(cx, |studio, _| studio.results = None);
    run_dropped_workflow(&studio, cx);
    let made: Vec<_> = studio.read_with(cx, |studio, _| {
        let body = studio.document.editable().unwrap().document().body();
        let made = [2, 5].map(|at| match &body[at] {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => action.bindings().outputs["table"].clone(),
            _ => panic!("expected Compare"),
        });
        made.into()
    });
    for (table, words) in [(0, "1 more"), (1, "2 more"), (0, "1 more")] {
        studio.update_in(cx, |studio, window, cx| {
            studio.open_result_named(made[table].as_str(), window, cx);
        });
        says(cx, &format!("Ignore leading zeros · {words}"));
        assert!(cx.debug_bounds("results-use-rule").is_some());
    }
}

/// The key is far to the right, where the first rows of a run no longer have a
/// name for it. The run itself says that it is gone.
#[gpui::test]
fn a_renamed_key_far_to_the_right_is_news_too(app: &mut gpui::TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let table = |key: &str| {
        let heads: Vec<_> = (0..20).map(|at| format!("Note{at}")).collect();
        let row = |n: u32| format!("{}{n},{}", "x,".repeat(20), n * 10);
        format!("{},{key},Amount\n{}\n{}\n", heads.join(","), row(1), row(2))
    };
    let (studio, cx) = reviewed(app, &folder, [&table("No"), &table("No")]);
    compare_by_no(&studio, cx);
    wait_for_dropped_run(&studio, cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    mounted_frame(cx);
    assert!(cx.debug_bounds("columns-from-workflow").is_some());
    assert!(cx.debug_bounds("columns-out-of-date").is_none());
    std::fs::write(folder.path().join("orders.csv"), table("Number")).unwrap();
    studio.update(cx, |studio, _| studio.results = None);
    run_dropped_workflow(&studio, cx);
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        let report = studio.last_report().unwrap();
        assert_eq!(report.refused_column.as_deref(), Some("No"));
    });
    assert!(cx.debug_bounds("columns-out-of-date").is_some());
}

fn run_dropped_workflow(studio: &gpui::Entity<Studio>, cx: &mut gpui::VisualTestContext) {
    cx.simulate_keystrokes("ctrl-f5");
    mounted_frame(cx);
    let click = |cx: &mut gpui::VisualTestContext, id| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let at = cx.debug_bounds(id).unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::default());
        mounted_frame(cx);
    };
    assert!(cx.debug_bounds("run-file-0").is_some());
    if cx.debug_bounds("run-file-confirm-0").is_some() {
        click(cx, "run-file-confirm-0");
    }
    click(cx, "runtime-v1-submit");
    assert!(!cx.has_pending_prompt());
    wait_for_dropped_run(studio, cx);
}

fn wait_for_dropped_run(studio: &gpui::Entity<Studio>, cx: &mut gpui::VisualTestContext) {
    wait_until(cx, "the results of the run", |cx| {
        studio.read_with(cx, |studio, _| {
            studio.in_memory.is_none() && studio.last_report().is_some()
        })
    });
}

#[test]
fn drop_suggestion_40k_reports_exact_key_before_typed_values() {
    use std::{fmt::Write as _, time::Instant};

    let folder = tempfile::tempdir().unwrap();
    let sources = [csv(&folder, "first.csv"), csv(&folder, "second.csv")];
    for (side, source) in sources.iter().enumerate() {
        let mut text =
            String::from("ID,Amount,Date,Site,Team,Shift,State,Category,Tax,Total,Code,Note\n");
        for row in 1..=40_000 {
            let id = if side == 0 { row } else { 40_001 - row };
            writeln!(
                text,
                "I{id:06},{}.{:02},2026-12-{:02},North,Sales,Morning,Open,Local,1.20,3.45,R,Checked",
                id % 53,
                id % 100,
                id % 28 + 1,
            )
            .unwrap();
        }
        std::fs::write(&source.path, text).unwrap();
    }

    for _ in 0..3 {
        let mut sources = sources.clone();
        let start = Instant::now();
        let mut first = None;
        let outcome = inspect::inspect(&mut sources, Locale::En, &Cancel::default(), |line| {
            first = Some((start.elapsed(), line.to_owned()));
        })
        .ok()
        .unwrap();
        let elapsed = start.elapsed();
        let Outcome::Ready(ready) = outcome else {
            panic!("expected the complete comparison proposal");
        };
        let advice = ready.advice.expect("a comparison is proposed");
        let (exact, line) = first.expect("the exact proposal arrives before checking values");
        assert!(exact < elapsed);
        assert_eq!(line, advice.line);
        assert_eq!(advice.line, "Match by ID: 40,000 of 40,000 rows match");
        assert_eq!(advice.keys, [(["ID".into(), "ID".into()], inspect::EXACT)]);
        assert_eq!(advice.values.len(), 11);
        assert!(advice.values.iter().any(|(columns, rule)| {
            columns == &["Amount", "Amount"] && matches!(rule, JoinCompare::Number { .. })
        }));
        assert!(advice.values.iter().any(|(columns, rule)| {
            columns == &["Date", "Date"] && matches!(rule, JoinCompare::Date { .. })
        }));
        println!(
            "SPEED-1 exact_ms={} final_ms={} keys={:?} values={:?}",
            exact.as_millis(),
            elapsed.as_millis(),
            advice.keys,
            advice.values,
        );
    }
}

#[test]
fn drop_files_reader_failure_cancels_its_peer_and_keeps_the_error() {
    use lensweft_wait::{Deadline, StopSignal};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let stop = StopSignal::default();
    let control = stop.control();
    let cancelled = AtomicBool::new(false);
    let result = inspect::read_pair(&control, |at, pair| -> Result<(), Msg> {
        if at == 1 {
            return Err(CHANGED);
        }
        let deadline = Deadline::after(Duration::from_secs(2)).unwrap();
        cancelled.store(
            pair.delay(Duration::from_millis(100), deadline).is_err(),
            Ordering::Relaxed,
        );
        Err(CANCELLED)
    });
    assert!(cancelled.load(Ordering::Relaxed));
    assert_eq!(result, Err(CHANGED));
    assert!(stop.control().check().is_ok());
}
