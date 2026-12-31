use super::{Cell, ColumnKind, Columns, Motion, Selection, Sort, Source, extend_to, grid, model};
use crate::catalog::Locale;
use std::sync::atomic::AtomicBool;

struct Rows {
    names: &'static [&'static str],
    rows: &'static [&'static [&'static str]],
}

impl Source for Rows {
    fn column_count(&self) -> usize {
        self.names.len()
    }
    fn column_name(&self, column: usize) -> &str {
        self.names[column]
    }
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn cell(&self, row: usize, column: usize) -> &str {
        self.rows[row][column]
    }
}

#[test]
fn copy_preserves_tabs_quotes_and_both_line_breaks() {
    let rows = Rows {
        names: &["One", "Two"],
        rows: &[&["a\tb", "c\"d"], &["a\r\nb", ""]],
    };
    let selection = Selection {
        anchor: Cell::default(),
        active: Cell { row: 1, col: 1 },
    };
    assert_eq!(
        model::copy(&rows, &[], selection).unwrap(),
        ("\"a\tb\"\t\"c\"\"d\"\r\n\"a\r\nb\"\t\"\"\r\n".into(), 0)
    );
    assert_eq!(
        model::copy(&rows, &[1, 0], selection).unwrap().0,
        "\"a\r\nb\"\t\"\"\r\n\"a\tb\"\t\"c\"\"d\"\r\n"
    );
}

