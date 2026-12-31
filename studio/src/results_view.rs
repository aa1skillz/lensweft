//! The outcome, output viewer and nested pages in the Results sheet.
use super::*;
use crate::studio::choices::Separator;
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
const GRID_INSET: f32 = metrics::SPACE_16;
const GRID_BORDER: f32 = 1.;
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

    pub(super) fn item_words(&self, item: Item, locale: Locale) -> (Icon, String, String) {
        let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
        match item {
            Item::Problem => (
                Icon::Warning,
                say("Problem", "Vấn đề"),
                match self.failed_step() {
                    Some(step) => self.summary.title(step),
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
                    words = format!("{} · {preview} · {words}", self.summary.title(&table.node));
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

    fn folded_item_words(&self, locale: Locale) -> String {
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
                Item::Rows(_) => (
                    ["step preview", "step previews", "bản xem trước của bước"],
                    1,
                ),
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

impl Studio {
    /// The outcome of the run above its pages.
    pub(in crate::studio) fn run_outcome(
        &self,
        results: &Results,
        compact: bool,
        theme: Theme,
    ) -> Div {
        let locale = self.locale;
        let status = results.status();
        let (font, line, gap) = if compact {
            (metrics::CAPTION, metrics::CAPTION_LINE, metrics::SPACE_4)
        } else {
            (metrics::TITLE, metrics::TITLE_LINE, 10.)
        };
        let running = self.run_goes_on().then(|| {
            let heading = locale.label(Msg::Source("Running again…", "Đang chạy lại…"));
            let title = if compact {
                ExecutionStatus::Running.label(locale)
            } else {
                heading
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
                .gap(px(gap))
                .child(mark)
                .child(
                    div()
                        .id("run-results-running")
                        .debug_selector(|| "run-results-running".into())
                        .role(Role::Status)
                        .aria_label(heading)
                        .when(compact, |words| {
                            words.tooltip(rail::status_tip(theme, heading))
                        })
                        .min_w_0()
                        .truncate()
                        .text_size(px(font))
                        .line_height(px(line))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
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
        let title = if !compact {
            heading
        } else if status == ExecutionStatus::BusinessException {
            locale
                .label(Msg::Source("Business exception", "Ngoại lệ nghiệp vụ"))
                .to_owned()
        } else {
            status.label(locale).to_owned()
        };
        let finished = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(gap))
            .child(if went_on {
                disc(Icon::Warning, theme.warning)
            } else {
                disc(status.icon(), status.tone(theme))
            })
            .child(
                div()
                    .id("run-results-status")
                    .debug_selector(|| "run-results-status".into())
                    .role(Role::Status)
                    .when(compact, |words| {
                        words.flex_1().tooltip(rail::status_tip(theme, &spoken))
                    })
                    .aria_label(spoken)
                    .min_w_0()
                    .child(
                        div()
                            .line_clamp(2)
                            .text_size(px(font))
                            .line_height(px(line))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when_some(old, |words, old| {
                        words.child(
                            div()
                                .id("run-results-old")
                                .debug_selector(|| "run-results-old".into())
                                .tooltip(rail::status_tip(theme, &old))
                                .line_clamp(2)
                                .text_size(px(metrics::BODY))
                                .line_height(px(metrics::BODY_LINE))
                                .text_color(rgb(theme.muted))
                                .when(stale, |warning| {
                                    warning
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.warning))
                                })
                                .child(old),
                        )
                    }),
            );
        if let Some(running) = running {
            // Measure the prior outcome at the current pane width, including
            // its wrapping and stale notice, while the new run is in flight.
            div()
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .child(finished.invisible())
                .child(running.absolute().inset_0())
        } else {
            finished
        }
    }

    /// The same pages are available in both sheet sizes.
    pub(in crate::studio) fn results_body(
        &self,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let full = self.lower_is_full();
        let id = if full {
            "results-page"
        } else {
            "results-sheet"
        };
        let page = div()
            .id(id)
            .debug_selector(move || id.into())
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
            let words = say(
                "Run the workflow to see its results here.",
                "Hãy chạy quy trình để xem kết quả ở đây.",
            );
            return page.items_center().justify_center().gap_2().child(
                div()
                    .id("results-none")
                    .debug_selector(|| "results-none".into())
                    .role(Role::Status)
                    .px_4()
                    .whitespace_normal()
                    .text_color(rgb(theme.muted))
                    .child(words),
            );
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
                .when(self.run_goes_on(), |body| body.opacity(DIMMED))
                .child(body),
        )
    }

    pub(in crate::studio) fn results_pages(
        &self,
        results: &Results,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let pages =
            Page::ALL.map(|page| {
                // Not the names of the views on the bar.
                let (id, en, vi, icon) = match page {
                    Page::Results => ("results-tab-results", "Output", "Đầu ra", Icon::File),
                    Page::Steps => ("results-tab-steps", "Step log", "Nhật ký bước", Icon::Log),
                    Page::Earlier => (
                        "results-tab-earlier",
                        "Earlier runs",
                        "Lượt chạy trước",
                        Icon::Clock,
                    ),
                };
                let label = locale.label(Msg::Source(en, vi));
                let selected = results.page == page;
                let tab = if compact {
                    parts
                        .button(id, Button::Icon, label, Some(icon))
                        .aria_toggled(toggled(selected))
                        .when(selected, |tab| tab.bg(rgb(theme.workspace)).shadow_sm())
                        .tooltip(rail::status_tip(theme, label))
                } else {
                    parts.segment(id, label, selected)
                };
                tab.debug_selector(move || id.into())
                    .flex_none()
                    .key_context("ActivateChoice")
                    .track_focus(&results.focus.pages[page as usize])
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.choose_results_page(page, w, c)
                    }))
                    .on_click(cx.listener(move |s, _, w, c| s.choose_results_page(page, w, c)))
            });
        parts
            .segments(
                "results-tabs",
                locale.label(Msg::Source("What to show", "Phần hiển thị")),
            )
            .debug_selector(|| "results-tabs".into())
            .flex_none()
            .flex_wrap()
            .children(pages)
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
        let foldable = results.has_final_table && results.items.len() > 1;
        let list_open = results.shows_item_list(self.lower_is_full());
        let side_width = if width >= WIDE_STEPS {
            LIST
        } else {
            LIST_NARROW
        };
        let beside = width - side_width;
        let grid_fits = |room: f32| {
            results
                .rows
                .as_ref()
                .is_none_or(|rows| rows.result_width(cx) <= room - 2. * (GRID_INSET + GRID_BORDER))
        };
        let stacked = foldable || (list_open && (width < 420. || !grid_fits(beside)));
        let room = if list_open && !stacked { beside } else { width };
        let short_grid = results.open_table().and_then(|at| {
            let Value::Table(table) = &results.report.outputs[at].1 else {
                return None;
            };
            let count = table.rows().len();
            // Include the header and room for the grid's note about visible spaces.
            (self.last_height >= 720 && count <= 5 && grid_fits(room))
                .then(|| px((count + 1) as f32 * metrics::ROW_COMPACT + 24.))
        });
        let viewer = match results.item {
            Some(item) => self.result_viewer(results, item, room, short_grid, theme, cx),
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
                        "The run was stopped before it gave a result.",
                        "Lượt chạy đã dừng trước khi có kết quả.",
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
            .when(foldable || stacked, |body| body.flex_col());
        let viewer = viewer
            .when(short_grid.is_none(), |viewer| viewer.flex_1())
            .min_w_0()
            .min_h_0()
            .when(stacked || !list_open, |viewer| viewer.w_full());
        let body = if foldable {
            let parts = Parts::new(theme, Density::Compact);
            let label = if list_open {
                say("All run results", "Mọi kết quả lượt chạy").to_owned()
            } else {
                results.folded_item_words(locale)
            };
            let toggle = parts
                .disclosure("results-toggle-list", label, list_open)
                .debug_selector(|| "results-toggle-list".into())
                .track_focus(&results.focus.items)
                .whitespace_normal();
            let toggle = in_memory_run::pressed(toggle, cx, |s, w, c| {
                if let Some(results) = &mut s.results {
                    results.show_items = !results.show_items;
                    w.focus(&results.focus.items, c);
                    results.show_item();
                    c.notify();
                }
            });
            body.child(viewer)
                .child(parts.divider())
                .child(div().px_2().py_1().flex_none().child(toggle))
                .children(list)
        } else {
            body.children(list).child(viewer)
        };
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
            .button(
                "results-open-log",
                Button::Secondary,
                label,
                Some(Icon::Log),
            )
            .debug_selector(|| "results-open-log".into())
            .track_focus(&results.focus.log);
        let button = in_memory_run::pressed(button, cx, |s, w, c| {
            s.choose_result_item(Item::Log, w, c);
            if let Some(results) = &s.results {
                w.focus(&results.focus.reading, c);
            }
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(body)
            .child(div().flex().flex_none().px_2().py_1().child(button))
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
                .aria_label(format!("{name}, {caption}"))
                .aria_selected(on)
                .when(narrow_output, |row| {
                    row.tooltip(rail::status_tip(theme, &name))
                })
                .key_context("ActivateChoice")
                // One stop for Tab. The arrows walk the list.
                .track_focus(&focus.clone().tab_stop(on))
                .hover(move |row| {
                    row.bg(rgb(if on {
                        theme.tone(Family::Table).fill
                    } else {
                        theme.hover
                    }))
                })
                .when(on, |row| row.bg(rgb(theme.tone(Family::Table).fill)))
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
                if results.has_final_table {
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
        let caption = match results.open_table().map(|at| &results.report.outputs[at].1) {
            Some(Value::Table(table)) => {
                let columns = ["column", "columns", "cột"];
                format!(
                    "{caption}, {}",
                    count(locale, table.columns().len(), columns)
                )
            }
            _ => caption,
        };
        let caption = if results
            .rows
            .as_ref()
            .is_some_and(|rows| rows.result_width(cx) > room - 2. * (GRID_INSET + GRID_BORDER))
        {
            let hint = locale.label(Msg::Source(
                "Scroll for more columns",
                "Cuộn để xem thêm cột",
            ));
            format!("{caption} · {hint}")
        } else {
            caption
        };
        let body = match item {
            Item::Problem => self.problem_body(results, theme, cx).into_any_element(),
            Item::Caught => self.caught_body(results, theme, cx).into_any_element(),
            Item::Output(_) | Item::Previous(_) | Item::Rows(_) => match &results.rows {
                Some(rows) => div()
                    .debug_selector(|| "result-rows".into())
                    .map(|grid| match short_grid {
                        Some(height) => grid.h(height),
                        None => grid.flex_1(),
                    })
                    .max_w(px(rows.result_width(cx) + 2. * GRID_BORDER))
                    .min_h_0()
                    .min_w_0()
                    .mx(px(GRID_INSET))
                    .mb_3()
                    .border(px(GRID_BORDER))
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.workspace))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    // Leave space for the table's outset keyboard focus ring.
                    .child(rows.result_view(&name, cx))
                    .into_any_element(),
                None => {
                    let text = results.text.clone();
                    self.reading(results, theme)
                        .when(room < COMPACT_RESULTS_WIDTH, |reading| {
                            reading.px_2().py_1()
                        })
                        .child(
                            div()
                                .id("result-value")
                                .debug_selector(|| "result-value".into())
                                .role(Role::Label)
                                .aria_label(text.clone())
                                .whitespace_normal()
                                .child(text),
                        )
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
        let output = matches!(item, Item::Output(_) | Item::Previous(_) | Item::Rows(_));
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
        div()
            .id("result-viewer")
            .debug_selector(|| "result-viewer".into())
            .role(Role::Group)
            .aria_label(format!("{name}, {caption}"))
            .flex()
            .flex_col()
            .when(results.table_source(item).is_some(), |viewer| {
                viewer.key_context("ResultTable").on_action(
                    cx.listener(|s, _: &OpenFullTable, w, cx| s.open_results_table(w, cx)),
                )
            })
            .when(output, |viewer| {
                viewer.child(self.viewer_bar(results, item, (name, caption), room, theme, cx))
            })
            .children(
                web_cells.map(|words| Parts::new(theme, Density::Compact).caption(words).px_4()),
            )
            .child(body)
    }

    fn viewer_bar(
        &self,
        results: &Results,
        item: Item,
        (name, caption): (String, String),
        room: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        // Without a list, the name of the only result stands here.
        let selector = match item {
            Item::Output(at) if !results.shows_item_list(self.lower_is_full()) => {
                format!(
                    "run-results-output-{}",
                    results.report.outputs[at].0.as_str()
                )
            }
            _ => "result-name".into(),
        };
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let compact = room < 700.;
        let narrow = room < COMPACT_RESULTS_WIDTH;
        let action = if compact {
            Button::Icon
        } else {
            Button::Secondary
        };
        let (icon, _, _) = results.item_words(item, locale);
        let running = self.in_memory.is_some();
        let parts = if running {
            parts.state(State::Disabled(say(
                "Wait for the new results",
                "Chờ kết quả mới",
            )))
        } else {
            parts
        };
        let table = results.open_table();
        let saving = self.result_export.active.is_some();
        let note =
            table.and_then(|table| self.result_export.feedback_for((results.identity, table)));
        let save = table.map(|_| self.result_csv_button(results, theme, cx));
        let full_view = results.table_source(item).filter(|_| !running).map(|_| {
            let label = locale.label(if matches!(item, Item::Rows(_)) {
                Msg::Source("Open step preview", "Mở xem trước bước")
            } else {
                Msg::TableViewOpen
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
            in_memory_run::pressed(button, cx, Self::open_results_table)
        });
        let options = table.filter(|_| !saving).map(|_| {
            let name = say("CSV options", "Tùy chọn CSV");
            let button = parts
                .button(
                    "run-export-options",
                    Button::Icon,
                    name,
                    Some(Icon::Expanded),
                )
                .debug_selector(|| "run-export-options".into())
                .track_focus(&results.focus.export_options)
                .aria_expanded(results.show_export_options)
                .when(!running, |button| {
                    button.tooltip(commands::tip(theme, name))
                });
            in_memory_run::pressed(button, cx, |s, w, c| {
                if s.in_memory.is_none()
                    && let Some(results) = &mut s.results
                {
                    results.show_export_options = !results.show_export_options;
                    w.focus(&results.focus.export_options, c);
                    c.notify();
                }
            })
        });
        let separators = table
            .filter(|_| !saving && results.show_export_options)
            .map(|_| {
                let group = say(
                    "Between values in the CSV file",
                    "Giữa các giá trị trong tệp CSV",
                );
                let choices = Separator::ALL.into_iter().zip(&results.focus.separators);
                let choices = choices.map(|(one, focus)| {
                    let id = format!("run-export-{}", one.code());
                    let (short, name) = one.words();
                    let choice = parts
                        .segment(
                            id.clone(),
                            locale.label(short),
                            self.choices.separator == one,
                        )
                        .aria_label(locale.label(name))
                        .debug_selector(move || id)
                        .flex_none()
                        .min_w(px(28.))
                        .track_focus(focus)
                        // Waiting for a run, the part itself says why it is quiet.
                        .when(!running, |choice| {
                            choice.tooltip(rail::status_tip(theme, locale.label(name)))
                        });
                    in_memory_run::pressed(choice, cx, move |s, _, c| {
                        s.choose(|choices| choices.separator = one);
                        c.notify();
                    })
                });
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(parts.caption(say("CSV separator", "Dấu phân cách CSV")))
                    .child(
                        parts
                            .segments("run-export-separators", group)
                            .flex_none()
                            .children(choices),
                    )
            });
        // Only the first rows are there, and a copy would look like all of them.
        // What a run before gave is there to look at, not to take for new.
        let too_large = results.too_large_to_copy.then(|| {
            say(
                "This table is too large to copy. Save it as CSV.",
                "Bảng quá lớn để sao chép. Hãy lưu thành CSV.",
            )
        });
        let few = matches!(item, Item::Rows(_) | Item::Previous(_));
        let copy = if table.is_some() {
            say("Copy table", "Sao chép bảng")
        } else {
            say("Copy", "Sao chép")
        };
        div()
            .flex_none()
            .when_else(narrow, |bar| bar.px_2().py_1(), |bar| bar.px_4().py_2())
            .child(
                // The buttons go under the name where both do not fit.
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(if narrow && table.is_none() {
                                0.
                            } else if compact {
                                (room - 2. * metrics::SPACE_16).clamp(0., 148.)
                            } else {
                                220.
                            }))
                            .min_h_0()
                            .items_center()
                            .gap_2()
                            .when(!narrow, |heading| {
                                heading.child(
                                    icon.glyph(if icon == Icon::Table {
                                        theme.tone(Family::Table).ink
                                    } else {
                                        theme.muted
                                    })
                                    .flex_none(),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .id("result-heading")
                                            .tooltip(rail::status_tip(theme, &name))
                                            .debug_selector(move || selector)
                                            .when_else(
                                                narrow,
                                                |heading| {
                                                    heading
                                                        .w_full()
                                                        .truncate()
                                                        .role(Role::Label)
                                                        .aria_label(name.clone())
                                                },
                                                |heading| heading.line_clamp(3),
                                            )
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "result-size".into())
                                            .line_clamp(if narrow { 1 } else { 2 })
                                            .text_color(rgb(theme.muted))
                                            .text_size(px(metrics::CAPTION))
                                            .child(caption),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .flex_none()
                            .max_w_full()
                            .gap_2()
                            .children(save)
                            .children(options)
                            .when(!few, |bar| {
                                bar.child(
                                    match too_large {
                                        Some(reason) => parts.state(State::Disabled(reason)),
                                        None => parts,
                                    }
                                    .button(
                                        "run-export-copy",
                                        action,
                                        copy,
                                        compact.then_some(Icon::ClipboardWrite),
                                    )
                                    .when(
                                        compact && too_large.is_none() && !running,
                                        |copy_button| {
                                            copy_button.tooltip(commands::tip(theme, copy))
                                        },
                                    )
                                    .debug_selector(|| "run-export-copy".into())
                                    .when_some(too_large, |copy, reason| {
                                        copy.aria_description(reason)
                                    })
                                    .flex_none()
                                    .key_context("ActivateChoice")
                                    .track_focus(&results.focus.copy)
                                    .on_action(cx.listener(|s, _: &ActivateChoice, _, c| {
                                        s.copy_open_result(c)
                                    }))
                                    .on_click(cx.listener(|s, _, _, c| s.copy_open_result(c))),
                                )
                            })
                            .children(full_view),
                    ),
            )
            .when_some(separators, |bar, options| bar.child(options.mt_2()))
            .when_some(note, |bar, (text, error)| {
                bar.child(
                    div()
                        .id("run-export-status")
                        .debug_selector(|| "run-export-status".into())
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .truncate()
                        .text_color(rgb(if error { theme.danger } else { theme.muted }))
                        .tooltip(rail::status_tip(theme, &text))
                        .child(text),
                )
            })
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
                    Button::Primary,
                    say("Save as CSV…", "Lưu thành CSV…"),
                    Some(Icon::Save),
                )
                .debug_selector(|| "run-export-save".into())
                .flex_none();
        }
        let (id, words) = if saving {
            ("run-export-cancel", say("Cancel CSV save", "Hủy lưu CSV"))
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
                if saving {
                    Button::Secondary
                } else {
                    Button::Primary
                },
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
                        "Save the whole table in the original order. Spreadsheet apps may run formula-like values.",
                        "Lưu toàn bộ bảng theo thứ tự gốc. Ứng dụng bảng tính có thể chạy giá trị giống công thức.",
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
            .focus_visible(move |area| theme.focus_ring(area))
            .aria_keyshortcuts("PageUp PageDown Home End")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            // The ring stands clear of the edges of the sheet.
            .m_1()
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
            Some(line(id, format!("{}: {name}", locale.label(caption))))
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
        let repeated = results.repeated_key.as_ref();
        let repeated =
            repeated.map(|(table, key)| run_results::repeated_key_words(table, key, locale));
        let next = script
            .or(repeated)
            .or_else(|| run_results::next_step(report, locale));
        let known = next.is_some() || reason.is_some();
        let problem = run_results::problem(report, locale)
            .or_else(|| {
                (!known && failed.is_none()).then(|| {
                    locale.label(Msg::Source(
                        "The run was stopped before it gave a result.",
                        "Lượt chạy đã dừng trước khi có kết quả.",
                    ))
                })
            })
            .filter(|_| !known);
        let failed = results
            .failed_words(locale)
            .map(|words| line("run-results-failed-step", words).font_weight(FontWeight::SEMIBOLD));
        self.reading(results, theme)
            .children(failed)
            .children(problem.map(|words| line("run-results-problem", words.to_owned())))
            .children(reason.map(|words| {
                line("run-results-business-reason", words).font_weight(FontWeight::SEMIBOLD)
            }))
            .children(next.map(|words| line("run-results-next", words)))
            .children(refused)
            .when_some(show, |body, step| {
                let words = locale.label(Msg::Source("Show the step", "Hiện bước này"));
                let click = step.clone();
                body.child(
                    div().flex().child(
                        Parts::new(theme, Density::Compact)
                            .button("run-results-show-step", Button::Primary, words, None)
                            .debug_selector(|| "run-results-show-step".into())
                            .key_context("ActivateChoice")
                            .track_focus(&results.focus.show)
                            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                s.show_run_step(&step, w, c)
                            }))
                            .on_click(cx.listener(move |s, _, w, c| s.show_run_step(&click, w, c))),
                    ),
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
            let step = results.summary.title(&caught.step);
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
                        .aria_label(format!("{words}. {}", results.summary.title(&step)))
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
                let title = results.summary.title(&entry.node);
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
        let mut message_counts = std::collections::HashMap::new();
        for entry in &results.report.log.entries {
            *message_counts.entry(&entry.node).or_insert(0usize) += 1;
        }
        let sizes = |step: &Id| {
            let tables = results.report.tables.iter();
            let tables = tables.filter(|table| table.node == *step);
            let words = tables.map(|table| {
                format!(
                    "{} {}",
                    results.name(&table.output),
                    row_words(table.rows, locale)
                )
            });
            let messages = message_counts
                .get(step)
                .map(|&total| count(locale, total, ["message", "messages", "thông báo"]));
            words.chain(messages).collect::<Vec<_>>().join(", ")
        };
        let open = results.peek.as_ref().map(|peek| &peek.step);
        let list = results
            .summary
            .view(open, sizes, &results.scroll[2], (locale, theme), cx);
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
                .aria_label(results.summary.title(&step))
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
                                        .child(results.summary.title(&step)),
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
                        list.flex_none().h(px(114.)).border_b_1()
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
