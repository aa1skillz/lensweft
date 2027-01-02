//! The PDF stage edits the existing literal draft and uses the same file picker,
//! collision binding and output row as the binding form.
use super::*;
use crate::ui::parts::{Button as PartButton, Density, Parts};
use crate::{studio::commands, style::Family};
use gpui::RenderOnce;

#[derive(IntoElement)]
struct PageEntry {
    bound: Entity<TextInput>,
    locale: Locale,
    theme: Theme,
}

struct RangeDraft {
    input: Entity<TextInput>,
    refused: Option<String>,
}

impl RenderOnce for PageEntry {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            bound,
            locale,
            theme,
        } = self;
        let id: SharedString = format!("pdf-page-entry-{:?}-{locale:?}", bound.entity_id()).into();
        let focus = bound.read(cx).focus_handle(cx);
        let draft = window.use_keyed_state(id, cx, |_, cx| RangeDraft {
            input: cx.new(|cx| {
                let mut input = TextInput::new(
                    theme,
                    "7, 9–12",
                    locale.label(Msg::Source("Add pages", "Thêm trang")),
                    cx,
                )
                .at_stage_focus(focus.clone())
                .for_a_form(0.);
                input.stage_ink(crate::input::StageInk::Plain);
                input
            }),
            refused: None,
        });
        let input = draft.read(cx).input.clone();
        let rejected = draft.read(cx).refused.as_deref() == Some(input.read(cx).value().trim());
        let remove_from = bound.clone();
        let remove_input = input.clone();
        div()
            .id("pdf-range-entry")
            .key_context("PdfPageEntry")
            .debug_selector(|| "pdf-range-entry".into())
            .flex()
            .flex_col()
            .gap_1()
            .on_action(move |_: &RemoveLastPdfPage, window, cx| {
                let text = remove_input.read(cx);
                if text.is_composing() {
                    return;
                }
                if !text.value().is_empty() {
                    remove_input.update(cx, |input, cx| input.erase_before_cursor(window, cx));
                    return;
                }
                let Ok(current) = typed_editors::pdf_page_lines(remove_from.read(cx).value())
                else {
                    return;
                };
                let keep = current.pages().iter().take(current.pages().len() - 1);
                let raw = keep.map(u32::to_string).collect::<Vec<_>>().join("\n");
                remove_from.update(cx, |input, cx| input.replace_stage_value(&raw, window, cx));
            })
            .on_action(move |_: &AddPdfPages, window, cx| {
                let entry = draft.read(cx).input.clone();
                if entry.read(cx).is_composing() {
                    return;
                }
                let value = entry.read(cx).value().trim().to_owned();
                if value.is_empty() {
                    return;
                }
                let before = bound.read(cx).value().trim();
                let joined = if before.is_empty() {
                    value.clone()
                } else {
                    format!("{before}\n{value}")
                };
                if typed_editors::pdf_page_lines(&joined).is_ok() {
                    bound.update(cx, |input, cx| {
                        input.replace_stage_value(&joined, window, cx)
                    });
                    entry.update(cx, |input, cx| input.restore_value("", window, cx));
                    draft.update(cx, |draft, cx| {
                        draft.refused = None;
                        cx.notify();
                    });
                } else {
                    draft.update(cx, |draft, cx| {
                        draft.refused = Some(value);
                        cx.notify();
                    });
                }
            })
            .child(
                div()
                    .debug_selector(|| "pdf-range-editor".into())
                    .w(px(104.))
                    .child(input),
            )
            .when(rejected, |entry| {
                entry.child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.danger))
                        .child(locale.label(Msg::Source(
                            "Add distinct pages or ranges.",
                            "Thêm trang hoặc khoảng trang khác nhau.",
                        ))),
                )
            })
    }
}