#[test]
fn sums_are_exact_and_only_for_unambiguous_numbers() {
    let stop = AtomicBool::new(false);
    let selection = Selection {
        anchor: Cell::default(),
        active: Cell { row: 1, col: 0 },
    };
    for (a, b, expected) in [
        ("0.1", "0.20", Some("0.3")),
        ("-0.000011", "0.000002", Some("-0.000009")),
        ("9999999999999999", "0.01", Some("9999999999999999.01")),
        ("-120", "120.0", Some("0")),
        ("1", "001", None),
        ("0.1", "1,000", None),
        ("", "3", None),
        ("170141183460469231731687303715884105727", "1", None),
    ] {
        struct Pair([&'static str; 2]);
        impl Source for Pair {
            fn column_count(&self) -> usize {
                1
            }
            fn column_name(&self, _: usize) -> &str {
                "Amount"
            }
            fn row_count(&self) -> usize {
                2
            }
            fn cell(&self, row: usize, _: usize) -> &str {
                self.0[row]
            }
        }
        assert_eq!(
            model::sum(&Pair([a, b]), &[], selection, &stop).as_deref(),
            expected
        );
    }
}

#[test]
fn sorting_and_finding_use_view_coordinates() {
    let rows = Rows {
        names: &["Amount", "Customer"],
        rows: &[
            &["2.01", "Đặng Huyền"],
            &["-20.005", "Ngô Trang"],
            &["1", "ĐẶNG HUYỀN"],
            &["1.000", "Phạm Tín"],
        ],
    };
    let stop = AtomicBool::new(false);
    let asc = model::sorted_rows(
        &rows,
        Sort {
            col: 0,
            descending: false,
        },
        &stop,
    );
    let desc = model::sorted_rows(
        &rows,
        Sort {
            col: 0,
            descending: true,
        },
        &stop,
    );
    assert_eq!(asc, [1, 2, 3, 0]);
    assert_eq!(desc, [0, 2, 3, 1]);
    assert_eq!(
        model::matches(&rows, &asc, "đặng", &stop),
        [Cell { row: 1, col: 1 }, Cell { row: 3, col: 1 }]
    );
    assert_eq!(rows.cell(0, 0), "2.01");
}

#[test]
fn numbers_stand_on_the_right_and_only_known_ones_get_signs() {
    let rows = Rows {
        names: &["id", "amount", "vi", "mixed", "none"],
        rows: &[
            &["0001", "2634817", "1.250.000", "12", ""],
            &["0002", "", "-7", "n/a", " "],
        ],
    };
    // A code is no number, and one word makes a column of words.
    assert_eq!(
        model::right_columns(&rows),
        [false, true, true, false, false]
    );
    // Digits in a file may be a number or a code: they stay as they are.
    assert_eq!(model::shown(&rows, 0, 1, Locale::Vi), "2634817");

    struct Known(Rows);
    impl Source for Known {
        fn column_count(&self) -> usize {
            self.0.column_count()
        }
        fn column_name(&self, column: usize) -> &str {
            self.0.column_name(column)
        }
        fn row_count(&self) -> usize {
            self.0.row_count()
        }
        fn cell(&self, row: usize, column: usize) -> &str {
            self.0.cell(row, column)
        }
        fn column_kind(&self, column: usize) -> Option<ColumnKind> {
            (column == 1).then_some(ColumnKind::Number)
        }
    }
    let rows = Known(rows);
    assert_eq!(model::shown(&rows, 0, 1, Locale::Vi), "2.634.817");
    assert_eq!(model::shown(&rows, 0, 1, Locale::En), "2,634,817");
    assert_eq!(model::shown(&rows, 0, 0, Locale::En), "0001");
    let one = Selection::single(Cell { row: 0, col: 1 });
    assert_eq!(model::copy(&rows, &[], one).unwrap().0, "2634817");
}

#[test]
fn numeric_sort_supports_values_beyond_the_exact_sum_range() {
    let rows = Rows {
        names: &["Amount"],
        rows: &[
            &["1000000000000000000000000000000000000000"],
            &["-0.04"],
            &["0"],
            &["999999999999999999999999999999999999999"],
            &["-0.04001"],
            &["-0.000"],
        ],
    };
    assert_eq!(
        model::sorted_rows(
            &rows,
            Sort {
                col: 0,
                descending: false
            },
            &AtomicBool::new(false),
        ),
        [4, 1, 2, 5, 3, 0]
    );
}

#[test]
fn column_sizes_are_bounded_and_width_changes_update_lookup() {
    let rows = Rows {
        names: &["A", "B"],
        rows: &[&[
            "Mã",
            "Đối chiếu công nợ của khách hàng Nguyễn Thị Thùy Dương",
        ]],
    };
    let mut widths = model::initial_widths(&rows);
    assert!(widths[1] > widths[0]);
    let mut columns = Columns::new(std::mem::take(&mut widths));
    assert_eq!(columns.visible(0., 1600.), 0..2);
    assert!(columns.width(1) <= 300.);
    columns.resize(0, 200.);
    assert_eq!(columns.visible(180., 210.), 0..2);
    assert_eq!(columns.visible(200., 210.), 1..2);
    assert_eq!(columns.left(1), 200.);
    assert_eq!(grid::column_letters(39), "AN");
}

#[test]
fn motion_stays_inside_a_single_row_column_or_cell() {
    let start = Cell::default();
    let row = Cell { row: 0, col: 29 };
    let col = Cell { row: 40, col: 0 };
    assert_eq!(Motion::Down.destination(start, row, 18), start);
    assert_eq!(Motion::Right.destination(start, col, 18), start);
    assert_eq!(Motion::Last.destination(start, start, 18), start);
    assert_eq!(
        Motion::PageDown.destination(start, col, 18),
        Cell { row: 18, col: 0 }
    );
    assert_eq!(Motion::PageUp.destination(start, col, 18), start);
    assert_eq!(Motion::End.destination(start, row, 18), row);
    let range = extend_to(Selection::single(start), row, true);
    assert_eq!(range.count(), 30);
    assert_eq!(range.anchor, start);
}

#[cfg(all(target_os = "linux", debug_assertions))]
mod mounted {
    use super::{super::TableView, *};
    use crate::style::Theme;
    use gpui::{
        Entity, Focusable as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
        MouseUpEvent, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
    };
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::Relaxed},
        },
        time::{Duration, Instant},
    };

    fn mount(
        source: Arc<dyn Source>,
        pin: usize,
        app: &mut TestAppContext,
    ) -> (Entity<TableView>, &mut VisualTestContext) {
        app.update(crate::ui::init_studio_kit);
        let (view, cx) =
            app.add_window_view(|w, c| TableView::new(source, pin, Locale::Vi, Theme::LIGHT, w, c));
        cx.simulate_resize(size(px(1366.), px(768.)));
        cx.simulate_accessibility_activation();
        let focus = view.read_with(cx, |s, _| s.focus_handle());
        cx.update(|w, app| w.focus(&focus, app));
        draw(cx);
        (view, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    fn keys(cx: &mut VisualTestContext, keys: &str) {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        draw(cx);
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str, modifiers: Modifiers) {
        let center = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(center, modifiers);
        draw(cx);
    }

    #[gpui::test]
    fn empty_table_has_a_grid_and_no_selection(app: &mut TestAppContext) {
        let (view, cx) = mount(
            Arc::new(Rows {
                names: &["Paper"],
                rows: &[],
            }),
            0,
            app,
        );
        keys(cx, "ctrl-a ctrl-c ctrl-end");
        assert!(view.read_with(cx, |v, _| v.selection.is_none()));
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        for label in [
            "Lưới bảng",
            "Paper",
            "Không có ô để hiển thị",
            "0 ô đã chọn",
        ] {
            assert!(tree.contains(label), "{label} missing from {tree}");
        }
    }

    #[gpui::test]
    fn keyboard_selection_value_and_find_are_live(app: &mut TestAppContext) {
        let source = Arc::new(Rows {
            names: &["Số tiền", "Đối chiếu"],
            rows: &[
                &["0.1", "ĐẶNG THỊ VÂN"],
                &["0.2", "Nội dung dài của giao dịch chuyển khoản quốc tế"],
                &["0.3", "Đặng Thiên"],
            ],
        });
        let (view, cx) = mount(source, 0, app);
        keys(cx, "shift-down");
        assert_eq!(
            view.read_with(cx, |v, _| v.sum.clone()).as_deref(),
            Some("0.3")
        );
        keys(cx, "ctrl-c");
        assert_eq!(
            cx.update(|_, c| c.read_from_clipboard().unwrap().text().unwrap()),
            "0.1\r\n0.2\r\n"
        );
        keys(cx, "end");
        assert_eq!(
            view.read_with(cx, |v, c| v.value.read(c).value().to_string()),
            "Nội dung dài của giao dịch chuyển khoản quốc tế"
        );
        keys(cx, "ctrl-end home ctrl-home pagedown pageup");
        assert_eq!(
            view.read_with(cx, |v, _| v.selection.unwrap().active),
            Cell::default()
        );
        keys(cx, "ctrl-f");
        cx.simulate_input("đặng");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        draw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.hits.len()), 2);
        keys(cx, "enter");
        assert_eq!(
            view.read_with(cx, |v, _| v.selection.unwrap().active),
            Cell { row: 2, col: 1 }
        );
        keys(cx, "shift-enter");
        assert_eq!(
            view.read_with(cx, |v, _| v.selection.unwrap().active),
            Cell { row: 0, col: 1 }
        );
    }

    #[gpui::test]
    fn mouse_ranges_column_row_and_corner(app: &mut TestAppContext) {
        let (view, cx) = mount(
            Arc::new(Rows {
                names: &["A", "B", "C"],
                rows: &[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]],
            }),
            0,
            app,
        );
        let first = cx.debug_bounds("table-view-cell-0-0").unwrap().center();
        let second = cx.debug_bounds("table-view-cell-1-1").unwrap().center();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: first,
            click_count: 1,
            ..Default::default()
        });
        cx.simulate_event(MouseMoveEvent {
            position: second,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: second,
            click_count: 1,
            ..Default::default()
        });
        assert_eq!(view.read_with(cx, |v, _| v.selection.unwrap().count()), 4);
        click(
            cx,
            "table-view-cell-2-2",
            Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(view.read_with(cx, |v, _| v.selection.unwrap().count()), 9);
        keys(cx, "ctrl-space");
        assert_eq!(
            view.read_with(cx, |v, _| v.selection.unwrap().cols().len()),
            1
        );
        keys(cx, "shift-space");
        assert_eq!(
            view.read_with(cx, |v, _| v.selection.unwrap().rows().len()),
            1
        );
        keys(cx, "ctrl-a");
        assert_eq!(view.read_with(cx, |v, _| v.selection.unwrap().count()), 9);
    }

    #[gpui::test]
    fn grid_and_value_copy_preserve_one_raw_cell_after_sort(app: &mut TestAppContext) {
        let (view, cx) = mount(
            Arc::new(Rows {
                names: &["Value"],
                rows: &[&["z"], &["a\t\"Đặng\"\r\nb"]],
            }),
            0,
            app,
        );
        keys(cx, "alt-s");
        cx.run_until_parked();
        draw(cx);
        keys(cx, "ctrl-c");
        assert_eq!(
            cx.update(|_, c| c.read_from_clipboard().unwrap().text().unwrap()),
            "a\t\"Đặng\"\r\nb"
        );
        let focus = view.read_with(cx, |v, c| v.value.focus_handle(c));
        cx.update(|w, c| w.focus(&focus, c));
        keys(cx, "ctrl-a ctrl-c");
        assert_eq!(
            cx.update(|_, c| c.read_from_clipboard().unwrap().text().unwrap()),
            "a\t\"Đặng\"\r\nb"
        );
        keys(cx, "ctrl-f");
        assert!(view.read_with(cx, |v, _| v.finding));
        keys(cx, "escape");
        assert!(!view.read_with(cx, |v, _| v.finding));
    }

    #[gpui::test]
    fn preview_has_no_copyable_value_field_and_marks_cut_content(app: &mut TestAppContext) {
        struct Preview;
        impl Source for Preview {
            fn column_count(&self) -> usize {
                1
            }
            fn column_name(&self, _: usize) -> &str {
                "Column prefix"
            }
            fn column_cut(&self, _: usize) -> bool {
                true
            }
            fn row_count(&self) -> usize {
                1
            }
            fn cell(&self, _: usize, _: usize) -> &str {
                "Cell prefix"
            }
            fn cell_cut(&self, _: usize, _: usize) -> bool {
                true
            }
            fn allows_copy(&self) -> bool {
                false
            }
        }
        let (view, cx) = mount(Arc::new(Preview), 0, app);
        cx.update(|_, c| c.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".into())));
        keys(cx, "ctrl-c");
        let field = view.read_with(cx, |v, c| v.value.focus_handle(c));
        assert!(!cx.update(|w, _| field.is_rendered(w)));
        // An old field focus cannot expose Kit's native Copy action either.
        cx.update(|w, c| w.focus(&field, c));
        keys(cx, "ctrl-a ctrl-c");
        assert_eq!(
            cx.update(|_, c| c.read_from_clipboard().unwrap().text().unwrap()),
            "sentinel"
        );
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert!(tree.contains("Column prefix…"));
        assert!(tree.contains("Cell prefix…"));
        assert!(tree.contains("bản xem trước đã rút gọn"));
        assert!(view.read_with(cx, |v, c| !v.tab_stops(c).contains(&field)));
    }

    #[gpui::test]
    fn freeze_limit_keeps_the_active_cell_visible_after_resize(app: &mut TestAppContext) {
        let (view, cx) = mount(Arc::new(Large(0.into())), 0, app);
        keys(cx, "ctrl-end alt-right");
        let selected = view.read_with(cx, |v, _| v.selection.unwrap());
        assert_eq!(
            selected.active,
            Cell {
                row: 99_999,
                col: 39
            }
        );
        click(cx, "table-view-pin", Modifiers::default());
        let grid = cx.debug_bounds("table-view-grid").unwrap();
        let cell = cx
            .debug_bounds("table-view-cell-99999-39")
            .expect("active cell visible");
        assert!(grid.contains(&cell.center()));
        view.read_with(cx, |v, _| {
            assert_eq!(v.selection, Some(selected));
            assert!(v.pinned > 0 && v.pinned < 40);
            assert!(v.pin_limit.is_some());
        });
        click(cx, "table-view-pin", Modifiers::default());
        assert!(cx.debug_bounds("table-view-cell-99999-39").is_some());
    }

    struct Large(AtomicUsize);
    impl Source for Large {
        fn row_count(&self) -> usize {
            100_000
        }
        fn column_count(&self) -> usize {
            40
        }
        fn column_name(&self, _: usize) -> &str {
            "Số tham chiếu thanh toán"
        }
        fn cell(&self, _: usize, _: usize) -> &str {
            self.0.fetch_add(1, Relaxed);
            "Thanh toán đã đối chiếu"
        }
    }

    #[gpui::test]
    fn large_table_draws_only_visible_cells_and_keeps_header_fixed(app: &mut TestAppContext) {
        let source = Arc::new(Large(0.into()));
        let started = Instant::now();
        let (view, cx) = mount(source.clone(), 1, app);
        let opening = started.elapsed();
        let header = cx.debug_bounds("table-view-header-0").unwrap();
        let grid = cx.debug_bounds("table-view-grid").unwrap();
        let reads_on_open = source.0.load(Relaxed);
        let started = Instant::now();
        cx.simulate_event(ScrollEvent {
            position: grid.center(),
            delta: ScrollDelta::Pixels(point(px(-1088.), px(-12024.))),
            ..Default::default()
        });
        source.0.store(0, Relaxed);
        draw(cx);
        let scrolling = started.elapsed();
        let reads_on_scroll = source.0.load(Relaxed);
        println!(
            "100000×40 open {opening:?}, {reads_on_open} reads including width samples; scroll + one draw {scrolling:?}, {reads_on_scroll} body cells"
        );
        assert!(reads_on_open < 10_000);
        assert!(
            reads_on_scroll > 0 && reads_on_scroll < 300,
            "{reads_on_scroll} body cells"
        );
        assert_eq!(cx.debug_bounds("table-view-header-0"), Some(header));
        assert!(cx.debug_bounds("table-view-cell-0-0").is_none());
        assert!(cx.debug_bounds("table-view-cell-400-0").is_some());
        assert!(cx.debug_bounds("table-view-cell-400-39").is_none());

        let grip = cx.debug_bounds("table-view-grip-0").unwrap().center();
        let moved = grip + point(px(80.), px(0.));
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: grip,
            click_count: 1,
            ..Default::default()
        });
        cx.simulate_event(MouseMoveEvent {
            position: moved,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: moved,
            click_count: 1,
            ..Default::default()
        });
        draw(cx);
        assert!(view.read_with(cx, |v, _| v.columns.width(0)) > f32::from(header.size.width));
        let grip = cx.debug_bounds("table-view-grip-0").unwrap().center();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: grip,
            click_count: 2,
            ..Default::default()
        });
        draw(cx);
        assert_eq!(cx.debug_bounds("table-view-header-0"), Some(header));
    }
}

