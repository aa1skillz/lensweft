//! Local sample and staging controls for the HTTP table projection.
use super::*;
use lensweft_editor::{
    web_table::Projection,
    workflow::{JsonLiteral, JsonValue, json_pointer::JsonPointer},
};
use serde_json::{Value, json};

use crate::studio::private_values::{is_secret, safe_json};
use std::cell::{Cell, RefCell};

// Partial sensitive edits live only in this guard. The input, accessibility
// tree and first-row examples see the display copy exclusively.
#[derive(Default)]
struct Sample {
    partial: Option<String>,
    rows: Option<Value>,
}

impl Sample {
    fn edit(
        &mut self,
        shown: &str,
        range: std::ops::Range<usize>,
        insert: &str,
        locale: Locale,
    ) -> Option<(String, usize)> {
        let original = self.partial.as_deref().unwrap_or(shown);
        let offset = |at| {
            if self.partial.is_none() {
                return at;
            }
            original
                .char_indices()
                .nth(shown[..at].chars().count())
                .map_or(original.len(), |(i, _)| i)
        };
        let start = offset(range.start);
        let end = offset(range.end);
        if original.len() - (end - start) + insert.len() > JsonValue::MAX_WEB_PAGE_BYTES {
            return None;
        }
        let raw = [&original[..start], insert, &original[end..]].concat();
        let caret = start + insert.len();
        if let Ok(parsed) = JsonValue::parse_web_page(&raw) {
            let safe = safe_json(parsed.as_value(), JsonValue::MAX_WEB_PAGE_BYTES * 6, locale);
            let rows: Value = serde_json::from_str(&safe).ok()?;
            let unchanged = parsed.as_value() == &rows;
            self.rows = Some(rows);
            self.partial = None;
            return Some(if unchanged {
                (raw, caret)
            } else {
                let end = safe.len();
                (safe, end)
            });
        }
        self.rows = None;
        if raw.contains('\\') || raw.split('"').any(is_secret) || is_secret(&raw) {
            let mut display = String::new();
            let mut position = 0;
            for (at, ch) in raw.char_indices() {
                display.push(match ch {
                    '[' | ']' | '{' | '}' | ':' | ',' | '"' | '\n' | ' ' => ch,
                    _ => '•',
                });
                if at < caret {
                    position = display.len();
                }
            }
            self.partial = Some(raw);
            Some((display, position))
        } else {
            self.partial = None;
            Some((raw, caret))
        }
    }
}

fn same_column(line: &str, other: &str) -> bool {
    fn path(line: &str) -> Option<&str> {
        let path = line.splitn(3, '|').nth(2)?;
        Some(path.strip_prefix(' ').unwrap_or(path))
    }
    path(line).is_some_and(|p| Some(p) == path(other))
}

const SAMPLE_CHOICES: usize = 12;
const SETTINGS: [(&str, &str, &str, &str); 7] = [
    ("max_rows", "Row limit", "Giới hạn số dòng", "20000"),
    (
        "mode",
        "Paging · blank, page, or offset",
        "Phân trang · để trống, page hoặc offset",
        "",
    ),
    ("parameter", "Query parameter", "Tham số truy vấn", "page"),
    (
        "start",
        "First page or offset",
        "Trang hoặc độ dời đầu tiên",
        "0",
    ),
    ("max_pages", "Request limit", "Giới hạn số yêu cầu", "201"),
    (
        "pause_ms",
        "Pause between requests (ms)",
        "Nghỉ giữa các yêu cầu (ms)",
        "100",
    ),
    (
        "stop_status",
        "End on HTTP status after the first page (optional)",
        "Dừng ở mã HTTP sau trang đầu (tùy chọn)",
        "",
    ),
];

pub(in crate::studio::file_form) struct Form {
    sample: Entity<TextInput>,
    cache: Rc<RefCell<Sample>>,
    editing: Rc<Cell<bool>>,
    sample_open: Rc<std::cell::Cell<bool>>,
    sample_focus: FocusHandle,
    pages_open: Rc<std::cell::Cell<bool>>,
    pages_focus: FocusHandle,
    list: Entity<TextInput>,
    columns: Entity<TextInput>,
    settings: Vec<Entity<TextInput>>,
    list_choices: Vec<FocusHandle>,
    column_choices: Vec<FocusHandle>,
    _watch: Vec<gpui::Subscription>,
}

