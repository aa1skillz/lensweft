//! The PDF stage edits the existing literal draft and uses the same file picker,
//! collision binding and output row as the binding form.
use super::*;
use crate::ui::{
    form_controls::file_stage,
    parts::{Button as PartButton, Density, Parts},
};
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
        div()
            .id("pdf-range-entry")
            .debug_selector(|| "pdf-range-entry".into())
            .flex()
            .flex_col()
            .gap_1()
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.key != "enter"
                    || key.modifiers != gpui::Modifiers::default()
                    || key.is_ime_in_progress()
                    || !focus.is_focused(window)
                {
                    return;
                }
                let entry = draft.read(cx).input.clone();
                if entry.read(cx).is_composing() {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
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
            .child(div().w(px(104.)).child(input))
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

pub(super) fn render(
    studio: &Studio,
    form: &BindingForm,
    locale: Locale,
    theme: Theme,
    window: &Window,
    cx: &Context<Studio>,
    errors: Errors<'_>,
) -> Option<AnyElement> {
    if !ui::studio_kit_ready(cx) || !form.insertion_rows() {
        return None;
    }
    let [source, pages, destination, collision, ..] = form.rows.as_slice() else {
        return None;
    };
    let source = source.literal()?;
    let pages = pages.literal()?;
    let destination = destination.literal()?;
    let parts = Parts::new(theme, Density::Compact);
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let file = |at: usize, field: &Entity<TextInput>, label| {
        let text = field.read(cx);
        let value = text.value();
        let focus = text.focus_handle(cx);
        let focus_edit = focus.clone();
        let preview = div()
            .id(("pdf-file", at))
            .flex_1()
            .min_w_0()
            .role(Role::Button)
            .track_focus(&focus)
            .aria_label(format!("{label} · {value}"))
            .tooltip(commands::tip(theme, value))
            .on_click(move |_, w, c| {
                w.focus(&focus_edit, c);
                w.refresh();
            })
            .child(file_stage::tile(value, "", theme));
        let key = form.rows[at].field.key;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(at != 0 || value.is_empty(), |field| {
                field.child(parts.caption(label))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_else(
                        value.is_empty() || focus.is_focused(window),
                        |row| row.child(div().flex_1().min_w_0().child(field.clone())),
                        |row| row.child(preview),
                    )
                    .children(if value.is_empty() {
                        studio.path_browse_button(form, at, theme, cx)
                    } else {
                        studio.path_browse_button_named(
                            form,
                            at,
                            Msg::Source("Change", "Đổi"),
                            theme,
                            cx,
                        )
                    }),
            )
            .children(form.path_browse.note(at, theme))
            .children(errors.at(key))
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
    let policy = say("If it exists", "Nếu tệp đã có");
    let stop = say("Stop", "Dừng");
    let decision = if collision.index == 0 {
        let focus = collision.focus.clone();
        parts
            .button(
                "pdf-extract-collision-policy",
                PartButton::Quiet,
                stop,
                None,
            )
            .debug_selector(|| "pdf-extract-collision-policy".into())
            .track_focus(&collision.focus)
            .key_context("ActivateChoice")
            .aria_label(format!("{policy} · {stop}"))
            .on_action(cx.listener({
                let focus = focus.clone();
                move |studio, _: &ActivateChoice, w, c| {
                    studio.stage_binding_choice(
                        3,
                        &focus,
                        BindingChoiceIntent::Pick(one_field::Picked::Fixed(1)),
                        w,
                        c,
                    );
                }
            }))
            .on_click(cx.listener(move |studio, _, w, c| {
                studio.stage_binding_choice(
                    3,
                    &focus,
                    BindingChoiceIntent::Pick(one_field::Picked::Fixed(1)),
                    w,
                    c,
                );
            }))
            .into_any_element()
    } else {
        parts.caption(stop).into_any_element()
    };
    let count = parsed
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .map(|list| {
            let count = locale.quantity(list.pages().len());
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
            .child(file(0, source, say("PDF file", "Tệp PDF")))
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
                    .children(errors.at("pages").or_else(|| {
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
            .child(file(2, destination, say("Save to", "Lưu vào")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(parts.caption(policy))
                    .child(decision),
            )
            .children(errors.at("collision"))
            .into_any_element(),
    )
}

#[cfg(test)]
#[gpui::test]
fn mounted_w2_pdf(app: &mut gpui::TestAppContext) {
    use crate::ui::form_controls::field::gallery::{draw, w2_frame};
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    assert!(one_field::lists());
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_scale_factor_change(1.);
    let bytes = br#"{"schema_version":1,"workflow_id":"orders","name":"Daily orders","revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},"variables":[],"body":[]}"#;
    let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
        lensweft_editor::workflow::decode(bytes).unwrap()
    else {
        panic!("editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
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
    cx.simulate_input("pdf.extract_pages");
    draw(cx);
    let extract = cx
        .debug_bounds("library-pdf.extract_pages")
        .expect("Actions shows Extract PDF pages");
    library::double_click(cx, extract.center());
    draw(cx);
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
    cx.simulate_input("2, 4–6");
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_input("9");
    cx.simulate_keystrokes("enter");
    draw(cx);
    if cx.debug_bounds("pdf-extract-collision-policy").is_some() {
        let policy = cx.debug_bounds("pdf-extract-collision-policy").unwrap();
        cx.simulate_click(policy.center(), Modifiers::default());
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
    w2_frame(cx, "extract-pdf", |dark, cx| {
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
