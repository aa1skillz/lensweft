//! File stages place the incumbent bindings and path picker in reading order.
use super::*;
use crate::studio::{commands, run_results::readable};
use crate::ui::{
    form_controls::file_stage,
    menu::{self, Choice},
    parts::{Density, Parts},
};
use instrument::Instrument;
use path_browse::path_sample::Sample;

pub(super) fn path(
    ui: &Instrument<'_, '_>,
    window: &Window,
    key: &str,
    title: Msg,
    hide_label: bool,
) -> Option<Div> {
    let (at, row) = ui.row(key)?;
    let (form, studio, theme, cx) = (ui.form, ui.studio, ui.t, ui.cx);
    let label = ui.locale.label(title);
    let parts = Parts::new(theme, Density::Compact);
    let input = row.shown_input();
    let value = input.map_or("", |input| input.read(cx).value());
    let facts = match form.path_sample(cx) {
        Some(Sample::Text { lines, .. }) if hide_label => {
            local_count(ui.locale, *lines, "line", "lines", "dòng")
        }
        Some(Sample::Sheet { name, preview }) if hide_label && preview.table.is_some() => format!(
            "{} · {}",
            readable(name),
            local_count(
                ui.locale,
                preview.table.as_ref()?.rows().len(),
                "row",
                "rows",
                "hàng",
            )
        ),
        _ => String::new(),
    };
    let display = input.and_then(|input| {
        let focus = input.focus_handle(cx);
        if focus.is_focused(window) {
            return None;
        }
        let action = ui
            .locale
            .label(Msg::Source("Type a path", "Nhập đường dẫn"));
        let tile = div()
            .id(("stage-file-tile", at))
            .role(Role::Button)
            .track_focus(&focus)
            .min_w_0()
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                window.focus(&focus, cx);
                window.refresh();
            });
        Some(if value.is_empty() {
            tile.aria_label(format!("{label} · {action}"))
                .py_1()
                .child(parts.caption(action))
                .into_any_element()
        } else {
            tile.aria_label(format!("{label} · {value}"))
                .tooltip(commands::tip(theme, value))
                .child(file_stage::tile_with_icon(
                    value,
                    &facts,
                    if row.field.ty == FieldType::FolderPath {
                        Icon::ChooseFolder
                    } else {
                        Icon::File
                    },
                    theme,
                ))
                .into_any_element()
        })
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(!hide_label || value.is_empty(), |field| {
                field.child(parts.caption(label))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui.field_with(key, display)?.flex_1().min_w_0())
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
            .children(form.path_browse.note(at, theme)),
    )
}

pub(super) fn collision(ui: &Instrument<'_, '_>) -> Option<Div> {
    let (at, row) = ui.row("collision")?;
    row.collision?;
    let parts = Parts::new(ui.t, Density::Compact);
    let policy = ui
        .locale
        .label(Msg::Source("If it exists", "Nếu tệp đã có"));
    let stop = ui.locale.label(Msg::Source("Stop", "Dừng"));
    let open = ui.form.list_is_open(at);
    let trigger = parts
        .quiet_choice_field("file-stage-collision-policy", policy, stop.into(), open)
        .debug_selector(|| "file-stage-collision-policy".into())
        .track_focus(&row.focus)
        .key_context("ActivateChoice")
        .aria_label(format!("{policy} · {stop}"))
        .on_action(ui.cx.listener(move |studio, _: &ActivateChoice, w, c| {
            studio.open_field_list(at, !open, w, c);
        }));
    let offered = ui.studio.offered(ui.form, at, ui.locale);
    let decision = ui.studio.field_list(ui.form, at, trigger, offered, ui.cx);
    Some(
        instrument::column()
            .gap_1()
            .child(
                instrument::line()
                    .child(parts.note(policy).flex_none())
                    .child(div().flex_1().min_w_0().child(decision)),
            )
            .children(ui.errors.at("collision")),
    )
}

fn local_count(locale: Locale, count: usize, one: &str, many: &str, vi: &str) -> String {
    let noun = match locale {
        Locale::En if count == 1 => one,
        Locale::En => many,
        Locale::Vi => vi,
    };
    format!("{} {noun}", locale.quantity(count))
}