struct Options {
    lists: Vec<String>,
    columns: Vec<(String, &'static str)>,
}

impl Form {
    pub(in crate::studio::file_form) fn said(&self, cx: &App) -> String {
        let inputs = [&self.sample, &self.list, &self.columns];
        let inputs = inputs.into_iter().chain(&self.settings);
        let words: Vec<_> = inputs.map(|input| input.read(cx).value()).collect();
        format!("{words:?}")
    }

    pub(in crate::studio::file_form) fn new(
        value: Option<&Input>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let saved = match value {
            Some(Input::Json(value)) => value.as_value(),
            _ => &Value::Null,
        };
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let sample_label = say("Answer sample", "Mẫu phản hồi");
        let cache = Rc::new(RefCell::new(Sample::default()));
        let edits = cache.clone();
        let sample = cx.new(|c| {
            TextInput::multiline(theme, "", r#"[{"id": 42, "name": "Ann"}]"#, sample_label, c)
                .guarded(Box::new(move |shown, range, insert| {
                    edits.borrow_mut().edit(shown, range, insert, locale)
                }))
        });
        let list_label = say(
            "Where the rows are, empty for the whole answer",
            "Vị trí các dòng, để trống nếu là cả câu trả lời",
        );
        let list = cx.new(|c| {
            TextInput::new(theme, "/orders", list_label, c)
                .with_value(saved["list"].as_str().unwrap_or(""))
                .for_a_form(0.)
        });
        let lines = saved["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|column| {
                let ty = column["type"].as_str()?;
                let ty = if let Some(minutes) = column["utc_offset_minutes"].as_i64() {
                    format!("{ty} {minutes}")
                } else {
                    ty.to_owned()
                };
                Some(format!(
                    "{ty} | {} | {}",
                    column["name"].as_str()?,
                    column["path"].as_str()?
                ))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let column_label = say(
            "Columns: type | name | place",
            "Các cột: kiểu | tên | vị trí",
        );
        let columns = cx.new(|c| {
            TextInput::multiline(
                theme,
                &lines,
                "text | Product | /lines/0/name",
                column_label,
                c,
            )
        });
        let settings: Vec<_> = SETTINGS
            .iter()
            .map(|&(key, en, vi, default)| {
                let value = if key == "max_rows" {
                    &saved[key]
                } else {
                    &saved["pages"][key]
                };
                let text = match value {
                    Value::String(text) => text.clone(),
                    Value::Number(number) => number.to_string(),
                    _ => default.to_owned(),
                };
                cx.new(|c| {
                    TextInput::new(theme, "", say(en, vi), c)
                        .with_value(&text)
                        .for_a_form(0.)
                })
            })
            .collect();
        let watch = [&sample, &list, &settings[0], &settings[1], &columns]
            .into_iter()
            .map(|input| cx.observe(input, |_, _, cx| cx.notify()))
            .collect();
        Self {
            sample,
            cache,
            editing: Rc::default(),
            sample_open: Rc::default(),
            sample_focus: cx.focus_handle().tab_stop(true),
            pages_open: Rc::new(std::cell::Cell::new(value.is_some())),
            pages_focus: cx.focus_handle().tab_stop(true),
            list,
            columns,
            settings,
            _watch: watch,
            list_choices: (0..SAMPLE_CHOICES)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            column_choices: (0..SAMPLE_CHOICES)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
        }
    }

    pub(super) fn track_sample(&mut self, w: &mut Window, cx: &mut Context<Studio>) {
        let focus = self.sample.focus_handle(cx);
        let enter = self.editing.clone();
        let leave = self.editing.clone();
        self._watch.push(cx.on_focus_in(&focus, w, move |_, _, cx| {
            enter.set(true);
            cx.notify();
        }));
        self._watch
            .push(cx.on_focus_out(&focus, w, move |_, _, _, cx| {
                leave.set(false);
                cx.notify();
            }));
    }

    fn expanded(&self) -> bool {
        self.sample_open.get() || self.editing.get()
    }

    fn options(&self, cx: &App) -> Options {
        let mut options = Options {
            lists: Vec::new(),
            columns: Vec::new(),
        };
        let sample = self.cache.borrow();
        let Some(raw) = &sample.rows else {
            return options;
        };

        if !raw.is_array() || !self.list.read(cx).value().is_empty() {
            candidates(raw, "", 0, &mut options.lists);
        }
        if let Some(rows) = JsonPointer::parse(self.list.read(cx).value())
            .ok()
            .and_then(|path| path.resolve(raw).ok())
            .and_then(Value::as_array)
        {
            for row in rows.iter().take(8) {
                fields(row, "", 0, &mut options.columns);
            }
        }
        options
    }

    fn paging(&self, cx: &App) -> bool {
        !self.settings[1].read(cx).value().trim().is_empty()
    }

    fn inputs(&self, cx: &App) -> impl Iterator<Item = &Entity<TextInput>> {
        let count = if self.paging(cx) { SETTINGS.len() } else { 2 };
        [&self.sample, &self.list, &self.columns]
            .into_iter()
            .chain(&self.settings[..count])
    }

    pub(in crate::studio::file_form) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let choices = self.options(cx);
        let mut stops = vec![];
        let populated = !choices.columns.is_empty();
        stops.extend(self.list_choices.iter().take(choices.lists.len()).cloned());
        stops.extend(
            self.column_choices
                .iter()
                .take(choices.columns.len())
                .cloned(),
        );
        if populated {
            stops.push(self.sample_focus.clone());
        }
        if !populated || self.expanded() {
            stops.push(self.sample.focus_handle(cx));
        }
        stops.push(self.pages_focus.clone());
        if self.pages_open.get() {
            stops.extend(self.inputs(cx).skip(1).map(|input| input.focus_handle(cx)));
        }
        stops
    }

    pub(in crate::studio::file_form) fn composing(&self, cx: &App) -> bool {
        self.inputs(cx).any(|input| input.read(cx).is_composing())
    }

    pub(in crate::studio::file_form) fn binding(
        &self,
        locale: Locale,
        cx: &App,
    ) -> Result<Input, &'static str> {
        let bad = locale.label(Msg::Source(
            "Check the list path, columns, row limit, and paging settings. Use type | name | path for each column.",
            "Kiểm tra đường dẫn danh sách, cột, giới hạn dòng và phân trang. Dùng kiểu | tên | đường dẫn cho từng cột.",
        ));
        let setting = |index: usize| self.settings[index].read(cx).value().trim();
        let number = |index| setting(index).parse::<u64>().map_err(|_| bad);
        let mut columns = Vec::new();
        for line in self
            .columns
            .read(cx)
            .value()
            .lines()
            .filter(|line| !line.trim().is_empty())
        {
            let mut parts = line.splitn(3, '|');
            let (Some(ty), Some(name), Some(path)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(bad);
            };
            let (ty, name) = (ty.trim(), name.trim());
            let path = path.strip_prefix(' ').unwrap_or(path);
            let column = if let Some(offset) = ty.strip_prefix("unix_date ") {
                let offset = offset.parse::<i64>().map_err(|_| bad)?;
                json!({"name":name,"path":path,"type":"unix_date","utc_offset_minutes":offset})
            } else {
                json!({"name":name,"path":path,"type":ty})
            };
            columns.push(column);
        }
        let mut config = json!({
            "list":self.list.read(cx).value(),
            "columns":columns,
            "max_rows":number(0)?,
        });
        let mode = setting(1);
        if self.paging(cx) {
            let mut pages = json!({
                "mode":mode, "parameter":setting(2), "start":number(3)?,
                "max_pages":number(4)?, "pause_ms":number(5)?,
            });
            if !setting(6).is_empty() {
                pages["stop_status"] = json!(number(6)?);
            }
            config["pages"] = pages;
        }
        Projection::read(&config).ok_or(bad)?;
        let literal = JsonLiteral::parse(&config.to_string()).map_err(|_| bad)?;
        Ok(Input::Json(literal))
    }

