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
        Some(Sample::Sheet { name, table }) if hide_label => format!(
            "{} · {}",
            readable(name),
            local_count(ui.locale, table.rows().len(), "row", "rows", "hàng")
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
    let decision = if row.index == 0 {
        let focus = row.focus.clone();
        let pick = move |studio: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
            studio.stage_binding_choice(
                at,
                &focus,
                BindingChoiceIntent::Pick(one_field::Picked::Fixed(1)),
                w,
                c,
            );
        };
        let keyboard = pick.clone();
        parts
            .quiet_choice_field("file-stage-collision-policy", policy, stop.into(), false)
            .debug_selector(|| "file-stage-collision-policy".into())
            .track_focus(&row.focus)
            .key_context("ActivateChoice")
            .aria_label(format!("{policy} · {stop}"))
            .on_action(ui.cx.listener(move |studio, _: &ActivateChoice, w, c| {
                keyboard(studio, w, c);
            }))
            .on_click(ui.cx.listener(move |studio, _, w, c| {
                pick(studio, w, c);
            }))
            .into_any_element()
    } else {
        parts.caption(stop).into_any_element()
    };
    Some(
        instrument::line()
            .justify_between()
            .child(parts.caption(policy))
            .child(decision)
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

    let (at, row) = ui.row("encoding")?;
    let current = ui.text("encoding").unwrap_or("");
    let value = if current.is_empty() { "utf-8" } else { current };
    let input = row.input.as_ref()?.entity().clone();
    let focus = row.focus.clone();
    let picked = row.picked();
    let mut data = Vec::new();
    let mut items = FileEncoding::ALL
        .into_iter()
        .map(|encoding| {
            let key = encoding.id();
            Some(Choice {
                key: key.into(),
                label: key.to_ascii_uppercase().into(),
                checked: row.selected().is_none() && value == key,
            })
        })
        .collect::<Vec<_>>();
    let mut visible: SharedString = value.to_ascii_uppercase().into();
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
    let label = ui.locale.label(Msg::Source("Encoding", "Bảng mã"));
    let open = ui.form.list_is_open(at);
    let parts = Parts::new(ui.t, Density::Compact);
    let trigger = parts
        .quiet_choice_field("file-text-encoding", label, visible, open)
        .debug_selector(|| "file-text-encoding".into())
        .track_focus(&focus)
        .key_context("ActivateChoice")
        .on_action(ui.cx.listener(move |studio, _: &ActivateChoice, w, cx| {
            studio.open_field_list(at, !open, w, cx);
        }));
    let studio = ui.cx.entity().downgrade();
    let toggled = studio.clone();
    let choose_focus = focus.clone();
    let list = menu::choices(
        "file-text-encodings",
        (trigger, &focus),
        gpui::Anchor::TopRight,
        open,
        items,
        move |open, w, cx| {
            let _ = toggled.update(cx, |studio, cx| studio.open_field_list(at, *open, w, cx));
        },
        move |key, w, cx| {
            let text = FileEncoding::from_id(key).map(FileEncoding::id);
            let data = key.parse::<usize>().ok().filter(|i| data.contains(i));
            let Some(choice) = text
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
                        input.update(cx, |input, cx| input.replace_stage_value(text, w, cx));
                        w.focus(&focus, cx);
                        studio.sample_chosen_file(w, cx);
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
        Sample::Sheet { table, .. } => {
            let row = |cells: Vec<&str>| {
                instrument::line().children(
                    cells
                        .into_iter()
                        .map(|cell| div().flex_1().min_w_0().truncate().child(readable(cell))),
                )
            };
            div()
                .text_size(px(metrics::CAPTION))
                .child(
                    row(table.columns().take(4).map(|c| c.name).collect())
                        .font_weight(FontWeight::MEDIUM),
                )
                .children(
                    table
                        .rows()
                        .iter()
                        .take(3)
                        .map(|r| row(r.cells().iter().take(4).map(String::as_str).collect())),
                )
        }
    };
    Some(
        body.id("file-stage-sample")
            .debug_selector(|| "file-stage-sample".into())
            .role(Role::Status)
            .min_w_0(),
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
            .child(
                Parts::new(ui.t, Density::Compact).caption(
                    ui.locale
                        .label(Msg::Source("Table to save", "Bảng cần lưu")),
                ),
            )
            .child(ui.field("table")?)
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
            for (key, title) in [
                ("sheet", Msg::Source("Sheet", "Trang tính")),
                ("range", Msg::Source("Cell range", "Vùng ô")),
            ] {
                if let Some(field) = ui.field(key) {
                    view = view
                        .child(Parts::new(ui.t, Density::Compact).caption(ui.locale.label(title)))
                        .child(field);
                }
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
