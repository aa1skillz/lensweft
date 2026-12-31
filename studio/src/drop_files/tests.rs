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
use lensweft_runtime::{csv::Delimiter, table_intake::Format};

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
    let Outcome::Ready { tables, advice } = outcome else {
        panic!("expected a ready preview")
    };
    (tables, advice)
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
    assert_eq!(compare.values[0].left_name, "OldAmount (first)");
    assert_eq!(compare.values[0].right_name, "NewAmount (second)");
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
    assert_eq!(compare.values[0].left_name, "ID (first)");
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
    let (studio, cx) = app.add_window_view(|window, cx| {
        let mut studio = Studio::with_preferences(window, cx, Err(()));
        studio.start_at_home(window, cx);
        studio
    });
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
    cx.simulate_keystrokes("enter");
    mounted_frame(cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.home.is_none());
        assert_eq!(
            studio.document.editable().unwrap().document().body().len(),
            3
        );
        assert!(studio.in_memory.is_none());
    });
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
    cx.update(|window, app| {
        let original = studio.read(app);
        assert!(original.home.is_some());
        let draft = original.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(draft.document(), &before);
        let windows = app.windows();
        assert_eq!(windows.len(), 2);
        let new = windows
            .into_iter()
            .find(|id| *id != window.window_handle())
            .unwrap()
            .downcast::<Studio>()
            .unwrap();
        new.update(app, |studio, _, _| {
            let draft = studio.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(draft.document().body().len(), 3);
            assert!(studio.in_memory.is_none());
        })
        .unwrap();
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
    run_dropped_workflow(&studio, cx);
    studio.read_with(cx, |studio, _| {
        use lensweft_runtime::runtime_v1::{Terminal, Value};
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
    cx.simulate_keystrokes("enter");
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
    for _ in 0..30 {
        if restored(cx) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        mounted_frame(cx);
    }
    assert!(restored(cx), "both dropped files should be ready");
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
    for _ in 0..100 {
        if studio.read_with(cx, |studio, _| studio.last_report().is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        mounted_frame(cx);
    }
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
        let Outcome::Ready {
            advice: Some(advice),
            ..
        } = outcome
        else {
            panic!("expected the complete comparison proposal");
        };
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
