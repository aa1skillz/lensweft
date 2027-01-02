//! The outcome, output viewer and nested pages in the Results sheet.
use super::*;
use crate::studio::lower_panel::COMPACT_RESULTS_WIDTH;
use crate::style::Family;
use crate::ui::parts::{Button, Density, Parts, State};
use gpui::{ClickEvent, Modifiers, relative};
use run_rows::disc;

const PREVIOUS: (&str, &str) = ("Previous run", "Lần chạy trước");

const LIST: f32 = 248.;
const LIST_NARROW: f32 = 168.;
/// What an earlier run gave, while the next one is on.
const DIMMED: f32 = 0.55;
pub(in crate::studio) const ITEM: f32 = 44.;
const COMPACT_ITEM: f32 = 28.;
/// Threads from the canvas come in on the left of all that is here.
pub(in crate::studio) const INSET: f32 = 24.;
const GRID_INSET: f32 = metrics::SPACE_16;
const GRID_BORDER: f32 = 0.;
const WIDE_STEPS: f32 = 900.;

fn count(locale: Locale, total: usize, [one, many, vi]: [&'static str; 3]) -> String {
    let word = match (locale, total) {
        (Locale::En, 1) => one,
        (Locale::En, _) => many,
        (Locale::Vi, _) => vi,
    };
    format!("{} {word}", locale.quantity(total))
}

pub(in crate::studio) fn row_words(rows: usize, locale: Locale) -> String {
    count(locale, rows, ["row", "rows", "hàng"])
}

/// "First 5 of 1,284 rows", or how many there are when it shows them all.
pub(in crate::studio) fn first_rows_words(shown: usize, total: usize, locale: Locale) -> String {
    let all = row_words(total, locale);
    if shown >= total {
        return all;
    }
    let shown = locale.quantity(shown);
    match locale {
        Locale::En => format!("First {shown} of {all}"),
        Locale::Vi => format!("{shown} hàng đầu trong {all}"),
    }
}

/// How long the run took, as short as it can be said.
pub(in crate::studio) fn took_words(took: Duration, locale: Locale) -> String {
    let tenths = took.as_millis() / 100;
    let seconds = took.as_secs();
    let vi = matches!(locale, Locale::Vi);
    match seconds {
        _ if tenths == 0 && vi => "dưới 0,1 giây".into(),
        _ if tenths == 0 => "under 0.1 s".into(),
        0..10 if vi => format!("{},{} giây", tenths / 10, tenths % 10),
        0..10 => format!("{}.{} s", tenths / 10, tenths % 10),
        10..60 if vi => format!("{seconds} giây"),
        10..60 => format!("{seconds} s"),
        60..3600 => format!("{}:{:02}", seconds / 60, seconds % 60),
        _ => format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ),
    }
}

fn display_date(iso: &str, locale: Locale) -> String {
    let mut parts = iso.split('-');
    if let (Some(year), Some(month), Some(day), None) = (
        parts.next(),
        parts.next().and_then(|m| m.parse::<usize>().ok()),
        parts.next(),
        parts.next(),
    ) && let Some(label) = [
        "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .get(month)
    {
        let day = day.trim_start_matches('0');
        return match locale {
            Locale::En => format!("{day} {label} {year}"),
            Locale::Vi => format!("{day} thg {month} {year}"),
        };
    }
    iso.into()
}

/// A value as it is copied.
pub(super) fn plain_text(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::FilePath(text) | Value::FolderPath(text) => text.clone(),
        Value::Boolean(value) => value.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Date(date) => date.to_string(),
        value => run_results::structured(value).unwrap_or_default(),
    }
}

/// A value as it is read, with every invisible sign spelled out.
pub(in crate::studio) fn shown_text(value: &Value, locale: Locale) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
    match value {
        Value::Text(text) if text.is_empty() => say("An empty text", "Văn bản trống"),
        Value::Text(text) => with_dots(text, run_results::readable),
        Value::Boolean(true) => say("Yes", "Có"),
        Value::Boolean(false) => say("No", "Không"),
        Value::Json(_) | Value::Record(_) => run_results::readable_json(&plain_text(value)),
        value => run_results::readable(&plain_text(value)),
    }
}

/// Spaces at the ends are easy to miss, so they show as dots.
pub(in crate::studio) fn with_dots(text: &str, shown: impl Fn(&str) -> String) -> String {
    let inner = text.trim_matches(' ');
    let before = text.len() - text.trim_start_matches(' ').len();
    let after = text.len() - before - inner.len();
    let dots = |count| "·".repeat(count);
    format!("{}{}{}", dots(before), shown(inner), dots(after))
}

fn kind_words(value: &Value, locale: Locale) -> String {
    let (en, vi) = match value {
        Value::Table(table) => return row_words(table.rows().len(), locale),
        Value::ListText(texts) => return count(locale, texts.len(), ["text", "texts", "văn bản"]),
        Value::Text(_) => ("Text", "Văn bản"),
        Value::Boolean(_) => ("Yes or no", "Có hoặc không"),
        Value::Integer(_) => ("Number", "Số"),
        Value::Date(_) => ("Date", "Ngày"),
        Value::Json(_) => ("JSON", "JSON"),
        Value::FilePath(_) => ("File", "Tệp"),
        Value::FolderPath(_) => ("Folder", "Thư mục"),
        Value::Record(_) => ("Facts about a file", "Thông tin tệp"),
    };
    locale.label(Msg::Source(en, vi)).to_owned()
}

pub(in crate::studio) fn value_icon(value: &Value) -> Icon {
    match value {
        Value::Table(_) => Icon::Table,
        Value::Text(_) => Icon::FormatText,
        Value::FilePath(_) => Icon::File,
        Value::FolderPath(_) => Icon::Resources,
        Value::Boolean(_) => Icon::Toggle,
        Value::Integer(_) => Icon::Hash,
        Value::Date(_) => Icon::Calendar,
        Value::Json(_) => Icon::Json,
        Value::ListText(_) | Value::Record(_) => Icon::List,
    }
}

impl super::Until {
    /// Under the ending: results of a part must not look like those of all.
    fn words(&self, status: ExecutionStatus, locale: Locale) -> String {
        let title = &self.title;
        let rounds: usize = self.rounds.iter().product();
        // Without the step it went another way only when it came to its own end.
        // One that failed or was stopped can have begun the step.
        if !self.reached && status != ExecutionStatus::Succeeded {
            return match locale {
                Locale::En => format!("This run was only up to {title}"),
                Locale::Vi => format!("Lần chạy này chỉ đến {title}"),
            };
        }
        match (locale, self.reached) {
            (Locale::En, false) => {
                format!("{title} was not reached: the workflow went another way")
            }
            (Locale::Vi, false) => {
                format!("Chưa tới {title}: quy trình đã đi đường khác")
            }
            (Locale::En, true) if rounds > 1 => {
                let rounds = locale.quantity(rounds);
                format!("Only up to {title}, in the first of {rounds} rounds")
            }
            (Locale::Vi, true) if rounds > 1 => {
                let rounds = locale.quantity(rounds);
                format!("Chỉ đến {title}, ở vòng đầu trong {rounds} vòng")
            }
            (Locale::En, true) => format!("Only up to {title}"),
            (Locale::Vi, true) => format!("Chỉ đến {title}"),
        }
    }
}

impl Results {
    /// "Succeeded, 0.4 s".
    pub(in crate::studio) fn heading(&self, locale: Locale) -> String {
        let status = self.status().label(locale);
        format!("{status}, {}", took_words(self.took, locale))
    }

    pub(in crate::studio) fn view_caption(
        &self,
        plain: bool,
        locale: Locale,
        cx: &App,
    ) -> Option<String> {
        let count = row_words(self.visible_count(plain, cx)?, locale);
        let label = if let Some(diff) = self.differences().filter(|_| !plain) {
            diff.caption(locale, cx)
        } else {
            let check = self.input_check()?;
            let group = match check.group {
                2 => Msg::Source("Left out", "Đã bỏ"),
                1 => Msg::Source("Stayed", "Đã giữ"),
                _ => Msg::Source("All", "Tất cả"),
            };
            format!(
                "{}, {}",
                self.name(&self.report.tables[check.input].output),
                locale.label(group)
            )
        };
        Some(format!("{label}, {count}"))
    }

