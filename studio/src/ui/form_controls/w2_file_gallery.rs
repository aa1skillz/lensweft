//! Exercise the staged file forms through Actions and the real picker callbacks.
use super::*;
use crate::ui::form_controls::field::gallery::{draw, w2_frame};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use std::{path::PathBuf, time::Duration};

mod workbook {
    include!("../../../../crates/lensweft-runtime/tests/support/workbook.rs");
}

fn frame(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    w2_frame(cx, name, |dark, cx| {
        studio.update_in(cx, |s, w, c| {
            w.focus(&s.focus, c);
            s.apply_theme(dark, c);
        });
        draw(cx);
        cx.update(|w, c| {
            let studio = studio.read(c);
            assert_eq!(studio.document.editable().unwrap().editor().undo_depth(), 0);
            let bounds = studio.form_bounds(w);
            assert_eq!(bounds.size.width, px(340.));
            bounds
        })
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    draw(cx);
}

fn pick(studio: &Entity<Studio>, cx: &mut VisualTestContext, paths: Vec<PathBuf>) {
    click(cx, "path-browse-0");
    if cfg!(target_os = "linux") && std::env::var_os("LENSWEFT_FORM_GALLERY").is_some() {
        // The screenshot platform has a different file chooser from TestAppContext.
        studio.update_in(cx, |s, w, c| s.receive_gallery_paths(paths, w, c));
    } else {
        cx.simulate_path_prompt_response(move |_| Some(paths));
    }
    cx.executor().allow_parking();
    draw(cx);
}

fn fill(studio: &Entity<Studio>, cx: &mut VisualTestContext, fields: &[(&str, &str)]) {
    studio.update_in(cx, |s, w, c| {
        let form = s.open_binding_form().unwrap();
        for &(key, value) in fields {
            let row = form.rows.iter().find(|row| row.field.key == key).unwrap();
            row.literal()
                .unwrap()
                .update(c, |text, c| text.restore_value(value, w, c));
        }
        c.notify();
    });
    draw(cx);
}

fn wait_for_sample(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        if cx.debug_bounds("file-stage-sample").is_some() {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(10));
        draw(cx);
    }
    panic!("the explicitly chosen file has no visible sample");
}

#[gpui::test]
fn mounted_w2_excel_read(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Dispatch.xlsx");
    let rows = workbook::rows(&[
        &["Order", "Amount", "Status"],
        &["1001", "420", "Packed"],
        &["1002", "1120", "Sent"],
        &["1004", "640", "Ready"],
    ]);
    std::fs::write(&file, workbook::xlsx(&[("Dispatch", &rows)], &[])).unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "excel.read_file");
    fill(&studio, cx, &[("sheet", "Dispatch")]);
    pick(&studio, cx, vec![file]);
    wait_for_sample(cx);
    frame(&studio, cx, "read-excel");
}

#[gpui::test]
fn mounted_w2_text_read(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Dispatch notes.txt");
    std::fs::write(&file, "1001 · Packed\n1002 · Sent\n1004 · Ready\n").unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "file.read_text");
    pick(&studio, cx, vec![file]);
    wait_for_sample(cx);
    click(cx, "file-text-encoding");
    assert!(cx.debug_bounds("dropdown-menu").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("dropdown-menu").is_none());
    frame(&studio, cx, "read-text");
}

#[gpui::test]
fn mounted_w2_exists(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("orders.csv");
    std::fs::write(&file, "Order,Amount\nA-1,20\n").unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "file.exists");
    fill(&studio, cx, &[("path", file.to_str().unwrap())]);
    assert!(cx.debug_bounds("file-stage-sample").is_none());
    pick(&studio, cx, vec![file]);
    wait_for_sample(cx);
    frame(&studio, cx, "file-exists");
}

#[gpui::test]
fn mounted_w2_merge(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = pdf_pages_stage::mount_file(app, "pdf.merge");
    let paths = [
        "/orders/invoice-1002.pdf",
        "/orders/packing-list.pdf",
        "/orders/dispatch-note.pdf",
    ];
    pick(&studio, cx, paths.map(PathBuf::from).to_vec());
    fill(&studio, cx, &[("path", "/orders/dispatch-packet.pdf")]);
    if cx.debug_bounds("file-stage-collision-policy").is_some() {
        click(cx, "file-stage-collision-policy");
    }
    frame(&studio, cx, "merge-pdf");
    let first = cx.debug_bounds("chosen-file-0").unwrap();
    let last = cx.debug_bounds("chosen-file-2").unwrap();
    let start = point(first.left() + px(20.), first.center().y);
    let finish = point(last.left() + px(20.), last.center().y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        point(start.x, start.y + px(10.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    draw(cx);
    cx.simulate_mouse_move(finish, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(finish, MouseButton::Left, Modifiers::default());
    draw(cx);
    let order = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, c| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("PDF form")
            };
            serde_json::from_str::<Vec<String>>(form.rows[0].literal().unwrap().read(c).value())
                .unwrap()
        })
    };
    assert_eq!(order(cx), [paths[1], paths[2], paths[0]]);
    click(cx, "chosen-file-up-2");
    assert_eq!(order(cx), [paths[1], paths[0], paths[2]]);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(order(cx), paths);
}

#[gpui::test]
fn mounted_w2_split(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = pdf_pages_stage::mount_file(app, "pdf.split");
    fill(
        &studio,
        cx,
        &[
            ("path", "/orders/invoice.pdf"),
            ("pages", "2, 4–6"),
            ("folder", "/orders/invoice parts"),
        ],
    );
    if cx.debug_bounds("file-stage-collision-policy").is_some() {
        click(cx, "file-stage-collision-policy");
    }
    assert!(cx.debug_bounds("pdf-range-entry").is_some());
    frame(&studio, cx, "split-pdf");
}

#[gpui::test]
fn mounted_w2_csv_write(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = pdf_pages_stage::mount_file(app, "csv.write");
    fill(&studio, cx, &[("path", "/orders/orders export.csv")]);
    for (key, variable) in [("table", "orders_table"), ("file", "export_path")] {
        studio.update_in(cx, |s, w, c| {
            let (at, focus, data) = {
                let form = s.open_binding_form().unwrap();
                let (at, row) = form
                    .rows
                    .iter()
                    .enumerate()
                    .find(|(_, r)| r.field.key == key)
                    .unwrap();
                (
                    at,
                    row.focus.clone(),
                    row.choices
                        .iter()
                        .position(|(id, _)| id.as_str() == variable)
                        .unwrap(),
                )
            };
            s.stage_binding_choice(
                at,
                &focus,
                BindingChoiceIntent::Pick(one_field::Picked::Data(data)),
                w,
                c,
            );
        });
        draw(cx);
    }
    draw(cx);
    if cx.debug_bounds("file-stage-collision-policy").is_some() {
        click(cx, "file-stage-collision-policy");
    }
    frame(&studio, cx, "write-csv");
}