    pub(in crate::studio::file_form) fn render(
        &self,
        theme: Theme,
        locale: Locale,
        cx: &Context<Studio>,
    ) -> impl IntoElement {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let options = self.options(cx);
        let mut ui = div().flex().flex_col().gap_2();
        let parts = crate::ui::parts::Parts::new(theme, crate::ui::parts::Density::Compact);
        let cols = options.columns.len();
        if self.sample.read(cx).refused_edit() {
            ui = ui.child(div().text_color(rgb(theme.danger)).child(say(
                "Paste a complete JSON answer of up to 1 MB.",
                "Dán phản hồi JSON đầy đủ, tối đa 1 MB.",
            )));
        }
        let sample_cache = self.cache.borrow();
        let parsed = &sample_cache.rows;
        let first = parsed.as_ref().and_then(|raw| {
            JsonPointer::parse(self.list.read(cx).value())
                .ok()?
                .resolve(raw)
                .ok()?
                .as_array()?
                .first()
        });
        for (index, path) in options.lists.into_iter().enumerate() {
            let caption = if path.is_empty() {
                say("The whole answer", "Cả câu trả lời").into()
            } else {
                path.clone()
            };
            ui = ui.child(choice(
                theme,
                ("web-array", index),
                caption,
                &self.list_choices[index],
                &self.list,
                path,
                None,
            ));
        }
        if cols > 0 {
            ui = ui.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    // The hosted form already separates rows by 9 px.
                    .pt(px(7.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(say("Keep", "Giữ lại")),
                    )
                    .child(parts.caption(say("First row of the sample", "Dòng đầu của mẫu"))),
            );
        }
        for (index, (path, ty)) in options.columns.into_iter().enumerate() {
            let name = path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("value");
            let example = first
                .and_then(|row| JsonPointer::parse(&path).ok()?.resolve(row).ok())
                .map(|item| match item {
                    Value::String(text) => text.chars().take(24).collect::<String>(),
                    Value::Bool(_) | Value::Number(_) => item.to_string(),
                    _ => String::new(),
                })
                .unwrap_or_default();
            let config = format!("{ty} | {} | {path}", name.replace('|', " "));
            let picked = self
                .columns
                .read(cx)
                .value()
                .lines()
                .any(|line| same_column(line, &config));
            let caption = if path.matches('/').count() > 1 {
                path.clone()
            } else {
                name.to_owned()
            };
            ui = ui.child(choice(
                theme,
                ("web-column", index),
                caption,
                &self.column_choices[index],
                &self.columns,
                config,
                Some((picked, example)),
            ));
        }
        if cols > 0 {
            let label = say("Answer sample", "Mẫu phản hồi");
            let open = self.expanded();
            let sample = self.sample_open.clone();
            let toggle = move |c: &mut Context<Studio>| {
                sample.set(!open);
                c.notify();
            };
            let unit = match (locale, cols) {
                (Locale::En, 1) => "column",
                (Locale::En, _) => "columns",
                _ => "cột",
            };
            ui = ui.child(
                parts
                    .row("sample-fold", label, true)
                    .px_0()
                    .track_focus(&self.sample_focus)
                    .key_context("ActivateChoice")
                    .aria_expanded(open)
                    .child(div().flex_1().child(label))
                    .child(parts.caption(format!("{cols} {unit}")))
                    .child(
                        if open {
                            Icon::Expanded
                        } else {
                            Icon::Collapsed
                        }
                        .glyph(theme.muted),
                    )
                    .on_action(cx.listener({
                        let toggle = toggle.clone();
                        move |_, _: &ActivateChoice, _, c| toggle(c)
                    }))
                    .on_click(cx.listener(move |_, _, _, c| toggle(c))),
            );
        }
        if cols == 0 {
            ui = ui.child(labelled(
                "web-sample",
                say(
                    "Paste one answer from the server",
                    "Dán một phản hồi từ máy chủ",
                ),
                &self.sample,
            ));
        } else if self.expanded() {
            ui = ui.child(
                div()
                    .debug_selector(|| "web-sample".into())
                    .child(self.sample.clone()),
            );
        }
        let open = self.pages_open.get();
        let fold = self.pages_open.clone();
        let toggle = move |_: &mut Window, c: &mut Context<Studio>| {
            fold.set(!open);
            c.notify();
        };
        let label = say("Rows and pages", "Dòng và trang");
        let count = if self.paging(cx) { SETTINGS.len() } else { 2 };
        let pages = if !self.paging(cx) {
            say("1 page", "1 trang").to_owned()
        } else {
            self.settings[1].read(cx).value().to_owned()
        };
        let summary = pages;
        ui = ui.child(
            parts
                .row("web-pages", label, true)
                .px_0()
                .track_focus(&self.pages_focus)
                .key_context("ActivateChoice")
                .aria_expanded(open)
                .child(div().flex_1().child(label))
                .child(parts.caption(summary))
                .child(
                    if open {
                        Icon::Expanded
                    } else {
                        Icon::Collapsed
                    }
                    .glyph(theme.muted),
                )
                .debug_selector(|| "web-pages".into())
                .on_action(cx.listener({
                    let toggle = toggle.clone();
                    move |_, _: &ActivateChoice, w, c| toggle(w, c)
                }))
                .on_click(cx.listener(move |_, _, w, c| toggle(w, c))),
        );
        if !open {
            return ui;
        }
        ui = ui.child(labelled(
            "web-list",
            say(
                "Where the rows are, empty for the whole answer",
                "Vị trí các dòng, để trống nếu là cả câu trả lời",
            ),
            &self.list,
        ));
        ui = ui.child(labelled("web-columns", say("Columns: type | name | place", "Các cột: kiểu | tên | vị trí"), &self.columns))
            .child(div().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).child(say(
                "text, integer, decimal, boolean, json, or unix_date with UTC offset in minutes (e.g. unix_date 420).",
                "text, integer, decimal, boolean, json hoặc unix_date kèm độ lệch UTC theo phút (ví dụ unix_date 420).",
            )));
        for (&(key, en, vi, _), input) in SETTINGS[..count].iter().zip(&self.settings) {
            ui = ui.child(labelled(key, say(en, vi), input));
        }
        ui
    }
}

