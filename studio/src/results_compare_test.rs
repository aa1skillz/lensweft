use super::*;
use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run};
use lensweft_runtime::{ReadError, runtime_v1::*};
use lensweft_wait::StopSignal;
use serde_json::{Value as Json, json};

#[allow(dead_code, reason = "Shared runtime fixture builders")]
#[rustfmt::skip]
#[path = "../../crates/lensweft-runtime/tests/support/tables.rs"]
mod tables;
use tables::*;

struct Files([String; 2]);
impl FileHost for Files {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }
    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        if read.path == "replacement.csv" {
            return Ok(b"key,first,second,status\n1,a,a,same\n".to_vec());
        }
        Ok(self.0[usize::from(read.path == "b.csv")]
            .as_bytes()
            .to_vec())
    }
}

fn comparison(rows: &str) -> Json {
    let pair = |name: &str| {
        let serial = if name == "key" { 1 } else { 2 };
        let column = |table| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":format!("column_p_{serial:016x}:{name}")});
        json!({"left":column("a"),"right":column("b"),"compare":{"left":json!({"kind":"text","ignore_case":false}),"right":json!({"kind":"text","ignore_case":false}),"ignore_spaces":false}})
    };
    let mut value = pair("value");
    value["label"] = json!("Value");
    value["left_name"] = json!("first");
    value["right_name"] = json!("second");
    let mut node = step(
        "compare",
        "data.join",
        json!({"left":from("a"),"right":from("b"),"options":literal("JSON",json!({
            "pairs":[pair("key")],"values":[value],"rows":rows,
            "status":{"name":"status","same":"same","only_left":"only first","only_right":"only second"}
        }))}),
        json!({"table":"out"}),
    );
    node["version"] = json!(3);
    node
}