fn encoding(ui: &Instrument<'_, '_>) -> Option<Div> {
    use lensweft_runtime::file_encoding::FileEncoding;

    let current = ui.text("encoding").unwrap_or("");
    let value = if current.is_empty() { "utf-8" } else { current };
    literal_menu(
        ui,
        "encoding",
        "file-text-encoding",
        Msg::Source("Encoding", "Bảng mã"),
        value,
        value.to_ascii_uppercase().into(),
        FileEncoding::ALL
            .into_iter()
            .map(|encoding| {
                let key = encoding.id();
                (key.to_owned(), key.to_ascii_uppercase().into())
            })
            .collect(),
    )
}

fn literal_menu(
    ui: &Instrument<'_, '_>,
    key: &'static str,
    id: &'static str,
    label: Msg,
    value: &str,
    mut visible: SharedString,
    choices: Vec<(String, SharedString)>,
) -> Option<Div> {
    let (at, row) = ui.row(key)?;
    let input = row.input.as_ref()?.entity().clone();
    let focus = row.focus.clone();
    let picked = row.picked();
    let mut data = Vec::new();
    let mut items = choices
        .iter()
        .enumerate()
        .map(|(index, (key, label))| {
            Some(Choice {
                key: format!("literal-{index}").into(),
                label: label.clone(),
                checked: row.selected().is_none() && value == key,
            })
        })
        .collect::<Vec<_>>();
    for (choice, label) in ui.studio.offered(ui.form, at, ui.locale) {
        if let one_field::Picked::Data(index) = choice {
            data.push(index);
            if picked == choice {
                visible = label.clone();
            }
            items.push(Some(Choice {
                key: index.to_string().into(),
                label,
                checked: picked == choice,
            }));
        }
    }
    let label = ui.locale.label(label);
    let open = ui.form.list_is_open(at);
    let parts = Parts::new(ui.t, Density::Compact);
    let trigger = parts
        .quiet_choice_field(id, label, visible, open)
        .debug_selector(move || id.into())
        .track_focus(&focus)
        .key_context("ActivateChoice")
        .on_action(ui.cx.listener(move |studio, _: &ActivateChoice, w, cx| {
            studio.open_field_list(at, !open, w, cx);
        }));
    let studio = ui.cx.entity().downgrade();
    let toggled = studio.clone();
    let choose_focus = focus.clone();
    let list = menu::choices(
        format!("{id}-menu"),
        (trigger, &focus),
        gpui::Anchor::TopRight,
        open,
        items,
        move |open, w, cx| {
            let _ = toggled.update(cx, |studio, cx| studio.open_field_list(at, *open, w, cx));
        },
        move |selection, w, cx| {
            let text = selection
                .strip_prefix("literal-")
                .and_then(|at| at.parse::<usize>().ok())
                .and_then(|at| choices.get(at))
                .map(|(text, _)| text.clone());
            let data = selection.parse::<usize>().ok().filter(|i| data.contains(i));
            let Some(choice) = text
                .as_ref()
                .map(|_| one_field::Picked::Typed)
                .or_else(|| data.map(one_field::Picked::Data))
            else {
                return;
            };
            let studio = studio.clone();
            let focus = choose_focus.clone();
            let input = input.clone();
            let _ = studio.update(cx, |studio, _| studio.field_list_is_done());
            w.defer(cx, move |w, cx| {
                let _ = studio.update(cx, |studio, cx| {
                    if studio.file_busy || !focus.is_rendered(w) {
                        return;
                    }
                    let same = studio
                        .open_binding_form()
                        .and_then(|form| form.rows.get(at))
                        .and_then(|row| row.input.as_ref())
                        .is_some_and(|editor| editor.entity() == &input);
                    if !same {
                        return;
                    }
                    studio.stage_binding_choice(
                        at,
                        &focus,
                        BindingChoiceIntent::Pick(choice),
                        w,
                        cx,
                    );
                    let Some(text) = text else { return };
                    let current = studio
                        .open_binding_form()
                        .and_then(|form| form.rows.get(at))
                        .and_then(Row::literal);
                    if current == Some(&input) {
                        if key == "range" {
                            let opened = text == "partial";
                            if let Some(form) = studio.open_binding_form() {
                                form.path_browse.range_open = opened;
                            }
                            if !opened {
                                input.update(cx, |input, cx| input.replace_stage_value("", w, cx));
                            }
                        } else {
                            input.update(cx, |input, cx| input.replace_stage_value(&text, w, cx));
                        }
                        w.focus(&focus, cx);
                        studio.sample_chosen_file(w, cx);
                        cx.notify();
                    }
                });
            });
        },
    );
    Some(
        instrument::line()
            .justify_between()
            .child(parts.caption(label))
            .child(list),
    )
}