#[test]
fn single_cell_copy_is_raw_including_empty_and_unicode() {
    let values = [
        "",
        "a\tb",
        "c\"d",
        "a\r\nb",
        "  Đặng  ",
        "=SUM(A1)",
        "e\u{301}",
    ];
    let rows = Rows {
        names: &["Value"],
        rows: &[
            &[""],
            &["a\tb"],
            &["c\"d"],
            &["a\r\nb"],
            &["  Đặng  "],
            &["=SUM(A1)"],
            &["e\u{301}"],
        ],
    };
    let order = [6, 5, 4, 3, 2, 1, 0];
    for (row, &from) in order.iter().enumerate() {
        let (text, _) =
            model::copy(&rows, &order, Selection::single(Cell { row, col: 0 })).unwrap();
        assert_eq!(text, values[from]);
    }
    assert_eq!(
        model::copy(&rows, &[], Selection::single(Cell { row: 5, col: 0 }))
            .unwrap()
            .1,
        1
    );
}

#[test]
fn find_matches_both_unicode_forms_without_changing_the_value() {
    let rows = Rows {
        names: &["Tiếng"],
        rows: &[&["TIẾNG VIỆT"], &["Tie\u{302}\u{301}ng Vie\u{323}\u{302}t"]],
    };
    let stop = AtomicBool::new(false);
    for query in ["tiếng việt", "tie\u{302}\u{301}ng vie\u{323}\u{302}t"] {
        assert_eq!(
            model::matches(&rows, &[1, 0], query, &stop),
            [Cell { row: 0, col: 0 }, Cell { row: 1, col: 0 }]
        );
    }
    assert_eq!(
        model::copy(&rows, &[1, 0], Selection::single(Cell::default()))
            .unwrap()
            .0,
        rows.rows[1][0]
    );
}