    pub(super) fn item_words(&self, item: Item, locale: Locale) -> (Icon, String, String) {
        let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
        match item {
            Item::Problem => (
                Icon::Warning,
                say("Problem", "Vấn đề"),
                match self.failed_step() {
                    Some(step) => self.summary.title(step, locale),
                    None => String::new(),
                },
            ),
            Item::Caught => (
                Icon::Warning,
                say("Errors in Try", "Lỗi trong Thử"),
                count(locale, self.report.caught.len(), ["step", "steps", "bước"]),
            ),
            Item::Output(at) => {
                let (id, value) = &self.report.outputs[at];
                let mut caption = kind_words(value, locale);
                if matches!(value, Value::Table(_))
                    && run_results::shared_table(&self.report.tables, id)
                {
                    let final_value = say("Final table", "Bảng cuối cùng");
                    caption = format!("{final_value} · {caption}");
                }
                (value_icon(value), self.name(id), caption)
            }
            Item::Previous(at) => {
                let old = self.previous.as_ref().expect("its items are listed");
                let (id, value) = &old.report.outputs[at];
                let name = old.names.get(id).cloned();
                let run = match old.part {
                    true => say("Previous run, only a part", "Lần chạy trước, chỉ một phần"),
                    false => say(PREVIOUS.0, PREVIOUS.1),
                };
                (
                    value_icon(value),
                    name.unwrap_or_else(|| id.as_str().to_owned()),
                    format!("{run}, {}", kind_words(value, locale)),
                )
            }
            Item::Rows(at) => {
                let table = &self.report.tables[at];
                let shown = { &self.report.first_rows }
                    .get(&table.node, &table.output)
                    .map_or(0, |few| few.rows.len());
                let mut words = first_rows_words(shown, table.rows, locale);
                // Two steps can write the same table. The step tells them apart.
                if run_results::shared_table(&self.report.tables, &table.output) {
                    let preview = say("Step preview", "Xem trước theo bước");
                    words = format!(
                        "{} · {preview} · {words}",
                        self.summary.title(&table.node, locale)
                    );
                }
                (Icon::Table, self.name(&table.output), words)
            }
            Item::Log => (
                Icon::Log,
                say("Log", "Nhật ký"),
                count(
                    locale,
                    self.report.log.entries.len(),
                    ["message", "messages", "thông báo"],
                ),
            ),
            Item::Answers => (
                Icon::Properties,
                say("Your answers", "Giá trị bạn nhập"),
                count(
                    locale,
                    self.sent_inputs.len(),
                    ["value", "values", "giá trị"],
                ),
            ),
        }
    }

