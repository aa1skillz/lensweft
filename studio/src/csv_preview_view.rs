//! Read-only GPUI adapter inside the existing Properties scroll region.
use super::*;
use crate::csv_preview::{Sample, Scope};

fn visible_preview<'a>(
    draft: &'a Draft,
    destination: Option<&Id>,
) -> Option<Result<&'a Sample, ()>> {
    draft.csv_preview.as_ref().and_then(|preview| {
        preview.for_scope(&Scope {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node: draft.selected.clone()?,
            destination: destination?.clone(),
        })
    })
}

pub(super) fn panel(
    draft: &Draft,
    destination: Option<&Id>,
    locale: Locale,
    theme: Theme,
    height: f32,
) -> Div {
    let preview = visible_preview(draft, destination);
    let title = locale.label(["CSV preview · Read-only", "Xem trước CSV · Chỉ đọc"]);
    let root = div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_2()
        .pt_3()
        .border_t_1()
        .border_color(rgb(theme.border))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
    let status = |text: &'static str, error: bool| {
        div()
            .id("csv-preview-status")
            .debug_selector(|| "csv-preview-status".into())
            .role(if error { Role::Alert } else { Role::Status })
            .aria_label(text)
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(if error { theme.danger } else { theme.muted }))
            .child(text)
    };
    match preview {
        None => root.child(status(
            locale.label(["No result for this step yet.", "Bước này chưa có kết quả."]),
            false,
        )),
        Some(Err(())) => root.child(status(
            locale.label([
                "Cannot preview this result. No rows shown.",
                "Không thể xem trước kết quả này. Không hiển thị dòng nào.",
            ]),
            true,
        )),
        Some(Ok(sample)) => {
            let rows = sample.rows.len();
            let columns = sample.headers.len();
            let summary = match locale {
                Locale::En => format!(
                    "Showing {rows}/{} rows · {columns}/{} columns",
                    sample.total_rows, sample.total_columns
                ),
                Locale::Vi => format!(
                    "{rows}/{} dòng đầu · {columns}/{} cột",
                    sample.total_rows, sample.total_columns
                ),
            };
            root.child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(summary),
            )
            .child(table(sample, title, theme, height))
            .when(rows == 0, |root| {
                root.child(status(
                    locale.label([
                        "Headers only. No data rows.",
                        "Chỉ có tiêu đề. Không có dòng dữ liệu.",
                    ]),
                    false,
                ))
            })
        }
    }
}

fn table(
    sample: &Sample,
    title: &'static str,
    theme: Theme,
    height: f32,
) -> impl IntoElement + use<> {
    const INDEX_WIDTH: f32 = 32.;
    const CELL_WIDTH: f32 = 144.;
    let row = |index: usize, values: &[String]| {
        let header = index == 0;
        let mut row = div()
            .id(("csv-row", index))
            .role(Role::Row)
            .flex()
            .flex_none()
            .items_center()
            .h(px(height))
            .border_b_1()
            .border_color(rgb(theme.border))
            .when(header, |r| {
                r.bg(rgb(theme.panel)).font_weight(FontWeight::SEMIBOLD)
            })
            .child(
                div()
                    .w(px(INDEX_WIDTH))
                    .flex_none()
                    .text_center()
                    .text_color(rgb(theme.muted))
                    .child(if header {
                        "#".into()
                    } else {
                        index.to_string()
                    }),
            );
        for (col, value) in values.iter().enumerate() {
            row = row.child(
                div()
                    .id(("csv-cell", col))
                    .role(if header {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    })
                    .aria_label(value.clone())
                    .w(px(CELL_WIDTH))
                    .flex_none()
                    .px_2()
                    .truncate()
                    .child(value.clone()),
            );
        }
        row
    };
    div()
        .id("csv-preview-table")
        .debug_selector(|| "csv-preview-table".into())
        .role(Role::Table)
        .aria_label(title)
        .min_w_0()
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .bg(rgb(theme.canvas))
        .text_color(rgb(theme.ink))
        .text_size(px(metrics::BODY))
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(INDEX_WIDTH + CELL_WIDTH * sample.headers.len() as f32))
                .child(row(0, &sample.headers))
                .children(
                    sample
                        .rows
                        .iter()
                        .enumerate()
                        .map(|(i, cells)| row(i + 1, cells)),
                ),
        )
}

#[gpui::test]
fn csv_preview_is_read_only_and_expires_on_undo(cx: &mut gpui::TestAppContext) {
    use crate::csv_preview::Preview;
    cx.update(|app| {
        crate::studio::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1366.), px(900.)));
    cx.simulate_keystrokes("a c s v enter x tab tab tab space tab tab enter alt-3");
    // GPUI only records selectors with debug assertions. Check the actual
    // binding and panel state in every profile, including Windows release CI.
    fn destination(draft: &Draft) -> &Id {
        let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("expected a selected CSV action");
        };
        assert_eq!(action.id(), "csv.read");
        &node.bindings().outputs["table"]
    }
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(destination(draft).as_str(), "csv_rows");
        assert!(visible_preview(draft, Some(destination(draft))).is_none());
    });
    debug_assert!(cx.debug_bounds("csv-preview-status").is_some());
    let scope = |draft: &Draft| Scope {
        workflow: draft.document().id().clone(),
        revision: draft.document().revision(),
        node: draft.selected.clone().unwrap(),
        destination: destination(draft).clone(),
    };
    let before = studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        let before = draft.document().clone();
        let cells = ["007".to_owned()];
        draft.csv_preview = Some(Preview::from_visible_table(
            scope(draft),
            [("id", lensweft_editor::Scalar::Text, false)].into_iter(),
            [cells.as_slice()].into_iter(),
            &[true],
        ));
        cx.notify();
        before
    });
    cx.run_until_parked();
    debug_assert!(cx.debug_bounds("csv-preview-table").is_some());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let sample = visible_preview(draft, Some(destination(draft)))
            .unwrap()
            .unwrap();
        assert_eq!(sample.rows[0], ["\"007\""]);
        assert_eq!(draft.document(), &before);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(draft.is_dirty());
    });
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        draft.csv_preview = Some(Preview::failed(scope(draft)));
        cx.notify();
    });
    cx.run_until_parked();
    debug_assert!(cx.debug_bounds("csv-preview-table").is_none());
    debug_assert!(cx.debug_bounds("csv-preview-status").is_some());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(matches!(
            visible_preview(draft, Some(destination(draft))),
            Some(Err(()))
        ));
        assert_eq!(draft.document(), &before);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
    cx.simulate_keystrokes("ctrl-z");
    debug_assert!(cx.debug_bounds("csv-preview-status").is_none());
    debug_assert!(cx.debug_bounds("csv-preview-table").is_none());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(visible_preview(draft, Some(&Id::new("csv_rows").unwrap())).is_none());
    });
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "csv_result_test.rs"]
mod csv_result;