fn fixture(a: &str, b: &str, steps: Vec<Json>) -> (Draft, RunReport) {
    let mut body = vec![read("read_a", "a.csv", "a"), read("read_b", "b.csv", "b")];
    body.extend(steps);
    let wire = wire(
        &[
            ("a", "DataTable", "local"),
            ("b", "DataTable", "local"),
            ("out", "DataTable", "output"),
            ("item", "Text", "local"),
            ("items", "List", "local"),
        ],
        body,
    );
    let report = Run {
        wire: &wire,
        columns: &[],
        files: &Files([a.into(), b.into()]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    let OpenedWorkflow::Editable(editor) = decode_for_run(&wire).unwrap() else {
        panic!("editable fixture")
    };
    (Draft::new(editor), report)
}

/// The threads of a comparison of these keys, all with other values.
pub(in crate::studio) fn strands(a: &[usize], b: &[usize]) -> Strands {
    let table = |keys: &[usize], value: &str| {
        let rows = keys.iter().map(|key| format!("{key},{value}\n"));
        format!("key,value\n{}", rows.collect::<String>())
    };
    let (draft, report) = fixture(&table(a, "x"), &table(b, "y"), vec![comparison("all")]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    capture(&draft, &report)[&0].strands.clone()
}

#[test]
fn states_counts_and_explicit_output_indices_with_equal_rows_included_or_omitted() {
    for mode in ["all", "different"] {
        let (draft, report) = fixture(
            "key,value\n1,a\n2,b\n3,c\n",
            "key,value\n1,z\n2,b\n4,d\n",
            vec![comparison(mode)],
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        let facts = capture(&draft, &report);
        let facts = &facts[&0];
        assert_eq!(facts.tables, ["a", "b"]);
        assert_eq!(facts.keys, [0]);
        assert_eq!(
            (facts.pairs[0].first, facts.pairs[0].second, facts.status),
            (1, 2, Some(3))
        );
        assert_eq!(facts.pairs[0].name, "Value");
        assert!(matches!(facts.pairs[0].compare, JoinCompare::Text { .. }));
        assert_eq!(
            (
                facts.same,
                facts.different,
                facts.only_first,
                facts.only_second
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(facts.equal_rows_omitted, mode == "different");
        let mut expected = vec![RowState::Different];
        if mode == "all" {
            expected.push(RowState::Same);
        }
        expected.extend([RowState::OnlyFirst, RowState::OnlySecond]);
        assert_eq!(
            facts.rows.iter().map(|row| row.state).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(facts.row(0).unwrap().changed, 1);
        assert_eq!(facts.row(99), None);
        assert_eq!(facts.differing_rows(0), Some(1));
        assert_eq!(facts.differing_rows(1), None);
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn comparison_facts_are_only_exposed_on_the_results_page(app: &mut gpui::TestAppContext) {
    use super::super::{
        Document, DraftPin, Studio,
        results::{Ended, Page},
    };
    use lensweft_runtime::run_control::RunIdentity;
    use std::{num::NonZeroU64, time::Duration};

    let (draft, report) = fixture("key,value\n1,a", "key,value\n1,b", vec![comparison("all")]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        s.show_ended_run(
            Ended {
                started: std::time::UNIX_EPOCH,
                utc_offset_seconds: Some(0),
                export_names: Default::default(),
                pin: DraftPin::current(s).unwrap(),
                identity: RunIdentity {
                    run: NonZeroU64::MIN,
                    attempt: NonZeroU64::MIN,
                    revision: [0; 32],
                },
                report,
                python: None,
                unsaved: false,
                stopped: false,
                sent_inputs: Vec::new(),
                files: Default::default(),
                took: Duration::ZERO,
                inside: None,
                until: None,
            },
            None,
            w,
            c,
        );
        let results = s.results.as_mut().unwrap();
        assert_eq!(results.page, Page::Results);
        assert_eq!(results.comparison().unwrap().different, 1);
        for page in [Page::Steps, Page::Earlier] {
            results.page = page;
            assert!(results.comparison().is_none(), "facts exposed on {page:?}");
        }
        results.page = Page::Results;
        assert_eq!(results.comparison().unwrap().different, 1);
    });
}

#[test]
fn all_different_and_empty_outputs() {
    for (a, b, count) in [
        ("key,value\n1,a\n2,b", "key,value\n1,c\n2,d", 2),
        ("key,value\n", "key,value\n", 0),
    ] {
        let (draft, report) = fixture(a, b, vec![comparison("different")]);
        let facts = capture(&draft, &report);
        assert_eq!(facts[&0].different, count);
        assert_eq!(facts[&0].differing_rows(0), Some(count));
    }
}

#[test]
fn later_writer_missing_facts_stale_revision_and_lengths_fall_back() {
    let source = "key,value\n1,a\n";
    let (draft, report) = fixture(
        source,
        source,
        vec![comparison("all"), read("replace", "b.csv", "out")],
    );
    assert!(capture(&draft, &report).is_empty());
    let (draft, report) = fixture(
        source,
        source,
        vec![comparison("all"), read("later", "replacement.csv", "out")],
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(capture(&draft, &report).is_empty());
    let (draft, mut report) = fixture(source, source, vec![comparison("all")]);
    report.cells[0].compare.as_mut().unwrap().changed.clear();
    assert!(capture(&draft, &report).is_empty());
    report.cells.clear();
    assert!(capture(&draft, &report).is_empty());
    let (draft, mut report) = fixture(source, source, vec![comparison("all")]);
    report.revision += 1;
    assert!(capture(&draft, &report).is_empty());
}

#[test]
fn read_csv_refuses_a_duplicate_input_header_before_comparison() {
    let (draft, report) = fixture("key,key\n1,a", "key,value\n1,b", vec![comparison("all")]);
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::CsvColumnName { column: 2 }))
    );
    assert!(report.outputs.is_empty());
    assert!(capture(&draft, &report).is_empty());
}

#[test]
fn swapped_and_renamed_output_columns_are_refused() {
    let (draft, mut report) = fixture("key,value\n1,a", "key,value\n1,b", vec![comparison("all")]);
    for header in ["key,second,first,status", "key,renamed,second,status"] {
        report.outputs[0].1 = Value::Table(super::super::result_export::tests::read_table(
            format!("{header}\n1,a,b,Value\n").as_bytes(),
        ));
        assert!(capture(&draft, &report).is_empty());
    }
}

#[test]
fn latest_completed_loop_comparison_owns_its_summary() {
    let mut compare = comparison("different");
    // Re-read the first input using each loop item's CSV path. The second round
    // has an extra one-sided row, so the retained summary cannot be round one.
    compare["id"] = json!("compare_loop");
    let read_loop = read_from("round_input", "csv.read", from("item"), "a");
    let loop_node = json!({"id":"loop","kind":"for_each","items":"items","item":"item","body":[read_loop,compare]});
    let (draft, report) = fixture(
        "key,value\n1,a",
        "key,value\n1,b\n2,c",
        vec![
            step(
                "paths",
                "text.split",
                json!({"text":literal("Text",json!("a.csv,b.csv")),"delimiter":literal("Text",json!(","))}),
                json!({"parts":"items"}),
            ),
            loop_node,
        ],
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    let cells = report
        .cells
        .iter()
        .find(|cells| cells.node.as_str() == "compare_loop")
        .unwrap();
    assert_eq!(cells.runs, 2);
    let facts = capture(&draft, &report);
    assert_eq!(facts[&0].same, 2);
    assert_eq!(facts[&0].different, 0);
    assert_eq!(facts[&0].row(0), None);
}

#[test]
fn fifty_thousand_rows_keep_only_small_row_facts_and_constant_time_accessors() {
    let a = (0..50_000).fold(String::from("key,value\n"), |mut csv, i| {
        csv.push_str(&format!("{i},a\n"));
        csv
    });
    let b = a.replace(",a\n", ",b\n");
    let (draft, report) = fixture(&a, &b, vec![comparison("all")]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let capture_start = std::time::Instant::now();
    let facts = capture(&draft, &report);
    let capture_time = capture_start.elapsed();
    let facts = &facts[&0];
    assert_eq!(facts.differing_rows(0), Some(50_000));
    assert!(std::mem::size_of::<CompareRow>() <= 4);
    let access_start = std::time::Instant::now();
    for i in 0..50_000 {
        assert_eq!(
            facts.row(i),
            Some(CompareRow {
                state: RowState::Different,
                changed: 1
            })
        );
    }
    let access_time = access_start.elapsed();
    let frame_start = std::time::Instant::now();
    for frame in 0..1_000 {
        let facts = std::hint::black_box(facts);
        for row in frame..frame + 100 {
            std::hint::black_box(facts.row(row));
        }
        std::hint::black_box(facts.differing_rows(0));
    }
    eprintln!(
        "50000 rows: capture_us={} all_row_access_us={} visible_100_rows_plus_pair_ns_per_frame={} row_fact_bytes={}",
        capture_time.as_micros(),
        access_time.as_micros(),
        frame_start.elapsed().as_nanos() / 1_000,
        std::mem::size_of::<CompareRow>(),
    );
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn comparison_window(
    app: &mut gpui::TestAppContext,
) -> (
    gpui::Entity<super::super::Studio>,
    &mut gpui::VisualTestContext,
) {
    window_of(app, "key,value\n1,a\n2,b\n", "key,value\n2,B\n1,A\n")
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn window_of<'a>(
    app: &'a mut gpui::TestAppContext,
    a: &str,
    b: &str,
) -> (
    gpui::Entity<super::super::Studio>,
    &'a mut gpui::VisualTestContext,
) {
    let (draft, report) = fixture(a, b, vec![comparison("all")]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    report_window(app, draft, report)
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn report_window(
    app: &mut gpui::TestAppContext,
    draft: Draft,
    report: RunReport,
) -> (
    gpui::Entity<super::super::Studio>,
    &mut gpui::VisualTestContext,
) {
    use super::super::{Document, DraftPin, Studio, results::Ended};
    use gpui::{px, size};
    use lensweft_runtime::run_control::RunIdentity;
    use std::{num::NonZeroU64, time::Duration};

    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        s.show_ended_run(
            Ended {
                started: std::time::UNIX_EPOCH,
                utc_offset_seconds: Some(0),
                export_names: Default::default(),
                pin: DraftPin::current(s).unwrap(),
                identity: RunIdentity {
                    run: NonZeroU64::MIN,
                    attempt: NonZeroU64::MIN,
                    revision: [0; 32],
                },
                report,
                python: None,
                unsaved: false,
                stopped: false,
                sent_inputs: Vec::new(),
                files: Default::default(),
                took: Duration::ZERO,
                inside: None,
                until: None,
            },
            None,
            w,
            c,
        );
    });
    (studio, cx)
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn draw(cx: &mut gpui::VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn crossed_threads_open_the_row_at_the_pointer(app: &mut gpui::TestAppContext) {
    use gpui::{point, px};
    let (studio, cx) = comparison_window(app);
    draw(cx);
    assert!(cx.debug_bounds("difference-cloth").is_none());
    studio.update_in(cx, |s, w, c| s.open_results_table(w, c));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    let cloth = cx.debug_bounds("difference-cloth").unwrap();
    assert!(cloth.size.width >= px(88.));
    // At each edge of the band, and in the middle the one that is on top.
    for (x, y, words) in [
        (66., 9., "Difference 2 of 2, key 2"),
        (22., 9., "Difference 1 of 2, key 1"),
        (66., 49., "Difference 1 of 2, key 1"),
        (22., 49., "Difference 2 of 2, key 2"),
        (44., 29., "Difference 2 of 2, key 2"),
    ] {
        let at = point(cloth.left() + px(x), cloth.top() + px(y));
        cx.simulate_click(at, Default::default());
        draw(cx);
        let ax = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        let said = ax.lines().find(|line| line.contains(" of 2, key"));
        assert!(ax.contains(words), "{x} {y}: {said:?}");
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn a_new_language_leaves_every_table_as_it_was(app: &mut gpui::TestAppContext) {
    use super::super::{Locale, Studio, results::Page};

    let rows = |sign: &str| {
        let rows = (1..60).map(|row| format!("{row},{sign}{}\n", 1000 * row));
        format!("key,value\n0,0\n{}", rows.collect::<String>())
    };
    let (studio, cx) = window_of(app, &rows(""), &rows("-"));
    draw(cx);
    assert!(cx.debug_bounds("difference-head-0").is_some());
    let press = |cx: &mut gpui::VisualTestContext, id: &'static str| {
        let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        cx.simulate_click(at.center(), Default::default());
        draw(cx);
    };
    press(cx, "difference-kind-0");
    press(cx, "difference-row-2");
    let peeked = Id::new("read_a").unwrap();
    studio.update_in(cx, |s, w, c| {
        s.choose_run_step(&peeked, w, c);
        s.choose_results_page(Page::Results, w, c);
    });
    draw(cx);
    let looked = |s: &Studio, c: &gpui::App| {
        let results = s.results.as_ref().unwrap();
        let tables = results.tables().map(|rows| rows.looked(c));
        let tables: Vec<_> = tables.collect();
        (results.differences().unwrap().looked(c), tables)
    };
    for (plain, locale) in [
        (false, Locale::Vi),
        (false, Locale::En),
        (true, Locale::Vi),
        (true, Locale::En),
    ] {
        studio.update_in(cx, |s, _, c| {
            s.plain_comparison = plain;
            for rows in s.results.as_ref().unwrap().tables() {
                rows.look_at(4, 56., c);
            }
            c.notify();
        });
        draw(cx);
        let before = studio.read_with(cx, looked);
        assert_eq!(before.0, (Some(RowState::Different), Some(2)));
        assert_eq!(before.1, [(Some(4), 56.); 2], "all rows and the first ones");
        studio.update_in(cx, |s, w, c| {
            s.choose_results_page(Page::Steps, w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.results_change_language(w, c);
        });
        draw(cx);
        assert_eq!(studio.read_with(cx, looked), before);
        studio.update_in(cx, |s, w, c| s.choose_results_page(Page::Results, w, c));
        draw(cx);
        assert_eq!(studio.read_with(cx, looked), before);
        assert_eq!(cx.debug_bounds("difference-head-0").is_some(), !plain);
        let says = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert_eq!(says.contains("khác nhau"), locale == Locale::Vi);
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[allow(dead_code, reason = "Shared runtime fixture builders")]
#[rustfmt::skip]
#[path = "../../crates/lensweft-runtime/tests/support/typed.rs"]
mod filter_fixture;

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn results_missing_column_offers_one_typed_change_and_one_undo(app: &mut gpui::TestAppContext) {
    use filter_fixture::{number, rule, typed, typed_filter};
    let condition = rule("a", "Total", &number(".", ""), "gt", &[typed("500")]);
    let filter = typed_filter("filter", "a", ["all", "keep"], &[condition], "out");
    let (draft, report) = fixture(
        "Order,Amount\nSO-7,1100\n",
        "key,value\n1,200\n",
        vec![filter],
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    let (studio, cx) = report_window(app, draft, report);
    draw(cx);
    let snapshot = |s: &super::super::Studio, _: &gpui::App| {
        let draft = s.document.editable().unwrap();
        (draft.editor().undo_depth(), draft.document().clone())
    };
    let (depth, before) = studio.read_with(cx, snapshot);
    assert!(cx.debug_bounds("results-export-menu").is_none());
    let button = cx
        .debug_bounds("result-repair")
        .expect("unique numeric replacement");
    cx.simulate_click(button.center(), Default::default());
    draw(cx);
    let (now, changed) = studio.read_with(cx, snapshot);
    assert_eq!(now, depth + 1);
    assert_ne!(changed.body(), before.body());
    assert!(cx.debug_bounds("result-repair").is_none());
    studio.update_in(cx, |s, w, c| s.undo(w, c));
    draw(cx);
    let (after, restored) = studio.read_with(cx, snapshot);
    assert_eq!(after, depth);
    assert_eq!(restored.body(), before.body());
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn results_compare_keeps_four_numeric_rows_above_the_footer(app: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    let mut node = comparison("all");
    let number = filter_fixture::number(".", "");
    node["inputs"]["options"]["value"]["value"]["values"][0]["compare"] =
        json!({"left":number,"right":number,"ignore_spaces":false});
    let (draft, report) = fixture(
        "key,value\nA,1150\nB,980\nC,610\n",
        "key,value\nA,1250\nB,890\nD,720\n",
        vec![node],
    );
    let (studio, cx) = report_window(app, draft, report);
    for (width, height) in [(1280., 720.), (1366., 768.), (1440., 900.)] {
        cx.simulate_resize(size(px(width), px(height)));
        for dark in [false, true] {
            studio.update(cx, |s, c| s.apply_theme(dark, c));
            draw(cx);
            let footer = cx.debug_bounds("result-pages").unwrap();
            let grid = cx.debug_bounds("result-rows").unwrap();
            let last = cx.debug_bounds("difference-row-3").unwrap();
            assert!(grid.bottom() <= footer.top(), "{grid:?} {footer:?}");
            assert!(last.bottom() <= footer.top(), "{last:?} {footer:?}");
            assert!(cx.debug_bounds("difference-head-3").is_some());
            assert!(cx.debug_bounds("difference-chosen").is_none());
            let words = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
            assert!(words.contains("+100") && words.contains("−90"), "{words}");
        }
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn wide_comparison_headers_follow_the_full_view(app: &mut gpui::TestAppContext) {
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let mut node = comparison("different");
    let values = &mut node["inputs"]["options"]["value"]["value"]["values"];
    let mut header = vec!["key".to_owned()];
    let mut row = vec!["0002".to_owned()];
    let mut pairs = Vec::new();
    for i in 2..14 {
        let mut pair = values[0].clone();
        let name = format!("Remaining balance after payment {i}");
        for side in ["left", "right"] {
            pair[side]["column_id"] = json!(format!("column_p_{i:016x}:{name}"));
            pair[format!("{side}_name")] = json!(format!("{side} {i}"));
        }
        pair["label"] = json!(name);
        pairs.push(pair);
        header.push(name);
        row.push(i.to_string());
    }
    *values = json!(pairs);
    let a = format!("{}\n{}\n", header.join(","), row.join(","));
    let b = a.replace("0002,2,", "0002,3,");
    let (draft, report) = fixture(&a, &b, vec![node]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let (studio, cx) = report_window(app, draft, report);
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
        cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
    }
    draw(cx);
    studio.update_in(cx, |s, w, c| s.open_results_table(w, c));
    draw(cx);
    if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
        cx.update(|w, _| w.render_to_image())
            .unwrap()
            .save(std::path::PathBuf::from(dir).join("wide-comparison.png"))
            .unwrap();
    }
    let full = cx.debug_bounds("result-full-table").unwrap();
    let right = (0..14)
        .filter_map(|i| {
            let id: &'static str = format!("difference-head-{i}").leak();
            cx.debug_bounds(id).map(|head| head.right())
        })
        .max()
        .unwrap();
    assert!(right >= full.right() - gpui::px(40.), "{right:?} {full:?}");
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn direct_copy_uses_only_visible_differences(app: &mut gpui::TestAppContext) {
    let (_studio, cx) = window_of(
        app,
        "key,value\nA,đổi\nB,kept\nC,=1+1\n",
        "key,value\nA,khác\nB,kept\n",
    );
    draw(cx);
    for id in ["difference-kind-0", "copy-result"] {
        let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        cx.simulate_click(at.center(), Default::default());
        draw(cx);
    }
    let spoken = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    assert!(
        spoken.contains("1 row copied.") && spoken.contains("matched by key, 1 row"),
        "{spoken}"
    );
    let got = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(got.lines().next(), Some("key\ta\tb\tstatus"));
    assert!(
        got.contains("đổi") && !got.contains("kept") && !got.contains("1+1"),
        "{got:?}"
    );
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn left_out_changes_language_and_copies_only_checked_rows(app: &mut gpui::TestAppContext) {
    use filter_fixture::{number, rule, typed, typed_filter};
    let condition = rule("a", "Amount", &number(".", ""), "gt", &[typed("500")]);
    let filter = typed_filter("filter", "a", ["all", "keep"], &[condition], "out");
    let (draft, report) = fixture(
        "Order,Amount\nA,1100\nB,200\n",
        "key,value\n1,200\n",
        vec![filter],
    );
    let (studio, cx) = report_window(app, draft, report);
    draw(cx);
    let at = cx.debug_bounds("result-check").unwrap();
    cx.simulate_click(at.center(), Default::default());
    draw(cx);
    let before = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    studio.update_in(cx, |s, w, c| {
        s.locale = super::super::Locale::Vi;
        s.results_change_language(w, c);
    });
    draw(cx);
    let after = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    assert!(before.contains("Left out, 1 row"), "{before}");
    let button = cx.debug_bounds("copy-result").unwrap();
    cx.simulate_click(button.center(), Default::default());
    draw(cx);
    let text = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(
        text.contains("Kiểm tra quy tắc") && text.contains("B\t200") && !text.contains("1100"),
        "{text}"
    );
    assert!(
        after.contains("Kiểm tra quy tắc") && !after.contains("Rule check"),
        "{before} => {after}"
    );
}

#[test]
fn comparison_counts_empty_and_one_sided_outputs() {
    for (a, b) in [("", ""), ("A,01\n", "A,1\n"), ("A,1\n", ""), ("", "A,1\n")] {
        let (draft, report) = fixture(
            &format!("key,value\n{a}"),
            &format!("key,value\n{b}"),
            vec![comparison("all")],
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        let facts = capture(&draft, &report);
        let f = &facts[&0];
        assert_eq!(
            (f.different, f.only_first, f.only_second),
            (
                usize::from(!a.is_empty() && !b.is_empty()),
                usize::from(!a.is_empty() && b.is_empty()),
                usize::from(a.is_empty() && !b.is_empty())
            )
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn one_pair_speaks_a_space_and_a_tab(app: &mut gpui::TestAppContext) {
    let (_studio, cx) = window_of(app, "key,value\nA,A B\n", "key,value\nA,A\tB\n");
    draw(cx);
    let words = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    assert!(words.contains("space against tab"), "{words}");
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn compare_scroll_and_switch_on_one_thousand_by_thirty(app: &mut gpui::TestAppContext) {
    let mut node = comparison("all");
    let values = &mut node["inputs"]["options"]["value"]["value"]["values"];
    let mut header = vec!["key".to_owned()];
    let mut row = vec!["0002".to_owned()];
    let mut pairs = Vec::new();
    for i in 2..16 {
        let mut pair = values[0].clone();
        let name = format!("Remaining balance after payment {i}");
        for side in ["left", "right"] {
            pair[side]["column_id"] = json!(format!("column_p_{i:016x}:{name}"));
            pair[format!("{side}_name")] = json!(format!("{side} {i}"));
        }
        pair["label"] = json!(name);
        pairs.push(pair);
        header.push(name);
        row.push(i.to_string());
    }
    *values = json!(pairs);

    let mut a = header.join(",") + "\n";
    let mut b = a.clone();
    for i in 0..1000 {
        row[0] = format!("key{i}");
        row[1] = "2".into();
        a += &(row.join(",") + "\n");
        if i % 2 == 0 {
            row[1] = "3".into();
        }
        b += &(row.join(",") + "\n");
    }
    let (draft, report) = fixture(&a, &b, vec![node]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let Value::Table(t) = &report.outputs[0].1 else {
        panic!()
    };
    assert_eq!((t.rows().len(), t.columns().len()), (1000, 30));
    let (studio, cx) = report_window(app, draft, report);
    draw(cx);
    let start = std::time::Instant::now();
    studio.update(cx, |s, c| {
        s.results
            .as_ref()
            .unwrap()
            .differences()
            .unwrap()
            .scroll_to(900, c)
    });
    draw(cx);
    let scroll = start.elapsed();
    let at = cx.debug_bounds("difference-kind-0").unwrap();
    let start = std::time::Instant::now();
    cx.simulate_click(at.center(), Default::default());
    draw(cx);
    let elapsed = start.elapsed();
    assert_eq!(
        studio.read_with(cx, |s, c| s
            .results
            .as_ref()
            .unwrap()
            .differences()
            .unwrap()
            .visible_count(c)),
        500
    );
    eprintln!("1000 x 30, three frames per action: scroll {scroll:?}, filter {elapsed:?}");
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn press_result(cx: &mut gpui::VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
    cx.simulate_click(at.center(), Default::default());
    draw(cx);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn comparison_copy_and_csv_distinguish_missing_from_empty(app: &mut gpui::TestAppContext) {
    let (_, cx) = window_of(
        app,
        "key,value\nA,\" \"\nB,\" \"\nC,ok\n",
        "key,value\nB,\"\"\nC,ok\n",
    );
    draw(cx);
    press_result(cx, "copy-result");
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("view.csv");
    press_result(cx, "results-export-menu");
    press_result(cx, "run-export-visible");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        draw(cx);
        if path.is_file() {
            break;
        }
    }
    let saved = std::fs::read_to_string(path).unwrap();
    for (data, sep) in [(&copied, "\t"), (&saved, ",")] {
        assert!(
            data.lines()
                .next()
                .unwrap()
                .ends_with(&format!("{sep}status")),
            "{data}"
        );
        for (key, state) in [("A", "Only in a"), ("B", "Different"), ("C", "Same")] {
            assert!(
                data.lines()
                    .any(|r| r.starts_with(key) && r.ends_with(&format!("{sep}{state}"))),
                "{data}"
            );
        }
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn comparison_text_stays_distinct_in_grid_and_detail(app: &mut gpui::TestAppContext) {
    let mut csv = String::from("key,value\n");
    for i in 0..40 {
        csv += &format!("k{i},12345\n");
    }
    for (i, gap) in ['\u{2009}', '\u{a0}', '\u{202f}'].into_iter().enumerate() {
        csv += &format!("x{i},12{gap}345\n");
    }
    let (studio, cx) = window_of(app, &csv, &csv);
    for locale in [super::super::Locale::En, super::super::Locale::Vi] {
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.results_change_language(w, c)
        });
        draw(cx);
        studio.read_with(cx, |s, c| {
            s.results
                .as_ref()
                .unwrap()
                .differences()
                .unwrap()
                .assert_text_values(c)
        });
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn full_comparison_speaks_the_selected_kind_and_count(app: &mut gpui::TestAppContext) {
    let (studio, cx) = window_of(app, "key,value\nA,1\nB,2\n", "key,value\nA,3\nB,2\n");
    draw(cx);
    press_result(cx, "difference-kind-0");
    studio.update_in(cx, |s, w, c| s.open_results_table(w, c));
    draw(cx);
    let label = accessible_label(cx, "table");
    assert_eq!(label, "Different, a and b, matched by key, 1 row");
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn accessible_label(cx: &mut gpui::VisualTestContext, id: &str) -> String {
    let ax = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: Json = serde_json::from_str(&ax).unwrap();
    let element = format!("Name({id:?})");
    let node = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|node| node["element_id"] == element)
        .unwrap_or_else(|| panic!("missing {id}"));
    node["aria"]["label"].as_str().unwrap().to_owned()
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn switching_language_relabels_finished_action_chips(app: &mut gpui::TestAppContext) {
    use filter_fixture::{number, rule, typed, typed_filter};
    let rule = rule("a", "Amount", &number(".", ""), "gt", &[typed("500")]);
    let filter = typed_filter("filter", "a", ["all", "keep"], &[rule], "out");
    let (draft, report) = fixture(
        "Order,Amount\nA,1100\nB,200\n",
        "key,value\n1,200\n",
        vec![filter],
    );
    let (studio, cx) = report_window(app, draft, report);
    draw(cx);
    for (name, translated) in [("Filter rows", "Lọc hàng"), ("Read CSV", "Đọc CSV")] {
        if name == "Read CSV" {
            press_result(cx, "result-check");
        }
        for locale in [super::super::Locale::En, super::super::Locale::Vi] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.results_change_language(w, c)
            });
            draw(cx);
            let expected = if locale == super::super::Locale::En {
                name
            } else {
                translated
            };
            assert_eq!(accessible_label(cx, "result-source"), expected);
        }
    }
}