pub(super) fn render(ui: &instrument::Instrument<'_, '_>, window: &Window) -> Option<AnyElement> {
    let (form, locale, theme, cx) = (ui.form, ui.locale, ui.t, ui.cx);
    if !crate::ui::studio_kit_ready(cx) || !form.insertion_rows() {
        return None;
    }
    let (_, row) = ui.row("pages")?;
    let pages = row.literal()?;
    let parts = Parts::new(theme, Density::Compact);
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let destination = if form.entry.id == "pdf.split" {
        "folder"
    } else {
        "destination"
    };
    let text = pages.read(cx);
    let raw = text.value();
    let parsed =
        (!text.is_composing() && !raw.is_empty()).then(|| typed_editors::pdf_page_lines(raw));
    let tone = theme.tone(Family::File);
    let mut chips = div().flex().flex_wrap().items_center().gap_1();
    if let Some(Ok(list)) = &parsed {
        for (at, &page) in list.pages().iter().take(12).enumerate() {
            let field = pages.clone();
            let remove = match locale {
                Locale::En => format!("Remove page {page}"),
                Locale::Vi => format!("Bỏ trang {page}"),
            };
            let page_chip = parts
                .button(("pdf-page-remove", at), PartButton::Quiet, "", None)
                .aria_label(remove.clone())
                .tooltip(commands::tip(theme, &remove))
                .bg(rgb(tone.fill))
                .text_color(rgb(tone.ink))
                .child(format!("{page}  ×"))
                .on_click(move |_, w, c| {
                    field.update(c, |draft, c| {
                        let Ok(list) = typed_editors::pdf_page_lines(draft.value()) else {
                            return;
                        };
                        let raw = list
                            .pages()
                            .iter()
                            .filter(|&&n| n != page)
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join("\n");
                        draft.replace_stage_value(&raw, w, c);
                    });
                });
            chips = chips.child(page_chip);
        }
        if list.pages().len() > 12 {
            let more = list.pages().len() - 12;
            chips = chips.child(parts.caption(match locale {
                Locale::En => format!("and {more} more"),
                Locale::Vi => format!("và {more} trang nữa"),
            }));
        }
    }
    let count = parsed
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .map(|list| {
            let count = locale.quantity(list.pages().len());
            if destination == "folder" {
                return match locale {
                    Locale::En if list.pages().len() == 1 => format!("{count} file"),
                    Locale::En => format!("{count} files"),
                    Locale::Vi => format!("{count} tệp"),
                };
            }
            match locale {
                Locale::En if list.pages().len() == 1 => format!("{count} page"),
                Locale::En => format!("{count} pages"),
                Locale::Vi => format!("Đã chọn {count} trang"),
            }
        });
    Some(
        div()
            .id("pdf-pages-stage")
            .debug_selector(|| "pdf-pages-stage".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(file_stages::path(
                ui,
                window,
                "path",
                Msg::Source("PDF file", "Tệp PDF"),
                true,
            )?)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(count.map(|count| {
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(tone.ink))
                            .py(px(4.))
                            .child(count)
                    }))
                    .child(parts.caption(say("Pages in this order", "Thứ tự trang")))
                    .child(chips.child(PageEntry {
                        bound: pages.clone(),
                        locale,
                        theme,
                    }))
                    .children(ui.errors.at("pages").or_else(|| {
                        matches!(parsed, Some(Err(_))).then(|| {
                            div()
                                .text_color(rgb(theme.danger))
                                .text_size(px(metrics::CAPTION))
                                .child(say(
                                    "Enter distinct pages or ranges, such as 2, 4–6.",
                                    "Nhập các trang hoặc khoảng trang khác nhau, ví dụ 2, 4–6.",
                                ))
                                .into_any_element()
                        })
                    })),
            )
            .child(file_stages::path(
                ui,
                window,
                destination,
                Msg::Source("Save to", "Lưu vào"),
                false,
            )?)
            .child(file_stages::collision(ui)?)
            .into_any_element(),
    )
}