    pub(super) fn folded_item_words(&self, locale: Locale) -> String {
        let mut counts: Vec<([&str; 3], usize)> = Vec::new();
        for &(item, _) in &self.items {
            if Some(item) == self.item {
                continue;
            }
            let (words, total) = match item {
                Item::Problem => (["problem", "problems", "vấn đề"], 1),
                Item::Caught => (
                    ["caught error", "caught errors", "lỗi đã bắt"],
                    self.report.caught.len(),
                ),
                Item::Output(at) if matches!(self.report.outputs[at].1, Value::Table(_)) => {
                    (["table", "tables", "bảng"], 1)
                }
                Item::Output(_) => (["output", "outputs", "đầu ra"], 1),
                Item::Rows(_) => (["step preview", "step previews", "bản xem trước"], 1),
                Item::Log => (
                    ["log entry", "log entries", "mục nhật ký"],
                    self.report.log.entries.len(),
                ),
                Item::Answers => (
                    ["answer", "answers", "giá trị đã nhập"],
                    self.sent_inputs.len(),
                ),
                Item::Previous(_) => (
                    ["previous result", "previous results", "kết quả lần trước"],
                    1,
                ),
            };
            if let Some((_, count)) = counts.iter_mut().find(|(kind, _)| *kind == words) {
                *count += total;
            } else {
                counts.push((words, total));
            }
        }
        counts
            .into_iter()
            .map(|(words, total)| count(locale, total, words))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

impl Results {
    /// The one thing that somebody who pressed Run wants to know.
    /// The output that the answer speaks of.
    pub(in crate::studio) fn answered(&self) -> Option<usize> {
        let table = { self.items.iter() }.find_map(|(item, _)| match item {
            Item::Output(at) if self.has_final_table => Some(*at),
            _ => None,
        });
        table.or_else(|| {
            // Where nothing ends in a table, the last value is the answer.
            { self.report.outputs.iter() }
                .rposition(|(id, _)| !run_results::shared_table(&self.report.tables, id))
        })
    }

    pub(in crate::studio) fn answer(&self, locale: Locale) -> String {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let status = self.status();
        if status == ExecutionStatus::Uncertain {
            return status.label(locale).to_owned();
        }
        if matches!(
            self.report.terminal,
            Terminal::Failed(lensweft_runtime::runtime_v1::Failure::MissingColumn)
        ) && let Some(column) = self.report.refused_column.as_ref()
        {
            let name = run_results::readable(column);
            return match locale {
                Locale::En => format!("Column {name} is missing"),
                Locale::Vi => format!("Thiếu cột {name}"),
            };
        }
        if status != ExecutionStatus::Succeeded {
            return match self.failed_words(locale) {
                Some(words) => words,
                None => status.label(locale).to_owned(),
            };
        }
        let Some(at) = self.answered() else {
            return match self.report.log.entries.len() {
                0 => self.heading(locale),
                logged => count(
                    locale,
                    logged,
                    [
                        "message in the log",
                        "messages in the log",
                        "thông báo trong nhật ký",
                    ],
                ),
            };
        };
        if let Some(found) = self.comparisons.get(&at) {
            let [left, right] = [&found.tables[0], &found.tables[1]];
            if none_matched(
                found.same + found.different,
                found.only_first,
                found.only_second,
            ) {
                return say("No row matched", "Không hàng nào khớp").to_owned();
            }
            let number = |count| locale.quantity(count);
            let mut words = Vec::new();
            if found.different > 0 {
                let different = say("different", "khác nhau");
                words.push(format!("{} {different}", number(found.different)));
            }
            for (count, table) in [(found.only_first, left), (found.only_second, right)] {
                if count > 0 {
                    let only = say("only in", "chỉ có trong");
                    words.push(format!("{} {only} {table}", number(count)));
                }
            }
            return match words.is_empty() {
                true => say("Nothing is different", "Không có gì khác nhau").to_owned(),
                false => words.join(", "),
            };
        }
        self.output_title(at, locale)
    }

    fn unmatched_filter(&self, at: usize) -> bool {
        self.check
            .as_ref()
            .is_some_and(|check| check.output == at && check.counts()[1] == 0)
    }

    pub(super) fn output_title(&self, at: usize, locale: Locale) -> String {
        let (id, value) = &self.report.outputs[at];
        let name = self.name(id);
        if private_values::is_secret(id.as_str()) || private_values::is_secret(&name) {
            return locale.label(Msg::Source("Hidden", "Đã ẩn")).into();
        }
        match value {
            Value::Table(_) if self.unmatched_filter(at) => locale
                .label(Msg::Source("No rows matched", "Không có hàng nào khớp"))
                .into(),
            Value::Table(t) => format!("{} {name}", locale.quantity(t.rows().len())),
            Value::ListText(items) => format!("{} {name}", locale.quantity(items.len())),
            Value::Integer(n) => locale.grouped(&n.to_string()),
            Value::Boolean(_) => shown_text(value, locale),
            Value::Date(d) => display_date(&d.to_string(), locale),
            _ => name,
        }
    }
}

impl Studio {
    /// What the run came to, on one line: the answer, then how it ended.
    pub(in crate::studio) fn run_outcome(
        &self,
        results: &Results,
        open: bool,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let status = results.status();
        let running = self.canvas_run_active().then(|| {
            let heading = if self.run_goes_on() {
                locale.label(Msg::Source("Running again…", "Đang chạy lại…"))
            } else {
                locale.label(Msg::Source(
                    "Run outcome unknown",
                    "Chưa rõ kết quả lượt chạy",
                ))
            };
            let mark = if self.run_progress_shows() {
                div()
                    .debug_selector(|| "run-results-spinner".into())
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Parts::new(theme, Density::Compact).spinner())
            } else {
                disc(Icon::Hourglass, theme.muted)
            };
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .child(mark)
                .child(
                    div()
                        .id("run-results-running")
                        .debug_selector(|| "run-results-running".into())
                        .role(Role::Status)
                        .aria_label(heading)
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                )
        });
        let mut heading = results.heading(locale);
        let went_on = results.went_on() && status == ExecutionStatus::Succeeded;
        if went_on {
            let (en, vi) = run_results::WENT_ON;
            heading = format!("{heading}, {}", locale.label(Msg::Source(en, vi)));
        }
        if self.in_memory.is_none() {
            results.showed_previous_status.set(results.older);
        }
        let old = if results.showed_previous_status.get() {
            // The one after it ended without a report.
            Some(locale.label(Msg::Source(PREVIOUS.0, PREVIOUS.1)))
        } else {
            (!results.pin.same_steps(self)).then(|| {
                locale.label(Msg::Source(
                    "From before your last change",
                    "Từ trước lần sửa gần nhất của bạn",
                ))
            })
        };
        let stale = old.is_some();
        let part = results
            .until
            .as_ref()
            .map(|until| until.words(status, locale));
        let old = match (part, old) {
            (Some(part), Some(old)) => Some(format!("{old} · {part}")),
            (part, old) => part.or(old.map(str::to_owned)),
        };
        let spoken = match &old {
            Some(old) => format!("{heading}. {old}"),
            None => heading.clone(),
        };
        let answer = results.answer(locale);
        let answer = if open
            && results.page == Page::Results
            && (results.input_check().is_some()
                || (!self.plain_comparison && results.differences().is_some()))
        {
            results
                .view_caption(self.plain_comparison, locale, cx)
                .unwrap_or(answer)
        } else {
            answer
        };
        let spoken = match answer == heading {
            true => spoken,
            false => format!("{answer}. {spoken}"),
        };
        // Another result than the one that answers has its own name here.
        let other = results.item.filter(|item| {
            open && results.page == Page::Results
                && matches!(item, Item::Output(_) | Item::Rows(_) | Item::Previous(_))
                && Some(*item) != results.answered().map(Item::Output)
        });
        let other = other.map(|item| results.item_words(item, locale));
        let comparison = { results.differences() }
            .filter(|_| open && results.page == Page::Results && !self.plain_comparison);
        let parts = comparison
            .filter(|_| other.is_none())
            .map(|shown| shown.title(locale, cx));
        let rule = comparison.and_then(|shown| self.differences_rule(shown, theme, cx));
        let rule = rule.map(IntoElement::into_any_element);
        let quiet = |text: String| {
            div()
                .flex_initial()
                .min_w(px(40.))
                .truncate()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let primary = open && results.page == Page::Results && self.last_width >= 900;
        let selected = match results.item {
            Some(Item::Output(at))
                if primary
                    && !results.comparisons.contains_key(&at)
                    && results.status() == ExecutionStatus::Succeeded =>
            {
                Some(at)
            }
            _ => None,
        };
        let scalar = selected.filter(|at| {
            matches!(
                results.report.outputs[*at].1,
                Value::Integer(_) | Value::Boolean(_) | Value::Date(_)
            )
        });
        let words = |text: String| {
            div()
                .when(primary, |title| {
                    title
                        .text_size(px(if scalar.is_some() {
                            28.
                        } else if self.last_width < 1366 {
                            17.
                        } else {
                            20.
                        }))
                        .line_height(px(32.))
                })
                .debug_selector(|| "run-answer".into())
                .flex_initial()
                .when(
                    primary && width >= 540. && text.chars().count() <= 20,
                    |title| title.flex_none(),
                )
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let answers = match (parts, other, selected) {
            (None, _, Some(at)) => {
                let mut answer = vec![words(results.output_title(at, locale)).into_any_element()];
                if let Some(at) = scalar {
                    answer.push(
                        quiet(results.name(&results.report.outputs[at].0)).into_any_element(),
                    );
                }
                answer
            }
            (Some(title), _, _) => vec![words(title).into_any_element()]
                .into_iter()
                .chain(rule)
                .collect(),
            (None, Some((_, name, _)), _)
                if let Some(check) = &results.check
                    && results.item == Some(Item::Rows(check.input)) =>
            {
                let rows = row_words(
                    results
                        .visible_count(self.plain_comparison, cx)
                        .unwrap_or_default(),
                    locale,
                );
                let title = match (locale, check.group) {
                    (Locale::En, 2) => format!("{rows} left out"),
                    (Locale::En, 1) => format!("{rows} stayed"),
                    (Locale::Vi, 2) => format!("Đã bỏ {rows}"),
                    (Locale::Vi, 1) => format!("Đã giữ {rows}"),
                    _ => rows,
                };
                vec![
                    words(title).into_any_element(),
                    crate::ui::form_controls::field::result_tag(theme, name.into())
                        .into_any_element(),
                ]
            }
            (None, Some((_, name, caption)), _) => {
                let name = [words(name), quiet(caption)].map(IntoElement::into_any_element);
                name.into_iter().chain(rule).collect()
            }
            (None, None, _) => vec![words(answer).into_any_element()],
        };
        let body_value = selected.is_some_and(|at| {
            matches!(
                results.report.outputs[at].1,
                Value::Text(_) | Value::Integer(_) | Value::Boolean(_) | Value::Date(_)
            )
        });
        let source = results
            .shown_step()
            .filter(|_| {
                primary && !body_value && !stale && self.in_memory.is_none() && comparison.is_none()
            })
            .filter(|step| self.step_is_there(step))
            .map(|step| {
                let title = results.summary.title(step, locale);
                let step = step.clone();
                let handle = results.focus.source.clone();
                let identity = results.identity;
                let family = match results.item {
                    Some(Item::Rows(_)) => Family::Table,
                    Some(Item::Output(i)) => match results.report.outputs[i].1 {
                        Value::Table(_) | Value::Date(_) => Family::Table,
                        Value::Boolean(_) => Family::Logic,
                        Value::Integer(_) => Family::Number,
                        _ => Family::Text,
                    },
                    _ => Family::Neutral,
                };
                let tone = theme.tone(family);
                let compact = width < 640.
                    || (width < 710. && (scalar.is_some() || title.chars().count() > 14));
                let icon =
                    selected.map_or(Icon::Table, |i| value_icon(&results.report.outputs[i].1));
                let button = div()
                    .id("result-source")
                    .role(Role::Button)
                    .aria_label(title.clone())
                    .cursor_pointer()
                    .when(compact, |button| {
                        button
                            .flex_none()
                            .p_1()
                            .rounded(px(metrics::CHIP_RADIUS))
                            .bg(rgb(tone.fill))
                            .tooltip(rail::status_tip(theme, &title))
                            .child(icon.glyph(tone.ink))
                    })
                    .when(!compact, |button| {
                        button.child(crate::ui::form_controls::field::result_tag(
                            Theme {
                                selection: tone.fill,
                                accent: tone.ink,
                                ..theme
                            },
                            title.into(),
                        ))
                    })
                    .debug_selector(|| "result-source".into())
                    .max_w(px(180.))
                    .track_focus(&handle);
                in_memory_run::pressed(button, cx, move |s, w, c| {
                    if s.in_memory.is_none()
                        && s.results.as_ref().is_some_and(|r| {
                            r.identity == identity
                                && r.pin.same_steps(s)
                                && r.shown_step() == Some(&step)
                        })
                    {
                        s.show_run_step(&step, w, c);
                    }
                })
            });
        let check = results
            .check
            .as_ref()
            .filter(|check| {
                primary
                    && results.item == Some(Item::Rows(check.input))
                    && !self.last_run_is_old()
                    && self.last_width >= 1000
            })
            .map(|check| {
                let identity = results.identity;
                let output = results.name(&results.report.outputs[check.output].0);
                let back = Parts::new(theme, Density::Compact).button(
                    "return-output",
                    Button::Quiet,
                    match locale {
                        Locale::En => format!("Back to {output}"),
                        Locale::Vi => format!("Về {output}"),
                    },
                    None,
                );
                div()
                    .flex()
                    .items_center()
                    .child(in_memory_run::pressed(back, cx, move |s, w, c| {
                        s.choose_check(3, identity, w, c)
                    }))
                    .into_any_element()
            });
        let finished = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .when(
                !open || status != ExecutionStatus::Succeeded || went_on,
                |row| {
                    row.child(
                        div()
                            .id("run-results-mark")
                            .flex_none()
                            .tooltip(rail::status_tip(theme, &spoken))
                            .child(if went_on {
                                Icon::Warning.glyph(theme.warning)
                            } else {
                                status.icon().glyph(status.tone(theme))
                            }),
                    )
                },
            )
            .child(
                div()
                    .id("run-results-status")
                    .debug_selector(|| "run-results-status".into())
                    .role(Role::Status)
                    .aria_label(spoken)
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .when(!body_value, |row| row.children(answers))
                    .children(source)
                    .children(check)
                    .child(div().flex_1())
                    .children(
                        (primary
                            && self.in_memory.is_none()
                            && (results.input_check().is_some()
                                || results
                                    .open_table()
                                    .is_some_and(|at| !results.unmatched_filter(at)))
                            && (!results.too_large_to_copy
                                || results.projected(self.plain_comparison, cx)))
                        .then(|| {
                            let identity = results.identity;
                            let item = results.item;
                            let copy = locale.label(Msg::Source("Copy", "Sao chép"));
                            let parts = Parts::new(theme, Density::Compact);
                            let button = parts
                                .action("copy-result", Button::Icon, copy)
                                .tooltip(rail::status_tip(theme, copy))
                                .child(Icon::ClipboardWrite.glyph(theme.muted));
                            in_memory_run::pressed(
                                button.px_1().debug_selector(|| "copy-result".into()),
                                cx,
                                move |s, _, c| {
                                    if s.in_memory.is_none()
                                        && let Some(r) = s.results.as_ref().filter(|r| {
                                            r.identity == identity
                                                && r.item == item
                                                && r.page == Page::Results
                                        })
                                        && let Some(view) = r.snapshot(s.plain_comparison, c)
                                    {
                                        s.copy_visible(view, r.export_source(), c);
                                    }
                                },
                            )
                        }),
                    )
                    .children(old.map(|old| {
                        quiet(old)
                            .id("run-results-old")
                            .debug_selector(|| "run-results-old".into())
                            .when(stale, |warning| {
                                warning
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.warning))
                            })
                    }))
                    .children(
                        self.export_note(results, theme)
                            .filter(|_| open && self.workbench.drawer.is_some()),
                    ),
            );
        running.unwrap_or(finished)
    }

    pub(in crate::studio) fn result_tabs(
        &self,
        results: &Results,
        show_time: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let labels = [
            lower_panel::RESULTS,
            Msg::Source("Activity", "Hoạt động"),
            Msg::Source("Earlier", "Trước đây"),
        ];
        let pages = [Page::Results, Page::Steps, Page::Earlier];
        let count = if self.has_run_list() { 3 } else { 2 };
        let tabs = div()
            .id("result-pages")
            .role(Role::TabList)
            .aria_label(locale.label(lower_panel::RESULTS))
            .flex()
            .items_center()
            .gap_2()
            .children(pages.into_iter().zip(labels).take(count).enumerate().map(
                |(at, (page, label))| {
                    let active = page == results.page;
                    let words = locale.label(label);
                    let tab = div()
                        .id(("result-page", at))
                        .debug_selector(move || format!("result-page-{at}"))
                        .role(Role::Tab)
                        .aria_selected(active)
                        .aria_label(words)
                        .track_focus(&results.focus.pages[at])
                        .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, c| {
                            if e.keystroke.modifiers != Modifiers::default() {
                                return;
                            }
                            let next = match e.keystroke.key.as_str() {
                                "left" => (at + count - 1) % count,
                                "right" => (at + 1) % count,
                                _ => return,
                            };
                            c.stop_propagation();
                            s.choose_results_page(pages[next], w, c);
                        }))
                        .cursor_pointer()
                        .rounded(px(crate::style::metrics::CHIP_RADIUS))
                        .px_1()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .focus_visible(move |d| theme.focus_ring(d))
                        .text_color(rgb(if active { theme.ink } else { theme.muted }))
                        .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(words);
                    in_memory_run::pressed(tab, cx, move |s, w, c| {
                        s.choose_results_page(page, w, c)
                    })
                },
            ));
        let check_input = results
            .check
            .as_ref()
            .filter(|check| {
                results.page == Page::Results
                    && results.item == Some(Item::Output(check.output))
                    && !self.last_run_is_old()
                    && self.last_width >= 1000
            })
            .map(|check| {
                let counts = check.counts();
                let identity = results.identity;

                let label = match locale {
                    Locale::En => format!("{} left out", locale.quantity(counts[2])),
                    Locale::Vi => format!("Đã bỏ {} hàng", locale.quantity(counts[2])),
                };
                in_memory_run::pressed(
                    Parts::new(theme, Density::Compact)
                        .button("result-check", Button::Quiet, label, None)
                        .debug_selector(|| "result-check".into()),
                    cx,
                    move |s, w, c| s.choose_check(2, identity, w, c),
                )
            });
        let filters = results
            .check
            .as_ref()
            .filter(|check| {
                results.page == Page::Results
                    && results.item == Some(Item::Rows(check.input))
                    && self.last_width >= 1000
                    && !self.last_run_is_old()
            })
            .map(|check| {
                let identity = results.identity;
                let counts = check.counts();
                let words = match locale {
                    Locale::En => ["All", "Stayed", "Left out"],
                    Locale::Vi => ["Tất cả", "Giữ", "Bỏ"],
                };
                use crate::ui::form_controls::field::{segment, segment_track};
                segment_track(theme, div().flex().items_center()).children(
                    words
                        .into_iter()
                        .zip(counts)
                        .enumerate()
                        .map(|(i, (word, n))| {
                            let label = format!("{word} {n}");
                            let button = div()
                                .id(("filter-choice", i))
                                .role(Role::Button)
                                .aria_label(label.clone())
                                .cursor_pointer()
                                .px_2()
                                .flex()
                                .items_center()
                                .child(label);
                            in_memory_run::pressed(
                                segment(button, theme, i == check.group),
                                cx,
                                move |s, w, c| s.choose_check(i, identity, w, c),
                            )
                        }),
                )
            });
        div()
            .debug_selector(|| "result-pages".into())
            .flex()
            .flex_initial()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(tabs)
            .children(check_input)
            .children(filters)
            .when(show_time, |row| {
                row.child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(took_words(results.took, locale)),
                )
            })
    }

    pub(in crate::studio) fn results_body(
        &self,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let page = div()
            .id("results-sheet")
            .debug_selector(|| "results-sheet".into())
            .role(Role::Group)
            .aria_label(say("Results of the run", "Kết quả lượt chạy"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden();
        let Some(results) = &self.results else {
            if self.has_run_list() {
                return page.child(self.run_list_view(width, theme, cx));
            }
            return page;
        };
        let page = page.when(results.unsaved, |page| {
            let words = locale.label(python_run::UNSAVED);
            page.child(
                div()
                    .id("results-unsaved")
                    .role(Role::Status)
                    .aria_label(words)
                    .flex_none()
                    .px_3()
                    .whitespace_normal()
                    .text_color(rgb(theme.warning))
                    .child(words),
            )
        });
        let page = page.when(
            results.page != Page::Earlier
                && results.status() != ExecutionStatus::Succeeded
                && !self.canvas_run_active(),
            |page| {
                page.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .pl(px(INSET))
                        .h(px(36.))
                        .child(self.run_outcome(results, true, width, theme, cx)),
                )
            },
        );
        let body = match results.page {
            Page::Steps => self.run_steps(results, width, theme, cx).into_any_element(),
            Page::Earlier => self.run_list_view(width, theme, cx),
            // One result needs no list. The flowchart is there to look at the rest.
            Page::Results => self
                .results_and_viewer(results, width, theme, cx)
                .into_any_element(),
        };
        page.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .when(self.canvas_run_active(), |body| body.opacity(DIMMED))
                .child(body),
        )
    }

    fn results_and_viewer(
        &self,
        results: &Results,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let list_open = results.shows_item_list();
        let side_width = if width >= WIDE_STEPS {
            LIST
        } else {
            LIST_NARROW
        };
        let beside = width - side_width;
        let pairs = results.differences().filter(|_| !self.plain_comparison);
        let grid_fits = |room: f32| {
            let width = match pairs {
                Some(pairs) => pairs.width(cx),
                None => results
                    .rows
                    .as_ref()
                    .map_or(0., |rows| rows.result_width(cx)),
            };
            width <= room - INSET - GRID_INSET - 2. * GRID_BORDER
        };
        let stacked = list_open && (width < 420. || !grid_fits(beside));
        let room = if list_open && !stacked { beside } else { width };
        let short_grid = results.open_table().and_then(|at| {
            let Value::Table(table) = &results.report.outputs[at].1 else {
                return None;
            };
            let count = table.rows().len();
            // Include the header and room for the grid's note about visible spaces.
            if pairs.is_some() {
                return None;
            }
            (self.last_height >= 720 && count <= 5 && grid_fits(room))
                .then(|| px((count + 1) as f32 * metrics::ROW_COMPACT + 24.))
        });
        let viewer = match results.item {
            Some(item) => self.result_viewer(results, item, room, short_grid, theme, cx),
            // A workflow stop retains its events but no output payloads.
            // Name the last completed step without inventing a returned value.
            None if results.report.terminal == Terminal::WorkflowStopped
                && let Some(event) = results
                    .report
                    .events
                    .iter()
                    .rev()
                    .skip(1)
                    .find(|event| event.phase == Phase::Completed) =>
            {
                let title = results.summary.title(&event.node, locale);
                let words = match locale {
                    Locale::En => format!("Completed before stopping: {title}"),
                    Locale::Vi => format!("Đã hoàn tất trước khi dừng: {title}"),
                };
                div()
                    .id("results-before-stop")
                    .role(Role::Status)
                    .aria_label(words.clone())
                    .p_4()
                    .child(words)
            }
            None => div()
                .id("results-nothing")
                .debug_selector(|| "results-nothing".into())
                .role(Role::Status)
                .p_4()
                .text_color(rgb(theme.muted))
                .child(match results.report.terminal {
                    Terminal::Succeeded if !results.stopped => say(
                        "This workflow gives no result.",
                        "Quy trình này không đưa ra kết quả nào.",
                    ),
                    _ => say(
                        "No results are available for this run.",
                        "Lượt chạy này không có kết quả.",
                    ),
                }),
        };
        let list = list_open.then(|| {
            let list_width = if stacked { width } else { side_width };
            if (results.scroll[0].bounds().size.width - px(list_width)).abs() > px(1.) {
                results.show_item();
            }
            self.results_list(results, list_width, stacked, theme, cx)
        });
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(stacked, |body| body.flex_col());
        let viewer = viewer
            .when(short_grid.is_none(), |viewer| viewer.flex_1())
            .min_w_0()
            .min_h_0()
            .when(stacked || !list_open, |viewer| viewer.w_full());
        let body = body.children(list).child(viewer);
        let log = &results.report.log.entries;
        if results.report.terminal == Terminal::Succeeded && !results.stopped
            || log.is_empty()
            || results.items.len() == 1
        {
            return body;
        }
        let label = count(
            locale,
            log.len(),
            ["log entry", "log entries", "mục nhật ký"],
        );
        let button = Parts::new(theme, Density::Compact)
            .button("results-open-log", Button::Quiet, label, Some(Icon::Log))
            .debug_selector(|| "results-open-log".into())
            .track_focus(&results.focus.log);
        let button = in_memory_run::pressed(button, cx, |s, w, c| {
            s.choose_result_item(Item::Log, w, c);
            if let Some(results) = &s.results {
                w.focus(&results.focus.reading, c);
            }
        });
        // What went wrong is a sentence at the left: the log stands beside it.
        let beside = results.item == Some(Item::Problem) && !list_open && width >= 480.;
        div()
            .flex()
            .when(!beside, |body| body.flex_col())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .when(beside, |log| log.items_end())
                    .child(button),
            )
    }

    fn results_list(
        &self,
        results: &Results,
        width: f32,
        stacked: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let compact = stacked
            && (width < COMPACT_RESULTS_WIDTH || self.last_height < crate::workbench::m::SHORT_H);
        let order: Rc<[_]> = results.items.iter().map(|(item, _)| *item).collect();
        let step = |(item, _): &(Item, FocusHandle)| matches!(item, Item::Rows(_));
        let first_step = results.items.iter().position(step);
        let rows = results.items.iter().enumerate().map(|(at, (item, focus))| {
            let item = *item;
            let on = results.item == Some(item);
            let (icon, name, caption) = results.item_words(item, locale);
            let narrow_output =
                compact && matches!(item, Item::Output(_) | Item::Previous(_) | Item::Rows(_));
            let tone = match item {
                Item::Problem => results.status().tone(theme),
                Item::Caught => theme.warning,
                _ if icon == Icon::Table => theme.tone(Family::Table).ink,
                _ => theme.muted,
            };
            let selector: SharedString = match item {
                Item::Problem => "result-problem".into(),
                Item::Caught => "result-caught".into(),
                Item::Output(at) => {
                    let id = results.report.outputs[at].0.as_str();
                    format!("run-results-output-{id}").into()
                }
                Item::Rows(at) => {
                    let tables = &results.report.tables;
                    let node = &tables[at].node;
                    let first = tables.iter().position(|table| table.node == *node) == Some(at);
                    let node = node.as_str();
                    if first {
                        format!("run-step-rows-{node}").into()
                    } else {
                        format!("run-step-rows-{node}-{}", tables[at].output.as_str()).into()
                    }
                }
                Item::Previous(at) => {
                    let old = results.previous.as_ref().expect("its items are listed");
                    format!("result-previous-{}", old.report.outputs[at].0.as_str()).into()
                }
                Item::Log => "result-log".into(),
                Item::Answers => "result-answers".into(),
            };
            let order = order.clone();
            let row = button_base(theme, selector.clone())
                .debug_selector(move || selector.to_string())
                .role(Role::ListItem)
                .aria_label(
                    if on
                        && let Some(view) = results.view_caption(self.plain_comparison, locale, cx)
                    {
                        view
                    } else {
                        format!("{name}, {caption}")
                    },
                )
                .aria_selected(on)
                .when(narrow_output, |row| {
                    row.tooltip(rail::status_tip(theme, &name))
                })
                .key_context("ActivateChoice")
                // One stop for Tab. The arrows walk the list.
                .track_focus(&focus.clone().tab_stop(on))
                .hover(move |row| row.bg(rgb(if on { theme.selection } else { theme.hover })))
                .when(on, |row| row.bg(rgb(theme.selection)))
                .when(on, |row| {
                    let scroll = results.scroll[0].clone();
                    let previous_size = scroll.bounds().size;
                    let focus = focus.clone();
                    row.child(
                        canvas(
                            move |_, window, _| {
                                // The list has its new bounds before its rows prepaint.
                                if scroll.bounds().size != previous_size && focus.is_focused(window)
                                {
                                    scroll.scroll_to_item(at);
                                    window.on_next_frame(|w, _| w.refresh());
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_0(),
                    )
                })
                .h_auto()
                .min_h(px(if compact { COMPACT_ITEM } else { ITEM }))
                .w_full()
                .flex_none()
                .px_2()
                .py_1()
                .gap(px(10.))
                .child(icon.glyph(tone).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .when_else(
                                    narrow_output,
                                    |name| name.w_full().truncate(),
                                    |name| {
                                        let lines = if compact { 1 } else { 2 };
                                        name.whitespace_normal().line_clamp(lines)
                                    },
                                )
                                .when(on, |name| name.font_weight(FontWeight::SEMIBOLD))
                                .child(name),
                        )
                        .when(!compact, |words| {
                            words.child(
                                div()
                                    .whitespace_normal()
                                    .line_clamp(2)
                                    .text_size(px(metrics::CAPTION))
                                    .line_height(px(metrics::CAPTION_LINE))
                                    .text_color(rgb(theme.muted))
                                    .child(caption),
                            )
                        }),
                )
                .on_action(
                    cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.choose_result_item(item, w, c)
                    }),
                )
                .on_click(
                    cx.listener(move |s, _: &ClickEvent, w, c| s.choose_result_item(item, w, c)),
                )
                .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                    let next = match event.keystroke.key.as_str() {
                        _ if event.keystroke.modifiers != Modifiers::default() => return,
                        "up" => at.checked_sub(1),
                        "down" => Some(at + 1),
                        _ => return,
                    };
                    if let Some(next) = next.and_then(|next| order.get(next)) {
                        s.choose_result_item(*next, w, c);
                    }
                    c.stop_propagation();
                }));
            if first_step != Some(at) {
                return row.into_any_element();
            }
            // One child for each item, as the list scrolls to them by number.
            let caption = locale.label(Msg::Source("From the steps", "Từ các bước"));
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(
                    div()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .text_size(px(metrics::CAPTION))
                        .line_height(px(metrics::CAPTION_LINE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.muted))
                        .child(caption),
                )
                .child(row)
                .into_any_element()
        });
        div()
            .id("results-list")
            .debug_selector(|| "results-list".into())
            .role(Role::List)
            .aria_label(locale.label(Msg::Source("What the run gave", "Lượt chạy đưa ra")))
            .flex()
            .flex_col()
            .flex_none()
            .map(|list| {
                if results.folds() && stacked {
                    list.w_full().min_h_0().max_h(relative(0.32))
                } else if stacked {
                    list.w_full().min_h_0().border_b_1().when_else(
                        compact,
                        |list| list.max_h(px(COMPACT_ITEM + 2. * metrics::SPACE_4 + 1.)),
                        |list| list.max_h(relative(0.42)),
                    )
                } else {
                    list.w(px(width)).h_full().border_r_1()
                }
            })
            .overflow_y_scroll()
            .track_scroll(&results.scroll[0])
            .bg(rgb(theme.panel))
            .when_else(compact, |list| list.p_1(), |list| list.p_2())
            .gap(px(2.))
            .border_color(rgb(theme.border))
            .children(rows)
    }

    /// What is chosen in the list, with what can be done with it.
    fn result_viewer(
        &self,
        results: &Results,
        item: Item,
        room: f32,
        short_grid: Option<Pixels>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let (_, name, caption) = results.item_words(item, locale);
        let pairs = results.differences().filter(|_| !self.plain_comparison);
        let caption = match results.open_table().map(|at| &results.report.outputs[at].1) {
            _ if let Some(view) = results.view_caption(self.plain_comparison, locale, cx) => view,
            Some(Value::Table(table)) => {
                let columns = ["column", "columns", "cột"];
                format!(
                    "{caption}, {}",
                    count(locale, table.columns().len(), columns)
                )
            }
            _ => caption,
        };
        let name = if results.input_check().is_some() || pairs.is_some() {
            caption.clone()
        } else {
            name
        };
        let empty = matches!(item,Item::Output(at) if results.unmatched_filter(at))
            && self.last_width >= 1000
            && !self.last_run_is_old();
        let body = match item {
            _ if empty => self.reading(results, theme).into_any_element(),
            Item::Problem => self.problem_body(results, theme, cx).into_any_element(),
            Item::Caught => self.caught_body(results, theme, cx).into_any_element(),
            Item::Output(_) | Item::Previous(_) | Item::Rows(_) => match &results.rows {
                Some(rows) => div()
                    .capture_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, c| {
                        let key = &e.keystroke;
                        if key.key == "c"
                            && key.modifiers
                                == (Modifiers {
                                    control: true,
                                    ..Default::default()
                                })
                            && s.results
                                .as_ref()
                                .and_then(|r| r.rows.as_ref())
                                .is_some_and(|rows| rows.focus_handle(c).is_focused(w))
                            && s.copy_result_range(c)
                        {
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }))
                    .debug_selector(|| "result-rows".into())
                    .map(|grid| match short_grid {
                        Some(height) => grid.h(height),
                        None => grid.flex_1(),
                    })
                    .overflow_hidden()
                    .min_h_0()
                    .min_w_0()
                    .ml(px(INSET))
                    .mr(px(GRID_INSET))
                    .mb_3()
                    .map(|grid| match pairs {
                        Some(pairs) => {
                            let grid = grid.child(pairs.view(&name, theme, cx));
                            pairs.with_chosen(grid, room - INSET - GRID_INSET, theme, cx)
                        }
                        None => grid
                            .child(rows.result_view(
                                &name,
                                room - INSET - GRID_INSET - 2. * GRID_BORDER,
                                cx,
                            ))
                            .into_any_element(),
                    }),
                None => {
                    let held = results.held();
                    let hidden = locale.label(Msg::Source("Hidden", "Đã ẩn"));
                    let private = held.as_ref().is_some_and(|(report, at)| {
                        let id = &report.outputs[*at].0;
                        let names = match item {
                            Item::Previous(_) => results.previous.as_ref().map(|old| &old.names),
                            _ => Some(&results.names),
                        };
                        private_values::is_secret(id.as_str())
                            || names
                                .and_then(|names| names.get(id))
                                .is_some_and(|name| private_values::is_secret(name))
                    });
                    let preview = |text: &str| preview_text(text, locale);
                    let text = if private {
                        hidden.to_owned()
                    } else {
                        preview(&results.text)
                    };
                    let value = held.as_ref().map(|(report, at)| &report.outputs[*at].1);
                    let main = self.last_width >= 900
                        && results.status() == ExecutionStatus::Succeeded
                        && matches!(item, Item::Output(_))
                        && matches!(
                            value,
                            Some(
                                Value::Text(_)
                                    | Value::Integer(_)
                                    | Value::Date(_)
                                    | Value::Boolean(_)
                            )
                        );
                    let source = results
                        .shown_step()
                        .filter(|step| {
                            main && !self.last_run_is_old()
                                && self.in_memory.is_none()
                                && self.step_is_there(step)
                        })
                        .map(|step| {
                            let step = step.clone();
                            let title = results.summary.title(&step, locale);
                            let identity = results.identity;
                            let words = match locale {
                                Locale::En => format!("From {title}"),
                                Locale::Vi => format!("Từ {title}"),
                            };
                            let button = div()
                                .id("result-source")
                                .debug_selector(|| "result-source".into())
                                .role(Role::Button)
                                .aria_label(words.clone())
                                .track_focus(&results.focus.source)
                                .focus_visible(move |d| theme.focus_ring(d))
                                .cursor_pointer()
                                .text_color(rgb(theme.muted))
                                .text_size(px(metrics::CAPTION))
                                .child(words);
                            in_memory_run::pressed(button, cx, move |s, w, c| {
                                if s.in_memory.is_none()
                                    && s.results.as_ref().is_some_and(|r| {
                                        r.identity == identity
                                            && r.pin.same_steps(s)
                                            && r.shown_step() == Some(&step)
                                    })
                                {
                                    s.show_run_step(&step, w, c);
                                }
                            })
                        });
                    let content = div()
                        .id("result-value")
                        .debug_selector(|| "result-value".into())
                        .flex_none()
                        .role(Role::Label)
                        .aria_label(text.clone())
                        .whitespace_normal();
                    let content = match value {
                        _ if private => content.child(text),
                        _ if main => {
                            let Item::Output(at) = item else {
                                unreachable!()
                            };
                            let words = if matches!(value, Some(Value::Text(_))) {
                                text
                            } else {
                                results.output_title(at, locale)
                            };
                            content.flex().flex_col().items_start().child(
                                div()
                                    .max_w_full()
                                    .debug_selector(|| "run-answer".into())
                                    .text_size(px(22.))
                                    .line_height(px(30.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(words),
                            )
                        }
                        Some(Value::Record(fields)) => {
                            content.children(fields.iter().map(|(key, value)| {
                                div()
                                    .flex()
                                    .min_h(px(30.))
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(150.))
                                            .flex_none()
                                            .text_color(rgb(theme.muted))
                                            .child((*key).to_string()),
                                    )
                                    .child(div().flex_1().min_w_0().child(
                                        if private_values::is_secret(key) {
                                            hidden.to_owned()
                                        } else {
                                            preview(&shown_text(value, locale))
                                        },
                                    ))
                            }))
                        }
                        Some(Value::ListText(items)) => {
                            content.children(items.iter().enumerate().map(|(at, item)| {
                                div()
                                    .flex()
                                    .min_h(px(30.))
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(36.))
                                            .text_right()
                                            .text_color(rgb(theme.muted))
                                            .child(locale.quantity(at + 1)),
                                    )
                                    .child(run_results::readable(&preview(item)))
                            }))
                        }
                        _ => content.child(text),
                    };
                    self.reading(results, theme)
                        .when(room < COMPACT_RESULTS_WIDTH, |reading| {
                            reading.px_2().py_1()
                        })
                        .child(content)
                        .children(source)
                        .into_any_element()
                }
            },
            Item::Log => self
                .reading(results, theme)
                .children(self.log_rows(results, None, theme))
                .into_any_element(),
            Item::Answers => self
                .reading(results, theme)
                .child(run_results::render_sent_inputs(
                    &results.sent_inputs,
                    true,
                    locale,
                    theme,
                ))
                .into_any_element(),
        };
        let web_cells = match item {
            Item::Rows(at) => results.report.tables.get(at),
            Item::Output(at) => results
                .report
                .outputs
                .get(at)
                .and_then(|(id, _)| current_table(&results.report, id)),
            _ => None,
        }
        .filter(|table| {
            results.report.events.iter().any(|event| {
                event.node == table.node
                    && matches!(
                        event.phase,
                        lensweft_runtime::runtime_v1::Phase::WebPage { .. }
                    )
            })
        })
        .and_then(|table| {
            results
                .report
                .cells
                .iter()
                .find(|cells| cells.node == table.node)
        })
        .and_then(|cells| {
            let missing: u64 = cells.keys.iter().map(|column| column.empty).sum();
            let bad: u64 = cells.keys.iter().map(|column| column.unfit).sum();
            (missing != 0 || bad != 0).then(|| match locale {
                Locale::En => format!("Missing cells: {missing} · Invalid cells: {bad}"),
                Locale::Vi => format!("Ô thiếu: {missing} · Ô không hợp lệ: {bad}"),
            })
        });
        let compared = pairs.map(|pairs| {
            let notice = self.differences_notice(pairs, theme, cx);
            let filters = self.differences_answer(pairs, theme, cx);
            div()
                .flex_none()
                .ml(px(INSET))
                .mr(px(GRID_INSET))
                .pb(px(6.))
                .children(notice)
                .flex()
                .items_center()
                .overflow_hidden()
                .children(filters)
        });
        div()
            .id("result-viewer")
            .debug_selector(|| "result-viewer".into())
            .role(Role::Group)
            .aria_label(if name == caption {
                name
            } else {
                format!("{name}, {caption}")
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(compared)
            .children(
                web_cells.map(|words| Parts::new(theme, Density::Compact).caption(words).px_4()),
            )
            .child(body)
    }

    /// The key of the whole table works from the line of the results too, where
    /// its button stands.
    pub(in crate::studio) fn full_view_key(
        &self,
        sheet: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let results = { self.results.as_ref() }.filter(|one| one.page == Page::Results);
        let table = results.and_then(|results| results.table_source(results.item?));
        match table {
            Some(_) => sheet
                .key_context("ResultTable")
                .on_action(cx.listener(|s, _: &OpenFullTable, w, cx| s.open_results_table(w, cx))),
            None => sheet,
        }
    }

    /// The whole table on the whole screen.
    pub(in crate::studio) fn full_view_button(
        &self,
        results: &Results,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let item = results.item.filter(|_| results.page == Page::Results)?;
        if matches!(item,Item::Output(at) if results.unmatched_filter(at))
            && self.last_width >= 1000
            && !self.last_run_is_old()
        {
            return None;
        }
        results
            .table_source(item)
            .filter(|_| self.in_memory.is_none())?;
        let label = self.locale.label(match item {
            Item::Rows(_) => Msg::Source("Open step preview", "Mở xem trước bước"),
            _ => Msg::TableViewOpen,
        });
        let button = table_view::toolbar_button(
            Parts::new(theme, Density::Compact),
            "result-open-full-view",
            label,
            Icon::Enlarge,
            Some("Ctrl+Enter"),
            theme,
        )
        .track_focus(&results.focus.full_table);
        Some(in_memory_run::pressed(button, cx, Self::open_results_table))
    }

    /// What became of the last save or copy. The message over the canvas says
    /// it, and only where that one has no place it stands beside the answer.
    pub(in crate::studio) fn export_note(
        &self,
        results: &Results,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        let (text, error) = self.result_export.feedback_for(results.export_source()?)?;
        Some(
            div()
                .id("run-export-status")
                .debug_selector(|| "run-export-status".into())
                .role(Role::Status)
                .aria_label(text.clone())
                .min_w(px(40.))
                .flex_initial()
                .truncate()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(if error { theme.danger } else { theme.muted }))
                .tooltip(rail::status_tip(theme, &text))
                .child(text),
        )
    }

    pub(in crate::studio) fn result_csv_button(
        &self,
        results: &Results,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let running = self.in_memory.is_some();
        let saving = self.result_export.active.is_some();
        let parts = Parts::new(theme, Density::Compact);
        if running {
            return parts
                .state(State::Disabled(say(
                    "Wait for the new results",
                    "Chờ kết quả mới",
                )))
                .button(
                    "run-export-save",
                    Button::Secondary,
                    say("Save as CSV…", "Lưu thành CSV…"),
                    Some(Icon::Save),
                )
                .debug_selector(|| "run-export-save".into())
                .flex_none();
        }
        let (id, words) = if saving {
            (
                "run-export-cancel",
                self.locale.label(self.result_export.cancel_label()),
            )
        } else {
            ("run-export-save", say("Save as CSV…", "Lưu thành CSV…"))
        };
        let act = move |s: &mut Self, w: &mut Window, c: &mut Context<Self>| {
            if saving {
                s.cancel_result_save(c);
            } else {
                s.save_open_result(w, c);
            }
        };
        parts
            .button(
                id,
                // Run is the one strong button of the window.
                Button::Secondary,
                words,
                Some(if saving { Icon::Close } else { Icon::Save }),
            )
            .debug_selector(move || id.into())
            .flex_none()
            .key_context("ActivateChoice")
            .track_focus(&results.focus.save)
            .when(!running && !saving, |save| {
                save.tooltip(rail::status_tip(
                    theme,
                    say(
                        "Save the rows and columns shown here, in this order. Spreadsheet apps may run formula-like values.",
                        "Lưu các hàng và cột đang hiện, theo thứ tự này. Ứng dụng bảng tính có thể chạy giá trị giống công thức.",
                    ),
                ))
            })
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| act(s, w, c)))
            .on_click(cx.listener(move |s, _, w, c| act(s, w, c)))
    }

    /// Room for words that can be longer than the window. It takes the keyboard
    /// for the keys that scroll.
    fn reading(&self, results: &Results, theme: Theme) -> Stateful<Div> {
        let reading = results.focus.reading.clone();
        let scroll = results.scroll[1].clone();
        div()
            .id("result-reading")
            .debug_selector(|| "result-reading".into())
            .track_focus(&reading)
            .focus_visible(move |area| area.border_l_2().border_color(rgb(theme.accent)))
            .aria_keyshortcuts("PageUp PageDown Home End")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .m_1()
            .ml(px(INSET - metrics::SPACE_12))
            .rounded(px(metrics::CONTROL_RADIUS))
            .gap_3()
            .px_3()
            .py_2()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .on_key_down(move |event, w, c| {
                if reading.is_focused(w)
                    && event.keystroke.modifiers == Modifiers::default()
                    && run_results::scroll_reading(&scroll, &event.keystroke.key, w)
                {
                    c.stop_propagation();
                }
            })
    }

    /// Why the run did not come to its end, where, and what to do about it.
    fn problem_body(&self, results: &Results, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let report = &results.report;
        let line = |id: &'static str, text: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Status)
                .aria_label(text.clone())
                .whitespace_normal()
                .child(text)
        };
        let failed = results.failed_step().cloned();
        let show = failed.clone().filter(|step| self.step_is_there(step));
        let refused_variable = report.refused_variable.as_ref();
        let refused_variable = refused_variable.map(|id| results.name(id));
        let refused = [
            (
                "run-results-refused-file",
                Msg::Source("File", "Tệp"),
                &report.refused_file,
            ),
            (
                "run-results-refused-column",
                Msg::Source("Column", "Cột"),
                &report.refused_column,
            ),
            (
                "run-results-refused-variable",
                Msg::Source("Data item", "Mục dữ liệu"),
                &refused_variable,
            ),
        ];
        let refused = refused.into_iter().filter_map(|(id, caption, name)| {
            let name = run_results::readable(name.as_ref()?);
            Some((id, locale.label(caption), name))
        });
        let reason = report.business_reason.as_ref().map(|reason| {
            let code = run_results::readable(&reason.code);
            match reason.message.as_deref().filter(|words| !words.is_empty()) {
                Some(words) => format!("{code}: {}", run_results::readable(words)),
                None => code,
            }
        });
        let script = report.script_problem.as_ref();
        let script = results
            .python
            .and_then(|outcome| outcome.detail(script, locale))
            .or_else(|| script.map(|problem| crate::script::words(problem, locale)));
        let repeated = results.repeated_key.clone();
        let fix = matches!(
            report.terminal,
            Terminal::Failed(lensweft_runtime::runtime_v1::Failure::MissingColumn)
        )
        .then(|| {
            locale
                .label(Msg::Source(
                    "Check the file header or choose another column in the step.",
                    "Kiểm tra tiêu đề tệp hoặc chọn cột khác trong bước.",
                ))
                .to_owned()
        });
        let next = script
            .or(fix)
            .or(repeated)
            .or_else(|| run_results::next_step(report, locale));
        // What a sentence names already needs no line of its own.
        let said = format!(
            "{} {}",
            results.answer(locale),
            next.clone().unwrap_or_default()
        );
        let refused = refused
            .filter(|(_, _, name)| !said.contains(&**name))
            .map(|(id, caption, name)| line(id, format!("{caption}: {name}")));
        let known = next.is_some() || reason.is_some();
        let problem = run_results::problem(report, locale)
            .or_else(|| {
                (!known && failed.is_none()).then(|| {
                    locale.label(Msg::Source(
                        "No results are available for this run.",
                        "Lượt chạy này không có kết quả.",
                    ))
                })
            })
            .filter(|_| !known);
        let chosen = self.document.editable().is_some_and(|draft| {
            draft.selected.is_some()
                && draft.selected.as_ref() == show.as_ref()
                && draft.additional_steps.is_empty()
                && self.can_edit_step()
        });
        // The line with the answer names the step.
        self.reading(results, theme)
            .gap_1()
            .py_1()
            .children(problem.map(|words| line("run-results-problem", words.to_owned())))
            .children(reason.map(|words| {
                line("run-results-business-reason", words).font_weight(FontWeight::SEMIBOLD)
            }))
            .children(next.map(|words| line("run-results-next", words)))
            .children(refused)
            .when_some(show, |body, step| {
                // A failed run chose the step already. What is left is to mend it.
                let words = locale.label(match chosen {
                    true => Msg::Source("Edit step", "Sửa bước"),
                    false => Msg::Source("Show the step", "Hiện bước này"),
                });
                // It stopped inside a subflow, so that is where to look.
                let inside = self.stopped_inside(&step);
                let within = inside.map(|at| match locale {
                    Locale::En => format!("Open step {at}"),
                    Locale::Vi => format!("Mở bước {at}"),
                });
                let icon = match within.is_some() {
                    true => Some(Icon::Canvas),
                    false => chosen.then_some(Icon::Edit),
                };
                let words = within.unwrap_or_else(|| words.to_owned());
                let click = step.clone();
                let offer = self.filter_repair(cx).map(|repair| {
                    let label = match locale {
                        Locale::En => format!("Use {} instead", repair.name),
                        Locale::Vi => format!("Dùng {} thay thế", repair.name),
                    };
                    let button = Parts::new(theme, Density::Compact)
                        .button("result-repair", Button::Secondary, label, None)
                        .debug_selector(|| "result-repair".into());
                    in_memory_run::pressed(button, cx, move |s, w, c| {
                        s.accept_filter_repair(&repair, w, c)
                    })
                });
                body.child(
                    div()
                        .flex()
                        .gap_2()
                        .when(
                            !chosen || inside.is_some() || !self.shows_step_form(),
                            |row| {
                                row.child(
                                    Parts::new(theme, Density::Compact)
                                        .button(
                                            "run-results-show-step",
                                            Button::Secondary,
                                            words,
                                            icon,
                                        )
                                        .debug_selector(|| "run-results-show-step".into())
                                        .key_context("ActivateChoice")
                                        .track_focus(&results.focus.show)
                                        .on_action(cx.listener(
                                            move |s, _: &ActivateChoice, w, c| {
                                                s.mend_run_step(&step, w, c)
                                            },
                                        ))
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.mend_run_step(&click, w, c)
                                        })),
                                )
                            },
                        )
                        .children(offer),
                )
            })
    }

    /// What failed inside a Try: the step, how often, why and what helps. No
    /// value of the workflow is said here.
    fn caught_body(&self, results: &Results, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let report = &results.report;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let entries = report.caught.iter().zip(&results.focus.caught);
        let entries = entries.enumerate().map(|(at, (caught, focus))| {
            let outcome = run_results::caught_outcome(report.terminal, caught, locale);
            let step = results.summary.title(&caught.step, locale);
            let times = locale.quantity(caught.failed);
            let mut lines = vec![match locale {
                Locale::En => format!("{step}. Failed attempts: {times}."),
                Locale::Vi => format!("{step}. Số lần thử bị lỗi: {times}."),
            }];
            let variable = caught.refused_variable.as_ref();
            let variable = variable.map(|id| results.name(id));
            let refused = [
                (say("File", "Tệp"), &caught.refused_file),
                (say("Column", "Cột"), &caught.refused_column),
                (say("Data item", "Mục dữ liệu"), &variable),
            ];
            lines.extend(refused.into_iter().filter_map(|(caption, name)| {
                let name = run_results::readable(name.as_ref()?);
                Some(format!("{caption}: {name}"))
            }));
            let script = caught.script_problem.as_ref();
            lines.extend(script.map(|problem| crate::script::words(problem, locale)));
            lines.extend(run_results::caught_advice(caught.failure, locale));
            let spoken = format!("{outcome}. {}", lines.join(" "));
            let show =
                self.step_is_there(&caught.step).then(|| {
                    let words = say("Show the step", "Hiện bước này");
                    let (step, click) = (caught.step.clone(), caught.step.clone());
                    Parts::new(theme, Density::Compact)
                        .button(("result-caught-show", at), Button::Secondary, words, None)
                        .debug_selector(move || format!("result-caught-show-{at}"))
                        .aria_label(format!("{words}. {}", results.summary.title(&step, locale)))
                        .key_context("ActivateChoice")
                        .track_focus(focus)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.show_run_step(&step, w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| s.show_run_step(&click, w, c)))
                });
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .child(
                    div()
                        .id(("run-results-caught", at))
                        .debug_selector(move || format!("run-results-caught-{at}"))
                        .role(Role::Status)
                        .aria_label(spoken)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(outcome))
                        .children(
                            lines
                                .into_iter()
                                .map(|line| div().whitespace_normal().child(line)),
                        ),
                )
                .children(show.map(|show| div().flex().pt_1().child(show)))
        });
        self.reading(results, theme).children(entries)
    }

    fn log_rows(&self, results: &Results, step: Option<&Id>, theme: Theme) -> Vec<Stateful<Div>> {
        let locale = self.locale;
        let log = &results.report.log;
        // Keep report order and original positions. Iteration is local to the
        // innermost loop and cannot identify a step or an enclosing round.
        let entries = log
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| step.is_none_or(|id| id == &entry.node))
            .map(|(at, entry)| {
                let title = results.summary.title(&entry.node, locale);
                let from = match entry.iteration {
                    Some(item) => format!(
                        "{title}, {} {}",
                        locale.label(Msg::Source("item", "phần tử")),
                        locale.quantity(item)
                    ),
                    None => title,
                };
                let mut text = run_results::readable(&entry.text);
                if entry.truncated {
                    text.push('…');
                }
                div()
                    .id(("run-log-entry", at))
                    .debug_selector(move || format!("run-log-entry-{}", at + 1))
                    .role(Role::ListItem)
                    .aria_label(format!("{from}. {text}"))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(from),
                    )
                    .child(div().whitespace_normal().child(text))
            });
        let mut rows: Vec<_> = entries.collect();
        if log.omitted > 0 && step.is_none() {
            let words = count(
                locale,
                log.omitted,
                [
                    "more message was left out.",
                    "more messages were left out.",
                    "thông báo nữa đã được bỏ bớt.",
                ],
            );
            rows.push(
                div()
                    .id("run-log-omitted")
                    .debug_selector(|| "run-log-omitted".into())
                    .role(Role::ListItem)
                    .aria_label(words.clone())
                    .text_color(rgb(theme.muted))
                    .child(words),
            );
        }
        rows
    }

    /// The steps of this run, and the first rows of the chosen one.
    fn run_steps(&self, results: &Results, width: f32, theme: Theme, cx: &Context<Self>) -> Div {
        let stacked = width < 460.;
        let locale = self.locale;
        let sizes = |step: &Id| {
            let tables = results
                .report
                .tables
                .iter()
                .filter(|t| t.node == *step)
                .map(|t| format!("{} {}", locale.quantity(t.rows), results.name(&t.output)));
            let mut messages = results
                .report
                .log
                .entries
                .iter()
                .filter(|entry| entry.node == *step);
            let message = messages.next().map(|first| {
                let more = messages.count();
                if more == 0 {
                    run_results::excerpt(&run_results::readable(&first.text), first.truncated)
                } else {
                    count(locale, more + 1, ["message", "messages", "thông báo"])
                }
            });
            let caught = results
                .report
                .caught
                .iter()
                .filter(|caught| caught.step == *step)
                .map(|caught| {
                    run_results::caught_outcome(results.report.terminal, caught, locale).to_string()
                });
            let values = results
                .report
                .outputs
                .iter()
                .filter(|(id, value)| {
                    !matches!(value, Value::Table(_))
                        && results
                            .origins
                            .get(id)
                            .is_some_and(|(writer, _)| writer == step)
                })
                .map(|(id, value)| match value {
                    Value::Integer(n) => locale.grouped(&n.to_string()),
                    Value::Boolean(_) => shown_text(value, locale),
                    Value::Date(d) => display_date(&d.to_string(), locale),
                    Value::ListText(items) => {
                        format!("{} {}", locale.quantity(items.len()), results.name(id))
                    }
                    Value::Text(t) => run_results::excerpt(&run_results::readable(t), false),
                    _ => results.name(id),
                });
            tables
                .chain(values)
                .chain(message)
                .chain(caught)
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let open = results.peek.as_ref().map(|peek| &peek.step);
        let list = results
            .summary
            .view(open, sizes, &results.scroll[2], (locale, theme), cx);
        let list = if results.sent_inputs.is_empty() {
            list.into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .size_full()
                .min_h_0()
                .child(
                    div()
                        .max_h(px(84.))
                        .id("activity-inputs")
                        .overflow_y_scroll()
                        .child(run_results::render_sent_inputs(
                            &results.sent_inputs,
                            true,
                            locale,
                            theme,
                        )),
                )
                .child(div().flex_1().min_h_0().child(list))
                .into_any_element()
        };
        let peek = results.peek.as_ref().map(|peek| {
            let step = peek.step.clone();
            let there = self.step_is_there(&step);
            let show = locale.label(Msg::Source("Show the step", "Hiện bước này"));
            let words = results.summary.words(&step, locale);
            let messages = self.log_rows(results, Some(&step), theme);
            let has_messages = !messages.is_empty();
            let omitted = results.report.log.omitted > 0;
            div()
                .id("run-step-detail")
                .debug_selector(|| "run-step-detail".into())
                .role(Role::Group)
                .aria_label(results.summary.title(&step, locale))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .gap_3()
                .px_4()
                .py_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(stacked, |head| head.flex_col().items_start())
                        .child(
                            div()
                                .min_w_0()
                                .map(|words| {
                                    if stacked {
                                        words.w_full()
                                    } else {
                                        words.flex_1()
                                    }
                                })
                                .child(
                                    div()
                                        .when(stacked, |title| title.whitespace_normal())
                                        .when(!stacked, |title| title.truncate())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(results.summary.title(&step, locale)),
                                )
                                .child(
                                    div()
                                        .whitespace_normal()
                                        .text_color(rgb(theme.muted))
                                        .child(words),
                                ),
                        )
                        .when(there, |head| {
                            let click = step.clone();
                            head.child(
                                Parts::new(theme, Density::Compact)
                                    .button("run-step-show", Button::Secondary, show, None)
                                    .debug_selector(|| "run-step-show".into())
                                    .flex_none()
                                    .key_context("ActivateChoice")
                                    .track_focus(&results.focus.show)
                                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                        s.show_run_step(&step, w, c)
                                    }))
                                    .on_click(
                                        cx.listener(move |s, _, w, c| {
                                            s.show_run_step(&click, w, c)
                                        }),
                                    ),
                            )
                        }),
                )
                // The report counts omissions across the run, even when this
                // step has no retained messages. It does not say which step lost any.
                .when(omitted, |detail| {
                    let notice = locale.label(Msg::Source(
                        "Some messages were omitted from the run log.",
                        "Nhật ký lần chạy đã lược bớt một số thông báo.",
                    ));
                    detail.child(
                        div()
                            .id("run-step-log-omitted")
                            .role(Role::Status)
                            .aria_label(notice)
                            .flex_none()
                            .whitespace_normal()
                            .text_color(rgb(theme.warning))
                            .child(notice),
                    )
                })
                .when(has_messages, |detail| {
                    let title = count(locale, messages.len(), ["message", "messages", "thông báo"]);
                    detail.child(
                        self.reading(results, theme)
                            .role(Role::List)
                            .aria_label(title.clone())
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .children(messages),
                    )
                })
                .children(peek.tables.iter().map(|(name, rows)| {
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_color(rgb(theme.muted)).child(name.clone()))
                        .child(
                            div()
                                .h(px(metrics::ROW_COMPACT * 6. + 2.))
                                .child(rows.view(name, cx)),
                        )
                }))
        });
        let side_by_side = !stacked && peek.is_some();
        div()
            .flex()
            .when(stacked, |steps| steps.flex_col())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .border_color(rgb(theme.border))
                    .when(peek.is_none(), |list| list.flex_1())
                    .when(stacked && peek.is_some(), |list| {
                        list.flex_none().h(px(68.)).border_b_1()
                    })
                    .when(side_by_side, |list| {
                        list.flex_none()
                            .h_full()
                            .w(px(if width >= WIDE_STEPS { 420. } else { 260. }))
                            .border_r_1()
                    })
                    .child(list),
            )
            .children(peek)
    }
}
