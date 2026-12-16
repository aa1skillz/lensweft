#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fixture, fixture};
    use Value::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[test]
    fn projection_is_bounded_and_permission_is_positional() {
        let text = "ộ".repeat(65);
        let cells = [
            Text(&text[..]),
            Text("secret"),
            Text("007"),
            Null,
            Text("tail"),
        ];
        let rows: Vec<_> = (0..12).map(|id| (id, cells.as_slice())).collect();
        let sample = Sample::new(
            &["id", "id", "id", "hidden", "extra"],
            &[Access::Copy, Access::Hidden, Access::Display],
            &rows,
        )
        .unwrap();
        assert_eq!(sample.rows.len(), ROWS);
        assert_eq!(sample.headers.len(), COLS);
        assert_eq!(sample.headers[1].0, "•••");
        assert_eq!(sample.headers[3].0, "•••");
        assert!(sample.rows.iter().all(|row| row.cells.len() == COLS
            && row.cells[1].is_none()
            && row.cells[3].is_none()));
        assert!(
            matches!(&sample.rows[0].cells[0], Some(Text(s)) if *s == format!("\"{}\"…", "ộ".repeat(64)))
        );
        assert!(Sample::new(&["x"], &[], &rows).is_none());
        assert!(Sample::new(&["x"; 5], &[], &[rows[0], rows[0]]).is_none());
        assert_eq!(literal("=1\t2\n\r"), r#""=1\t2\n\r""#);
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[cfg(debug_assertions)]
    #[test]
    fn source_order_shortcut_is_discoverable_and_keeps_row_identity() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_component::init(cx);
            project_theme(false, cx);
        });
        let (host, cx) = app.add_window_view(Fixture::new);
        cx.simulate_accessibility_activation();
        let table = host.read_with(cx, |s, _| s.table.0.clone());
        for (width, height) in [(352., 320.), (1280., 720.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            for (locale, label) in [
                (Locale::En, "Ctrl+0 Restore source order"),
                (Locale::Vi, "Ctrl+0 Khôi phục thứ tự dòng gốc"),
            ] {
                if host.read_with(cx, |s, _| s.locale) != locale {
                    cx.simulate_keystrokes("f6 f7");
                }
                table.update(cx, |t, c| t.set_selected_row(0, c));
                draw(cx);
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let labels = tree["nodes"].as_object().unwrap().values().filter(|node| {
                        node["aria"]["label"] == label && node["aria"]["role"] == "Label"
                    });
                    assert_eq!(
                        labels.count(),
                        1,
                        "source-order shortcut not discoverable: {label}"
                    );
                });
                let hint = cx.debug_bounds("inspection-source-order-hint").unwrap();
                assert!(hint.left() >= px(0.) && hint.right() <= px(width));
                let row = cx.debug_bounds("inspection-41").unwrap();
                assert!(hint.bottom() <= row.top() && row.bottom() <= px(height));

                cx.simulate_keystrokes("ctrl-2");
                table.read_with(cx, |t, _| {
                    assert_eq!(t.delegate().sort, Some((1, false)));
                    assert_eq!(selected(t), Some(41));
                    assert_eq!(t.selected_row(), Some(2));
                });
                cx.simulate_keystrokes("ctrl-0");
                table.read_with(cx, |t, _| {
                    assert_eq!(t.delegate().sort, None);
                    assert_eq!(selected(t), Some(41));
                    assert_eq!(t.selected_row(), Some(0));
                    assert!(
                        t.delegate()
                            .sample
                            .rows
                            .iter()
                            .all(|row| row.cells[3].is_none())
                    );
                });
                eprintln!(
                    "DV21-C {locale:?} {width}x{height} hint={hint:?}; source order restored, row 41 preserved"
                );
            }
        }
    }

    #[test]
    fn keyboard_sort_refresh_copy_and_revoke() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_component::init(cx);
            project_theme(false, cx);
        });
        let (host, cx) = app.add_window_view(Fixture::new);
        let table = host.read_with(cx, |host, _| host.table.0.clone());
        draw(cx);
        #[cfg(debug_assertions)]
        let height =
            |cx: &mut VisualTestContext| cx.debug_bounds("inspection-41").unwrap().size.height;
        #[cfg(debug_assertions)]
        assert_eq!(height(cx), px(36.));
        table.update(cx, |state, cx| state.set_selected_row(0, cx));
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        table.read_with(cx, |state, _| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.selected_row(), Some(2));
            assert_eq!(state.delegate().label(0, 1), "-2");
        });
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\"007\"\t12"
        );
        cx.simulate_keystrokes("ctrl-2");
        assert_eq!(
            table.read_with(cx, |state, _| state.selected_row()),
            Some(0)
        );
        cx.simulate_keystrokes("f5 f6 f7 f8");
        draw(cx);
        #[cfg(debug_assertions)]
        assert_eq!(height(cx), px(30.));
        table.read_with(cx, |state, cx| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.selected_row(), Some(2));
            assert_eq!(state.delegate().column(0, cx).name.as_ref(), "\"Tên\"");
            assert_eq!(state.delegate().label(2, 2), "Đúng");
            assert_eq!(state.delegate().label(1, 2), "NULL");
            assert_eq!(state.delegate().label(0, 0), "\"\"");
            assert_eq!(
                KitTheme::global(cx).colors.table_active,
                rgb(Theme::DARK.selection).into()
            );
        });
        cx.simulate_keystrokes("up ctrl-c");
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\"Đỗ, An\"\t3"
        );
        host.update(cx, |host, cx| host.table.refresh(None, Locale::Vi, cx));
        draw(cx);
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        host.update(cx, |host, cx| {
            host.table
                .refresh(Some(fixture(Locale::Vi, false)), Locale::Vi, cx)
        });
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
    }

    #[test]
    fn keyboard_restores_current_source_order_and_keeps_row_identity() {
        let mut app = TestAppContext::single();
        app.update(gpui_component::init);
        let (host, cx) = app.add_window_view(Fixture::new);
        let table = host.read_with(cx, |host, _| host.table.0.clone());
        let ids = |cx: &mut VisualTestContext| {
            table.read_with(cx, |state, _| {
                state
                    .delegate()
                    .sample
                    .rows
                    .iter()
                    .map(|r| r.id)
                    .collect::<Vec<_>>()
            })
        };
        draw(cx);
        cx.simulate_keystrokes("ctrl-2 end ctrl-4");
        assert_eq!(ids(cx), [13, 72, 41]);
        table.read_with(cx, |state, cx| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.delegate().sort, Some((1, false)));
            assert!(
                state
                    .delegate()
                    .column(1, cx)
                    .name
                    .contains("Ascending · Ctrl+0")
            );
            assert_eq!(state.delegate().column(3, cx).name.as_ref(), "•••");
        });
        cx.simulate_keystrokes("ctrl-0");
        assert_eq!(ids(cx), [41, 72, 13]);
        table.read_with(cx, |state, _| {
            assert_eq!(state.delegate().sort, None);
            assert_eq!(state.selected_row(), Some(0));
            assert_eq!(selected(state), Some(41));
        });
        draw(cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\"007\"\t12"
        );

        // A refresh establishes a new source order. IDs are not row numbers.
        cx.simulate_keystrokes("f5 f6 ctrl-2 ctrl-2");
        assert_eq!(ids(cx), [41, 72, 13]);
        table.read_with(cx, |state, cx| {
            assert!(
                state
                    .delegate()
                    .column(1, cx)
                    .name
                    .contains("Giảm dần · Ctrl+0")
            );
        });
        cx.simulate_keystrokes("ctrl-0 ctrl-0");
        assert_eq!(ids(cx), [13, 72, 41]);
        assert_eq!(table.read_with(cx, |state, _| selected(state)), Some(41));
        host.update(cx, |host, cx| host.table.refresh(None, Locale::Vi, cx));
        draw(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        cx.simulate_keystrokes("ctrl-2 ctrl-0 ctrl-c");
        assert!(ids(cx).is_empty());
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
    }

    #[test]
    fn copy_excludes_offscreen_and_newly_denied_cells() {
        let mut app = TestAppContext::single();
        app.update(gpui_component::init);
        let (host, cx) = app.add_window_view(Fixture::new);
        let table = host.read_with(cx, |host, _| host.table.0.clone());
        table.update(cx, |state, cx| state.set_selected_row(0, cx));
        draw(cx);
        let window = cx.windows()[0];
        cx.simulate_window_resize(window, gpui::size(px(225.), px(640.)));
        cx.run_until_parked();
        draw(cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "\"007\"");
        let masked = Sample::new(&["secret"], &[], &[(41, &[Text("masked")])]);
        host.update(cx, |host, cx| host.table.refresh(masked, Locale::En, cx));
        table.read_with(cx, |state, _| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.delegate().tsv(0), None);
        });
        draw(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        let new = Sample::new(&["id"], &[Access::Copy], &[(55, &[Text("changed")])]);
        host.update(cx, |host, cx| host.table.refresh(new, Locale::En, cx));
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
    }
}
