//! Exercise the staged file forms through Actions and the real picker callbacks.
use super::*;
use crate::ui::form_controls::field::gallery::{draw, w2_frame, w2_locales};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use std::{path::PathBuf, time::Duration};

mod workbook {
    include!("../../../../crates/lensweft-runtime/tests/support/workbook.rs");
}

fn frame(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    let locale = studio.read_with(cx, |s, _| s.locale);
    w2_frame(cx, (name, locale), |dark, cx| {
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

fn confirm_stop(cx: &mut VisualTestContext) {
    if cx.debug_bounds("file-stage-collision-policy").is_some() {
        click(cx, "file-stage-collision-policy");
        cx.simulate_keystrokes("down enter");
        draw(cx);
    }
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
    for &locale in w2_locales() {
        excel_read_case(app, locale);
    }
}

fn excel_read_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Dispatch.xlsx");
    let rows = workbook::rows(&[
        &["Order", "Amount", "Status"],
        &["1001", "420", "Packed"],
        &["1002", "1120", "Sent"],
        &["1004", "640", "Ready"],
    ]);
    std::fs::write(&file, workbook::xlsx(&[("Dispatch", &rows)], &[])).unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "excel.read_file", locale, None);
    fill(&studio, cx, &[("sheet", "Dispatch")]);
    pick(&studio, cx, vec![file]);
    wait_for_sample(cx);
    frame(&studio, cx, "read-excel");
}

#[gpui::test]
fn mounted_w2_text_read(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        text_read_case(app, locale);
    }
}

fn text_read_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Dispatch notes.txt");
    std::fs::write(&file, "1001 · Packed\n1002 · Sent\n1004 · Ready\n").unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "file.read_text", locale, None);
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
    for &locale in w2_locales() {
        exists_case(app, locale);
    }
}

fn exists_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("orders.csv");
    std::fs::write(&file, "Order,Amount\nA-1,20\n").unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "file.exists", locale, None);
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
    for &locale in w2_locales() {
        merge_case(app, locale);
    }
}

fn merge_case(app: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = pdf_pages_stage::mount_file(app, "pdf.merge", locale, None);
    let dir = tempfile::tempdir().unwrap();
    let paths = [
        ("invoice-1002.pdf", 2),
        ("packing-list.pdf", 4),
        ("dispatch-note.pdf", 5),
    ]
    .map(|(name, pages)| {
        let path = dir.path().join(name);
        std::fs::write(&path, gallery_pdf(pages)).unwrap();
        path
    });
    pick(&studio, cx, paths.to_vec());
    fill(&studio, cx, &[("path", "/orders/dispatch-packet.pdf")]);
    confirm_stop(cx);
    cx.executor().allow_parking();
    for _ in 0..20 {
        if cx.debug_bounds("merge-file-total-3-11").is_some() {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(10));
        draw(cx);
    }
    assert!(cx.debug_bounds("merge-file-total-3-11").is_some());
    studio.read_with(cx, |s, c| {
        let expected = match locale {
            Locale::En => "3 files",
            Locale::Vi => "3 tệp",
        };
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("PDF form")
        };
        let given = form.given_words(locale, c);
        assert_eq!(given.as_deref(), Some(expected));
    });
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
    let names = paths.each_ref().map(|path| path.to_str().unwrap());
    assert_eq!(order(cx), [names[1], names[2], names[0]]);
    click(cx, "chosen-file-up-2");
    assert_eq!(order(cx), [names[1], names[0], names[2]]);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(order(cx), names);
}

fn gallery_pdf(count: usize) -> String {
    use std::fmt::Write as _;

    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    let kids = (3..count + 3)
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
    ];
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 72 72] >>";
    for (index, body) in objects
        .iter()
        .map(String::as_str)
        .chain(std::iter::repeat_n(page, count))
        .enumerate()
    {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{body}\nendobj", index + 1).unwrap();
    }
    let xref = pdf.len();
    let size = offsets.len() + 1;
    writeln!(pdf, "xref\n0 {size}\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(pdf, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        pdf,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .unwrap();
    pdf
}

#[gpui::test]
fn mounted_w2_split(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        split_case(app, locale);
    }
}

fn split_case(app: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = pdf_pages_stage::mount_file(app, "pdf.split", locale, None);
    fill(
        &studio,
        cx,
        &[
            ("path", "/orders/invoice.pdf"),
            ("pages", "2, 4–6"),
            ("folder", "/orders/invoice parts"),
        ],
    );
    confirm_stop(cx);
    assert!(cx.debug_bounds("pdf-range-entry").is_some());
    frame(&studio, cx, "split-pdf");
}

#[gpui::test]
fn mounted_w2_csv_write(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        csv_write_case(app, locale);
    }
}

fn csv_write_case(app: &mut TestAppContext, locale: Locale) {
    let directory = tempfile::tempdir().unwrap();
    let orders = directory.path().join("Orders.csv");
    std::fs::write(
        &orders,
        "Order,City,Amount,State\nA-1024,Hue,750,Paid\nA-1025,Hanoi,320,Open\n\
         A-1026,Da Nang,880,Paid\nA-1027,Hue,410,Open\nA-1028,Hanoi,900,Paid\nA-1029,Hue,760,Paid\n",
    ).unwrap();
    let (studio, cx) = pdf_pages_stage::mount_file(app, "csv.write", locale, Some(&orders));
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
                        .unwrap_or_else(|| panic!("expected {variable} for {key}")),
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
    confirm_stop(cx);
    cx.simulate_accessibility_activation();
    draw(cx);
    let sample = locale.label(Msg::Source(
        "6 rows, 4 columns will be written",
        "Sẽ ghi 6 hàng, 4 cột",
    ));
    cx.update(|w, _| assert!(crate::ui::spoken(w.debug_a11y_tree_json()).contains(sample)));
    frame(&studio, cx, "write-csv");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert!(
            s.no_open_form(),
            "{:?}",
            s.picker.as_ref().and_then(|picker| picker.error)
        );
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let [
            _,
            Node::Action {
                action: Action::Catalog(step),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("expected Write CSV after Read CSV");
        };
        assert_eq!(
            step.bindings().inputs["table"],
            Input::Variable(Id::new("orders_table").unwrap())
        );
        assert_eq!(
            step.bindings().outputs["file"],
            Id::new("export_path").unwrap()
        );
    });
}
