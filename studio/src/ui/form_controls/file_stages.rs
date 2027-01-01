//! File stages place the incumbent bindings and path picker in reading order.
use super::*;
use crate::studio::commands;
use crate::ui::{
    form_controls::file_stage,
    parts::{Button, Density, Parts},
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
            "{name} · {}",
            local_count(ui.locale, table.rows().len(), "row", "rows", "hàng")
        ),
        _ => String::new(),
    };
    let editor = if row.choices.is_empty() {
        input.map(|input| {
            let focus = input.focus_handle(cx);
            let focus_edit = focus.clone();
            div().flex_1().min_w_0().when_else(
                value.is_empty() || focus.is_focused(window),
                |row| {
                    row.children(form.exact_control_reveal(&focus))
                        .child(input.clone())
                },
                |row| {
                    row.child(
                        div()
                            .id(("stage-file-tile", at))
                            .role(Role::Button)
                            .track_focus(&focus)
                            .aria_label(format!("{label} · {value}"))
                            .tooltip(commands::tip(theme, value))
                            .on_click(move |_, window, cx| {
                                window.focus(&focus_edit, cx);
                                window.refresh();
                            })
                            .child(file_stage::tile(value, &facts, theme)),
                    )
                },
            )
        })
    } else {
        None
    };
    let inline_error = editor.is_some().then(|| ui.errors.at(key)).flatten();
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
                    .child(match editor {
                        Some(editor) => editor,
                        None => ui.field(key)?.flex_1().min_w_0(),
                    })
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
            .children(inline_error),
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
            .button("file-stage-collision-policy", Button::Quiet, stop, None)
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
                .map(|line| div().truncate().child(line.clone())),
        ),
        Sample::Sheet { table, .. } => {
            let row = |cells: Vec<&str>| {
                instrument::line().children(
                    cells
                        .into_iter()
                        .map(|cell| div().flex_1().min_w_0().truncate().child(cell.to_owned())),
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
                ("encoding", Msg::Source("Encoding", "Bảng mã")),
            ] {
                if let Some(field) = ui.field(key) {
                    view = view
                        .child(Parts::new(ui.t, Density::Compact).caption(ui.locale.label(title)))
                        .child(field);
                }
            }
            view.children(sample(ui))
        }
        _ => return None,
    };
    Some(view.into_any_element())
}
