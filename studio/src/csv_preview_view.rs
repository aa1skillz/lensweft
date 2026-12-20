//! Read-only GPUI adapter inside the existing Properties scroll region.
use super::*;
use crate::catalog::Msg;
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
    let title = locale.label(Msg::CsvPreview);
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
        None => root.child(status(locale.label(Msg::CsvMissing), false)),
        Some(Err(())) => root.child(status(locale.label(Msg::CsvUnavailable), true)),
        Some(Ok(sample)) => {
            let rows = sample.rows.len();
            let columns = sample.headers.len();
            let summary = locale.format(crate::catalog::Pattern::CsvPreviewSummary {
                rows: locale.quantity(rows),
                columns: locale.quantity(columns),
                total_rows: locale.quantity(sample.total_rows),
                total_columns: locale.quantity(sample.total_columns),
            });
            root.child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(summary),
            )
            .child(table(sample, title, theme, height))
            .when(rows == 0, |root| {
                root.child(status(locale.label(Msg::CsvHeadersOnly), false))
            })
        }
    }
}

// Size once for both header and body, solely from the bounded display projection.
// Hidden columns have a fixed footprint regardless of the underlying value length.
fn preview_widths(sample: &Sample) -> Vec<f32> {
    sample
        .headers
        .iter()
        .enumerate()
        .map(|(col, header)| {
            if header == "•••" {
                return 48.;
            }
            let cells = sample.rows.iter().filter_map(|row| row.get(col));
            std::iter::once(header)
                .chain(cells)
                .map(|value| {
                    // Reserve room for wide glyphs and the existing horizontal padding.
                    let units = value.chars().take(24).fold(0., |width, ch| {
                        width + if ch.is_ascii() { 8. } else { metrics::BODY }
                    });
                    (16. + units).clamp(64., 208.)
                })
                .fold(64., f32::max)
        })
        .collect()
}

fn table(
    sample: &Sample,
    title: &'static str,
    theme: Theme,
    height: f32,
) -> impl IntoElement + use<> {
    const INDEX_WIDTH: f32 = 32.;
    let widths = preview_widths(sample);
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
            .when(!header, |r| {
                r.hover(move |style| style.bg(rgb(theme.hover)))
            })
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
                    .w(px(widths[col]))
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
                .w(px(INDEX_WIDTH + widths.iter().sum::<f32>()))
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

#[test]
fn preview_widths_fit_short_columns_and_bound_long_values() {
    let mut sample = Sample {
        headers: vec![
            r#""id""#.into(),
            r#""city""#.into(),
            "•••".into(),
            "•••".into(),
        ],
        rows: Vec::new(),
        total_columns: 4,
        total_rows: 0,
    };
    assert_eq!(preview_widths(&sample), [64., 64., 48., 48.]);
    sample.rows.push(vec![
        r#""007""#.into(),
        r#""東京大阪""#.into(),
        "•••".into(),
        "•••".into(),
    ]);
    assert_eq!(preview_widths(&sample), [64., 84., 48., 48.]);
    sample.rows[0][1] = "x".repeat(64);
    assert_eq!(preview_widths(&sample), [64., 208., 48., 48.]);
}

#[gpui::test]
fn csv_preview_is_read_only_and_expires_on_undo(cx: &mut gpui::TestAppContext) {
    use crate::csv_preview::Preview;
    cx.update(|app| {
        crate::studio::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    cx.simulate_resize(size(px(1366.), px(900.)));
    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
        });
    };
    cx.simulate_keystrokes("a");
    draw(cx);
    cx.simulate_input("csv.read");
    draw(cx);
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().expect("CSV Picker open");
        let entry = picker.available(app).expect("authorable CSV result");
        assert_eq!((entry.id, entry.version), ("csv.read", 1));
        assert!(picker.result_focus(entry).is_rendered(w));
    });

    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().expect("CSV form open");
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected CSV Read bindings");
        };
        assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
        assert!(!form.editing());
        let path = form
            .rows
            .iter()
            .find(|row| row.field.role == FieldRole::Input && row.field.key == "path")
            .and_then(Row::literal)
            .expect("required Path input")
            .focus_handle(app);
        assert!(path.is_focused(w) && path.is_rendered(w));
    });
    // Submitting the opaque Path must reveal and focus the still-required Table.
    cx.simulate_keystrokes("x enter");
    draw(cx);
    let (back, cancel, add) = cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().expect("retain CSV form while staging");
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected the same CSV Read bindings");
        };
        assert_eq!(picker.error, Some(s.locale.label(Msg::SelectTable)));
        let table = form
            .rows
            .iter()
            .find(|row| {
                row.field.role == FieldRole::Output
                    && row.field.key == "table"
                    && row.field.ty == FieldType::DataTable
            })
            .expect("existing Table destination");
        assert_eq!(table.choices.len(), 1);
        assert_eq!(table.choices[0].0.as_str(), "csv_rows");
        assert!(table.selected().is_none());
        assert!(table.focus.is_focused(w) && table.focus.is_rendered(w));
        (
            s.configuration_back_focus(w, app)
                .expect("painted Back to results"),
            picker.cancel.clone(),
            picker.submit.clone(),
        )
    });
    // Search now owns a Back button before Cancel and Add. Prove which
    // painted control gets Enter instead of silently canceling the insert.
    for (keys, expected, label) in [
        ("space tab", &back, "Back to results"),
        ("tab", &cancel, "Cancel"),
        ("tab", &add, "Add"),
    ] {
        cx.simulate_keystrokes(keys);
        draw(cx);
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().expect("same CSV visit");
            assert!(picker.cancel == cancel && picker.submit == add);
            assert!(
                expected.is_focused(w) && expected.is_rendered(w),
                "CSV Read keyboard traversal must reach the painted {label}"
            );
        });
    }
    cx.simulate_keystrokes("enter");
    draw(cx);
    studio.read_with(cx, |s, _| assert!(s.picker.is_none()));
    cx.simulate_keystrokes("alt-3");
    draw(cx);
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