fn sample(ui: &Instrument<'_, '_>) -> Option<Stateful<Div>> {
    let observed = ui.form.path_sample(ui.cx)?;
    let theme = ui.t;
    let body = match observed {
        Sample::Exists => {
            let path = ui.text("path")?;
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
            let status = ui.locale.label(Msg::Source("exists", "tồn tại"));
            div()
                .text_color(rgb(theme.tone(crate::style::Family::Table).ink))
                .child(format!("{} · {status}", file_stage::shorten(name, 32)))
        }
        Sample::Text { first, .. } => div().text_size(px(metrics::CAPTION)).children(
            first
                .iter()
                .map(|line| div().truncate().child(readable(line))),
        ),
        Sample::Sheet { preview, .. } => table_sample(preview.table.as_ref()?, theme),
    };
    Some(
        body.id("file-stage-sample")
            .debug_selector(|| "file-stage-sample".into())
            .role(Role::Status)
            .min_w_0(),
    )
}

fn table_sample(table: &lensweft_runtime::csv::DataTable, theme: Theme) -> Div {
    let number: Vec<_> = table
        .columns()
        .take(4)
        .map(|column| column.ty == Scalar::Integer)
        .collect();
    let cells = |words: Vec<&str>| {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .h(px(25.))
            .border_b_1()
            .border_color(rgb(theme.border))
            .children(words.into_iter().zip(&number).map(|(cell, numeric)| {
                div()
                    .flex_basis(px(0.))
                    .flex_grow(1.)
                    .min_w_0()
                    .px_2()
                    .truncate()
                    .when(*numeric, Styled::text_right)
                    .child(readable(cell))
            }))
    };
    div()
        .text_size(px(metrics::CAPTION))
        .rounded_md()
        .overflow_hidden()
        .child(
            cells(table.columns().take(4).map(|column| column.name).collect())
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(
            table
                .rows()
                .iter()
                .take(3)
                .map(|row| cells(row.cells().iter().take(4).map(String::as_str).collect())),
        )
}

fn write_source(ui: &Instrument<'_, '_>) -> Option<Div> {
    let (at, row) = ui.row("table")?;
    if let Some(needed) = ui.studio.needed_first(at, row, (ui.t, ui.locale), ui.cx) {
        return Some(needed);
    }
    let parts = Parts::new(ui.t, Density::Compact);
    let title = ui.locale.label(Msg::Source("Rows from", "Lấy hàng từ"));
    let chosen = row.selected();
    let value: SharedString = selected_label(ui.studio, row).map_or_else(
        || {
            ui.locale
                .label(Msg::Source("Choose a table", "Chọn bảng"))
                .into()
        },
        SharedString::from,
    );
    let tone = ui.t.tone(crate::style::Family::Table);
    let open = ui.form.list_is_open(at);
    let trigger = parts
        .quiet_choice_field("file-write-source", title, value, open)
        .track_focus(&row.focus)
        .key_context("ActivateChoice")
        .on_action(ui.cx.listener(move |studio, _: &ActivateChoice, w, cx| {
            studio.open_field_list(at, !open, w, cx);
        }))
        .debug_selector(move || format!("r4-config-choice-{at}"))
        .when(chosen.is_some(), |trigger| {
            trigger.px_2().bg(rgb(tone.fill)).text_color(rgb(tone.ink))
        });
    let offered = ui.studio.offered(ui.form, at, ui.locale);
    let picker = ui.studio.field_list(ui.form, at, trigger, offered, ui.cx);
    let preview = chosen.and_then(|(id, _)| ui.studio.file_form_table(id));
    Some(
        instrument::column()
            .gap_1()
            .child(
                instrument::line()
                    .child(parts.note(title).flex_none())
                    .child(div().flex_1().min_w_0().child(picker)),
            )
            .children(preview.map(|table| {
                let rows = ui.locale.quantity(table.rows().len());
                let cols = ui.locale.quantity(table.columns().len());
                let words = match ui.locale {
                    Locale::En => format!("{rows} rows, {cols} columns will be written"),
                    Locale::Vi => format!("Sẽ ghi {rows} hàng, {cols} cột"),
                };
                div()
                    .mt_1()
                    .child(
                        parts
                            .note(words.clone())
                            .id("file-write-preview-count")
                            .role(Role::Note)
                            .aria_label(words),
                    )
                    .child(table_sample(table, ui.t))
            }))
            .children(ui.errors.at("table")),
    )
}

fn workbook_choices(ui: &Instrument<'_, '_>) -> Option<Div> {
    let parts = Parts::new(ui.t, Density::Compact);
    let say = |en, vi| ui.locale.label(Msg::Source(en, vi));
    let sheet = Msg::Source("Sheet", "Trang tính");
    let current = ui.text("sheet").unwrap_or("");
    let sheet_choice = ui
        .form
        .workbook_sheets(ui.cx)
        .filter(|sheets| !sheets.is_empty())
        .and_then(|sheets| {
            literal_menu(
                ui,
                "sheet",
                "file-workbook-sheet",
                sheet,
                current,
                if current.is_empty() {
                    say("Choose a sheet", "Chọn trang tính").into()
                } else {
                    readable(current).into()
                },
                sheets
                    .iter()
                    .map(|sheet| {
                        let name = readable(&sheet.name);
                        let label = sheet.rows.map_or_else(
                            || name.clone(),
                            |rows| {
                                format!(
                                    "{name} · {}",
                                    local_count(ui.locale, rows, "row", "rows", "hàng")
                                )
                            },
                        );
                        (sheet.name.clone(), label.into())
                    })
                    .collect(),
            )
        })
        .or_else(|| {
            Some(
                instrument::column()
                    .gap_1()
                    .child(parts.caption(ui.locale.label(sheet)))
                    .child(ui.field("sheet")?),
            )
        })?;
    let all = say("All used cells", "Tất cả ô đã dùng");
    let partial = say("Only some cells", "Chỉ một vùng ô");
    let (_, row) = ui.row("range")?;
    let show_range = ui.form.shows_workbook_range(row, ui.cx);
    let range = literal_menu(
        ui,
        "range",
        "file-workbook-range",
        Msg::Source("Cell range", "Vùng ô"),
        if show_range { "partial" } else { "all" },
        (if show_range { partial } else { all }).into(),
        vec![
            ("all".into(), all.into()),
            ("partial".into(), partial.into()),
        ],
    )?;
    let range_input = row.shown_input().filter(|_| show_range).map(|input| {
        div()
            .children(ui.form.exact_control_reveal(&input.focus_handle(ui.cx)))
            .child(input.clone())
    });
    Some(
        instrument::column()
            .gap_1()
            .child(sheet_choice)
            .child(range)
            .children(ui.errors.at("sheet"))
            .children(range_input)
            .children(ui.errors.at("range")),
    )
}

pub(super) fn render(ui: &Instrument<'_, '_>, window: &Window) -> Option<AnyElement> {
    let view = match ui.form.entry.id {
        "pdf.merge" => {
            let (at, _) = ui.row("files")?;
            instrument::column()
                .child(ui.studio.file_rows(ui.form, at, ui.t, ui.cx)?)
                .children(ui.errors.at("files"))
                .child(path(
                    ui,
                    window,
                    "path",
                    Msg::Source("Save to", "Lưu vào"),
                    false,
                )?)
                .child(collision(ui)?)
        }
        "csv.write" => instrument::column()
            .child(write_source(ui)?)
            .child(path(
                ui,
                window,
                "path",
                Msg::Source("Save to", "Lưu vào"),
                false,
            )?)
            .child(collision(ui)?),
        "excel.read_file" | "file.read_text" | "file.exists" => {
            let mut view = instrument::column().child(path(
                ui,
                window,
                "path",
                Msg::Source("File", "Tệp"),
                true,
            )?);
            if ui.form.entry.id == "excel.read_file" {
                view = view.child(workbook_choices(ui)?);
            }
            if ui.form.entry.id == "file.read_text" {
                view = view.child(encoding(ui)?).children(ui.errors.at("encoding"));
            }
            view.children(sample(ui))
        }
        _ => return None,
    };
    Some(view.into_any_element())
}