#[cfg(test)]
pub(super) fn mount_file<'a>(
    app: &'a mut gpui::TestAppContext,
    action: &str,
    locale: Locale,
    orders: Option<&std::path::Path>,
) -> (Entity<Studio>, &'a mut gpui::VisualTestContext) {
    use crate::ui::form_controls::field::gallery::draw;
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    assert!(one_field::lists());
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_scale_factor_change(1.);
    let mut seed = serde_json::json!({
        "schema_version": 1, "workflow_id": "orders", "name": "Daily orders", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}}, "body": [],
        "variables": [{"id":"orders_table","name":"Orders","type":"DataTable","scope":"input"}],
    });
    if let Some(path) = orders {
        seed["variables"][0]["scope"] = "output".into();
        seed["body"] = serde_json::json!([{
            "id":"read_orders","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
            "outputs":{"table":"orders_table"},
        }]);
        seed["variables"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id":"export_path","name":"Exported orders","type":"FilePath","scope":"output",
            }));
    }
    let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
        lensweft_editor::workflow::decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.library_show_all = true;
        s.apply_theme(false, c);
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        s.workbench.prefs[Side::Right as usize].open = true;
        s.workbench.prefs[Side::Right as usize].size = 340;
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    draw(cx);
    if orders.is_some() {
        cx.simulate_keystrokes("ctrl-f5");
        draw(cx);
        let confirm = cx
            .debug_bounds("run-file-confirm-0")
            .expect("permission for Orders");
        in_memory_run::read_first(cx);
        cx.simulate_click(confirm.center(), gpui::Modifiers::default());
        cx.executor().allow_parking();
        draw(cx);
        let run = cx.debug_bounds("runtime-v1-submit").expect("Run");
        in_memory_run::read_first(cx);
        cx.simulate_click(run.center(), gpui::Modifiers::default());
        cx.executor().allow_parking();
        for _ in 0..200 {
            draw(cx);
            if studio.read_with(cx, |s, _| s.last_run().is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
        }
        studio.read_with(cx, |s, _| {
            let report = s.last_report().expect("the Orders run finished");
            assert_eq!(
                report.terminal,
                lensweft_runtime::runtime_v1::Terminal::Succeeded
            );
            let id = Id::new("orders_table").unwrap();
            let table = s
                .file_form_table(&id)
                .expect("the completed run filled Orders");
            assert_eq!((table.rows().len(), table.columns().len()), (6, 4));
        });
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
            c.notify();
        });
    }
    if !cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.actions");
        cx.simulate_keystrokes("enter");
        draw(cx);
    }
    cx.update(|w, c| {
        let focus = studio.read(c).library_search.focus_handle(c);
        w.focus(&focus, c);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(action);
    draw(cx);
    let extract = cx
        .debug_bounds(format!("library-{action}").leak())
        .expect("Actions shows the requested step");
    library::double_click(cx, extract.center());
    draw(cx);
    (studio, cx)
}

#[cfg(test)]
#[gpui::test]
fn mounted_w2_pdf(app: &mut gpui::TestAppContext) {
    use crate::ui::form_controls::field::gallery::w2_locales;
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        pdf_case(app, locale);
    }
}

#[cfg(test)]
fn pdf_case(app: &mut gpui::TestAppContext, locale: Locale) {
    use crate::ui::form_controls::field::gallery::{draw, w2_frame};
    let (studio, cx) = mount_file(app, "pdf.extract_pages", locale, None);
    studio.update_in(cx, |s, w, c| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("expected the PDF binding form");
        };
        assert_eq!(form.entry.id, "pdf.extract_pages");
        for (row, words) in [
            (0, r"C:\Orders\Purchase orders 2026.pdf"),
            (2, r"C:\Orders\Selected pages.pdf"),
        ] {
            form.rows[row]
                .literal()
                .unwrap()
                .update(c, |text, c| text.restore_value(words, w, c));
        }
        w.focus(&form.rows[1].literal().unwrap().focus_handle(c), c);
        form.reveal_focus(w, c);
        c.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("pdf-pages-stage").is_some());
    assert!(cx.debug_bounds("pdf-range-entry").is_some());
    let editor = cx.debug_bounds("pdf-range-editor").unwrap();
    cx.simulate_click(editor.center(), gpui::Modifiers::default());
    draw(cx);
    cx.simulate_input("2, 4–6");
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_input("9");
    cx.simulate_keystrokes("enter");
    draw(cx);
    if cx.debug_bounds("file-stage-collision-policy").is_some() {
        let policy = cx.debug_bounds("file-stage-collision-policy").unwrap();
        cx.simulate_click(policy.center(), gpui::Modifiers::default());
        draw(cx);
        cx.simulate_keystrokes("down enter");
        draw(cx);
    }
    studio.read_with(cx, |s, cx| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("binding form")
        };
        assert_eq!(form.rows[3].index, 1);
        assert_eq!(
            form.rows[3].collision.unwrap().binding(form.rows[3].index),
            Ok(Input::Text("fail".into()))
        );
        let field = form.rows[1].literal().unwrap().read(cx);
        assert_eq!(
            typed_editors::pdf_page_lines(field.value())
                .unwrap()
                .pages(),
            [2, 4, 5, 6, 9]
        );
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
    w2_frame(cx, ("extract-pdf", locale), |dark, cx| {
        studio.update_in(cx, |s, w, c| {
            w.focus(&s.focus, c);
            s.apply_theme(dark, c);
        });
        draw(cx);
        cx.update(|w, c| {
            let bounds = studio.read(c).form_bounds(w);
            assert_eq!(bounds.size.width, px(340.));
            bounds
        })
    });
}