fn labelled(id: &'static str, label: &'static str, input: &Entity<TextInput>) -> impl IntoElement {
    div()
        .debug_selector(move || format!("web-table-{id}"))
        .flex()
        .flex_col()
        .child(div().text_size(px(metrics::CAPTION)).child(label))
        .child(input.clone())
}

fn choice(
    theme: Theme,
    (id, index): (&'static str, usize),
    caption: String,
    focus: &FocusHandle,
    input: &Entity<TextInput>,
    value: String,
    column: Option<(bool, String)>,
) -> impl IntoElement {
    let append = column.is_some();
    let input = input.clone();
    let apply = move |w: &mut Window, cx: &mut App| {
        input.update(cx, |input, cx| {
            let value = if append && input.value().lines().any(|line| same_column(line, &value)) {
                input
                    .value()
                    .lines()
                    .filter(|line| !same_column(line, &value))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else if append && !input.value().is_empty() {
                format!("{}\n{value}", input.value())
            } else {
                value.clone()
            };
            input.restore_value(&value, w, cx);
        });
    };
    let keyboard = apply.clone();
    let parts = crate::ui::parts::Parts::new(theme, crate::ui::parts::Density::Compact);
    let control = if let Some((checked, example)) = column {
        parts
            .check((id, index), caption, checked)
            .px_0()
            .w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .truncate()
                    .text_color(rgb(theme.muted))
                    .child(example),
            )
    } else {
        parts
            .row((id, index), caption.clone(), true)
            .child(div().min_w_0().truncate().child(caption))
    };
    control
        .debug_selector(move || format!("{id}-{index}"))
        .track_focus(focus)
        .key_context("ActivateChoice")
        .on_action(move |_: &ActivateChoice, w, cx| keyboard(w, cx))
        .on_click(move |_, w, cx| apply(w, cx))
}

fn pointer(parent: &str, child: &str) -> String {
    format!("{parent}/{}", child.replace('~', "~0").replace('/', "~1"))
}

fn candidates(value: &Value, path: &str, depth: usize, lists: &mut Vec<String>) {
    if depth > 5 || lists.len() == SAMPLE_CHOICES {
        return;
    }
    match value {
        Value::Array(_) => lists.push(path.to_owned()),
        Value::Object(entries) => {
            for (key, value) in entries {
                candidates(value, &pointer(path, key), depth + 1, lists);
            }
        }
        _ => {}
    }
}

fn fields(value: &Value, path: &str, depth: usize, columns: &mut Vec<(String, &'static str)>) {
    if depth > 5 || columns.len() == SAMPLE_CHOICES {
        return;
    }
    let ty = match value {
        Value::Object(entries) => {
            for (key, value) in entries {
                fields(value, &pointer(path, key), depth + 1, columns);
            }
            return;
        }
        Value::Array(items) => {
            if let Some(item) = items.first() {
                fields(item, &pointer(path, "0"), depth + 1, columns);
            }
            "json"
        }
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_i64() => "integer",
        Value::Number(_) => "decimal",
        Value::Null => return,
        Value::String(_) => "text",
    };
    if columns.len() < SAMPLE_CHOICES
        && !columns.iter().any(|(seen, _)| seen == path)
        && !path.chars().any(char::is_control)
    {
        columns.push((path.into(), ty));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn mounted_wave_api(app: &mut gpui::TestAppContext) {
        let _renderer = crate::ui::form_controls::field::gallery::renderer(app);
        app.update(|cx| {
            crate::ui::init_studio_kit(cx);
            bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let entry = crate::catalog::registered_entry(
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_TABLE_VERSION,
        )
        .unwrap();
        for locale in [Locale::En, Locale::Vi] {
            let target_id = Id::new("orders").unwrap();
            let workflow = WorkflowDocument::with_variables(
                Id::new("order_flow").unwrap(),
                0,
                vec![],
                vec![Variable {
                    id: target_id.clone(),
                    name: "Orders".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Output,
                }],
            )
            .unwrap();
            let draft = Draft::new(WorkflowDraft::new("Orders", EditorSession::new(workflow)));
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(1440.), px(900.)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |studio, w, cx| {
                studio.home = None;
                studio.locale = locale;
                studio.replace_document(Document::Editable(Box::new(draft)), "", w, cx);
                w.activate_window();
                let target = studio.document.editable().unwrap().target_after_selection();
                studio.open_picker(target, None, true, w, cx);
                studio.configure_bindings(entry, FormMode::Insert, w, cx);
            });
            studio.update_in(cx, |studio, w, c| {
                let Phase::Bindings(form) = &studio.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                for row in &form.rows {
                    if let Some(input) = row.literal() {
                        let text = match row.field.key {
                            "host" => "https://orders.example/v1/orders",
                            _ => continue,
                        };
                        input.update(c, |i, c| i.restore_value(text, w, c));
                    }
                    if let Some(p) = &row.projection {
                        p.sample.update(c, |i, c| {
                            i.restore_value(r#"[{"record":{"access_token":"hidden"}}]"#, w, c);
                            assert!(!i.value().contains("hidden"));
                        });
                        assert_eq!(p.options(c).columns[0].0, "/record/access_token");
                        p.sample.update(c, |i, c| {
                            i.restore_value(
                                r#"[{"order":1001,"customer":"An Le","amount":420}]"#,
                                w,
                                c,
                            );
                        });
                        p.columns.update(c, |i, c| {
                            i.restore_value(
                                "integer | order | /order\ninteger | amount | /amount",
                                w,
                                c,
                            )
                        });
                        assert_eq!(p.options(c).columns.len(), 3);
                    }
                }
                w.focus(&form.rows[0].focus, c);
                c.notify();
            });
            crate::studio::capture_wave_three(&studio, cx, "api", locale);
            assert!(studio.read_with(cx, |s, _| {
                s.document.editable().unwrap().document().body().is_empty()
            }));
        }
    }

    fn safe_sample(raw: &str) -> Option<String> {
        Sample::default()
            .edit("", 0..0, raw, Locale::En)
            .map(|v| v.0)
    }

    #[test]
    fn keep_tracks_paths_even_after_renaming_and_changing_type() {
        assert!(same_column("integer | Renamed | /a|b", "text | a | /a|b"));
        assert!(!same_column("text | a | /a ", "text | a | /a"));
    }

    #[test]
    fn sample_masks_only_sensitive_values_at_any_depth() {
        for raw in [
            r#"{"Authorization":"x"}"#,
            r#"{"pwd":"x","access_key":"x","mật khẩu":"x"}"#,
            r#"{"body":"{\"password\":\"x\"}"}"#,
            r#""{\"password\":\"x\"}""#,
            r#"[{"items":[{"aCcEsS_token":"x"}]}]"#,
            r#"{"sub":{"pass\u0077ord":"x"}}"#,
            r#"{"headers":{"x-api-key":"x"}}"#,
        ] {
            let masked = safe_sample(raw).unwrap();
            assert!(masked.contains("Hidden"));
            assert!(!masked.contains(r#""x""#));
        }
        let raw = r#"[{"order":"A-1042","note":"token","items":[{"password":"123"}]}]"#;
        assert_eq!(
            serde_json::from_str::<Value>(&safe_sample(raw).unwrap()).unwrap(),
            json!([{"items":[{"password":"Hidden"}],"note":"token","order":"A-1042"}])
        );
    }

    #[gpui::test]
    fn http_table_keyboard_journey_en_and_vi(app: &mut gpui::TestAppContext) {
        app.update(|cx| {
            crate::ui::init_studio_kit(cx);
            bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let entry = crate::catalog::registered_entry(
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_TABLE_VERSION,
        )
        .unwrap();
        for locale in [Locale::En, Locale::Vi] {
            let target_id = Id::new("orders").unwrap();
            let workflow = WorkflowDocument::with_variables(
                Id::new("order_flow").unwrap(),
                0,
                vec![],
                vec![Variable {
                    id: target_id.clone(),
                    name: "Orders".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Output,
                }],
            )
            .unwrap();
            let draft = Draft::new(WorkflowDraft::new("Orders", EditorSession::new(workflow)));
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(1440.), px(900.)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |studio, w, cx| {
                studio.locale = locale;
                studio.replace_document(Document::Editable(Box::new(draft)), "", w, cx);
                w.activate_window();
                let target = studio.document.editable().unwrap().target_after_selection();
                studio.open_picker(target, None, true, w, cx);
                studio.configure_bindings(entry, FormMode::Insert, w, cx);
            });
            let focus = |key, part, test: &mut gpui::VisualTestContext| {
                studio.update_in(test, |studio, w, cx| {
                    let Phase::Bindings(form) = &studio.picker.as_ref().unwrap().phase else {
                        panic!("HTTP table form missing");
                    };
                    let index = form
                        .rows
                        .iter()
                        .position(|row| row.field.key == key)
                        .unwrap();
                    form.reveal_row(index);
                    let row = &form.rows[index];
                    let target = if let Some(projection) = &row.projection {
                        match part {
                            "sample" => projection.sample.focus_handle(cx),
                            "mode" => projection.settings[1].focus_handle(cx),
                            "columns" => projection.columns.focus_handle(cx),
                            "list choice" => projection.list_choices[0].clone(),
                            "column choice" => projection.column_choices[0].clone(),
                            _ => panic!("unexpected projection field"),
                        }
                    } else if let Some(input) = row.literal() {
                        input.focus_handle(cx)
                    } else {
                        row.focus.clone()
                    };
                    w.focus(&target, cx);
                    cx.notify();
                });
                test.run_until_parked();
                test.update(|w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                });
            };
            focus("host", "", cx);
            cx.simulate_input("https://orders.example.invalid/api/index.php/orders?limit=100");
            focus("projection", "sample", cx);
            let protected = json!([{"pwd":"private-example", "access_key":"private-example", "mật khẩu":"private-example", "body":json!({"password":"private-example"}).to_string()}]).to_string();
            let quoted = json!(protected).to_string();
            for piece in [
                r#"[{"pwd":"private-example""#,
                "}]",
                " ",
                &protected,
                &quoted,
            ] {
                if piece == protected || piece == quoted {
                    cx.simulate_keystrokes("ctrl-a");
                }
                cx.simulate_input(piece);
                crate::ui::form_controls::field::gallery::draw(cx);
                studio.update_in(cx, |s, w, c| {
                    let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                        panic!()
                    };
                    let p = form
                        .rows
                        .iter()
                        .find_map(|r| r.projection.as_ref())
                        .unwrap();
                    assert!(p.sample.focus_handle(c).is_focused(w));
                    assert!(!p.sample.read(c).value().contains("private-example"));
                    assert!(
                        !w.debug_a11y_tree_json()
                            .unwrap()
                            .contains("private-example")
                    );
                    if piece == protected || piece == quoted {
                        assert_eq!(p.options(c).columns.len(), 4);
                        let cache = p.cache.borrow();
                        let first = &cache.rows.as_ref().unwrap()[0];
                        let hidden = if locale == Locale::En {
                            "Hidden"
                        } else {
                            "Đã ẩn"
                        };
                        for key in ["pwd", "access_key", "mật khẩu"] {
                            assert_eq!(first[key], hidden);
                        }
                        assert_eq!(first["body"]["password"], hidden);
                    }
                    if piece == " " {
                        assert_eq!(p.options(c).columns[0].0, "/pwd");
                        assert!(
                            !p.cache
                                .borrow()
                                .rows
                                .as_ref()
                                .unwrap()
                                .to_string()
                                .contains("private-example")
                        );
                    }
                });
            }
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(
                r#"{"list":[{"epoch":"1700000000","lines":[{"name":"sample only"}]}]}"#,
            );
            focus("projection", "list choice", cx);
            cx.simulate_keystrokes("enter");
            focus("projection", "column choice", cx);
            cx.simulate_keystrokes("enter");
            studio.update_in(cx, |s, w, c| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                let p = form
                    .rows
                    .iter()
                    .find_map(|r| r.projection.as_ref())
                    .unwrap();
                w.focus(&p.pages_focus, c);
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            focus("projection", "columns", cx);
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("unix_date 420 | Date | /epoch ");
            focus("projection", "mode", cx);
            cx.simulate_input("page");
            studio.update_in(cx, |s, w, cx| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("the form of the request")
                };
                let own = form.rows.last().unwrap().active_local().unwrap();
                w.focus(&own.name.focus_handle(cx), cx);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("tab space");
            studio.update_in(cx, |studio, w, cx| {
                studio.submit(w, cx);
                assert!(
                    studio.no_open_form(),
                    "{:?}",
                    studio.picker.as_ref().map(|p| p.error)
                );
                let theme = studio.theme();
                let draft = studio.document.editable_mut().unwrap();
                let [
                    Node::Action {
                        action: Action::Catalog(step),
                        ..
                    },
                ] = draft.document().body()
                else {
                    panic!("expected a single typed HTTP table action");
                };
                let config = step.bindings().inputs.get("projection");
                let projection = Projection::from_input(config).unwrap();
                assert_eq!(
                    projection.columns[0].kind,
                    lensweft_editor::web_table::CellType::UnixDate(420)
                );
                assert_eq!(projection.pages.unwrap().max_pages, 201);
                let Some(Input::Json(config)) = config else {
                    unreachable!()
                };
                assert_eq!(config.as_value()["list"], "/list");
                assert_eq!(config.as_value()["columns"][0]["path"], "/epoch ");
                let bytes = draft.workflow_bytes();
                let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
                    lensweft_editor::workflow::decode(&bytes).unwrap()
                else {
                    panic!("saved HTTP table workflow must reopen");
                };
                let Node::Action {
                    action: Action::Catalog(step),
                    ..
                } = &reopened.editor().document().body()[0]
                else {
                    panic!("expected saved HTTP table action");
                };
                let saved = step.bindings().inputs.get("projection");
                let form = Form::new(saved, theme, locale, cx);
                assert_eq!(form.binding(locale, cx).ok().as_ref(), saved);
                assert!(!config.as_value().to_string().contains("sample only"));
                assert_eq!(step.bindings().outputs.get("table"), Some(&target_id));
                draft.undo().unwrap();
                assert!(draft.document().body().is_empty());
            });
        }
    }
}
