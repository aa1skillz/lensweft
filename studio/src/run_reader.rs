//! Paged reading of one long published output, and paging of the step trace.
//! The reader owns display text only while it is open. Replacing the visit,
//! changing the tab or closing the reader drops that text.
use super::*;
use crate::studio::ActivateChoice;
use gpui::{Bounds, Modifiers, canvas};
use std::{cell::Cell, ops::Range};

#[path = "run_table.rs"]
pub(super) mod table;
use table::TablePage;

/// Longer structured values, or values with more lines, open in the reader.
const INLINE_LINES: usize = 8;
const PAGE_CHARACTERS: usize = 1_200;
const PAGE_LINES: usize = 40;
const TRACE_PAGE: usize = 50;

/// What the reader can open: one published output or one entry of the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum Subject {
    Output(usize),
    Log(usize),
}

/// Every step names the page it was painted on, so a late event does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum PageStep {
    Open(Subject),
    Close,
    Read { from: usize, to: usize },
    Trace { from: usize, to: usize },
}

pub(in crate::studio) type OnPage = Rc<dyn Fn(PageStep, &FocusHandle, &mut Window, &mut App)>;

/// A focus target and where it was last painted.
#[derive(Clone)]
pub(in crate::studio) struct Placed {
    pub(in crate::studio) focus: FocusHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Placed {
    fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            bounds: Rc::default(),
        }
    }

    /// Scroll no further than needed to show the whole control.
    pub(in crate::studio) fn reveal(&self, scroll: &ScrollHandle, w: &mut Window) {
        let Some(target) = self.bounds.get() else {
            return;
        };
        let (view, offset) = (scroll.bounds(), scroll.offset());
        let dy = if target.top() < view.top() {
            view.top() - target.top()
        } else {
            (view.bottom() - target.bottom()).min(px(0.))
        };
        if dy != px(0.) {
            let y = (offset.y + dy).clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(offset.x, y));
            w.refresh();
        }
    }
}

enum Shown {
    Text {
        text: String,
        pages: Vec<Range<usize>>,
    },
    /// The cells stay in the report.
    Table(Vec<TablePage>),
}

impl Shown {
    fn pages(&self) -> usize {
        match self {
            Self::Text { pages, .. } => pages.len(),
            Self::Table(pages) => pages.len(),
        }
    }
}

struct Open {
    subject: Subject,
    shown: Shown,
    page: usize,
}

pub(in crate::studio) struct Reader {
    /// By output index. None: the row already shows the complete value.
    offers: Vec<Option<Placed>>,
    /// The same, by log entry index.
    log_offers: Vec<Option<Placed>>,
    open: Option<Open>,
    scroll: ScrollHandle,
    close: FocusHandle,
    previous: FocusHandle,
    next: FocusHandle,
    trace_page: usize,
    trace_previous: Placed,
    trace_next: Placed,
}

impl Reader {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            offers: Vec::new(),
            log_offers: Vec::new(),
            open: None,
            scroll: ScrollHandle::new(),
            close: cx.focus_handle().tab_stop(true),
            previous: cx.focus_handle().tab_stop(true),
            next: cx.focus_handle().tab_stop(true),
            trace_page: 0,
            trace_previous: Placed::new(cx),
            trace_next: Placed::new(cx),
        }
    }
}

/// Structured values as readable JSON. None for a scalar.
pub(super) fn structured(value: &Value) -> Option<String> {
    let text = match value {
        Value::Json(json) => serde_json::to_string_pretty(json.as_value()).expect("JSON value"),
        Value::ListText(parts) => serde_json::to_string_pretty(parts).expect("Text list"),
        Value::Record(facts) => {
            let facts: serde_json::Map<_, _> = facts
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        Value::Integer(number) => (*number).into(),
                        Value::Text(text) | Value::FilePath(text) => text.as_str().into(),
                        _ => serde_json::Value::Null,
                    };
                    ((*name).to_owned(), value)
                })
                .collect();
            serde_json::to_string_pretty(&facts).expect("file facts")
        }
        _ => return None,
    };
    Some(text)
}

fn long(text: &str) -> bool {
    text.chars().nth(TEXT_CHARACTER_LIMIT).is_some()
}

fn text_needs_reader(text: &str) -> bool {
    long(text) || text.contains(['\n', '\r'])
}

fn needs_reader(value: &Value) -> bool {
    match value {
        Value::Text(text) => text_needs_reader(text),
        Value::Table(_) => true,
        value => {
            structured(value).is_some_and(|text| long(&text) || text.lines().count() > INLINE_LINES)
        }
    }
}

/// Keep real line breaks. Formatting controls stay visible as code points:
/// JSON escapes inside structured values, the preview's chips inside Text.
pub(super) fn readable(text: &str, json: bool) -> String {
    use std::fmt::Write as _;
    let mut shown = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\n' || !crate::value_preview::unsafe_format(ch) {
            shown.push(ch);
        } else if json {
            let _ = write!(shown, "\\u{:04x}", u32::from(ch));
        } else {
            let _ = write!(shown, "[U+{:04X}]", u32::from(ch));
        }
    }
    shown
}

/// Pages cover the text exactly once. Prefer to end one after white space.
fn paginate(text: &str) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let mut lines = 0;
        let full = rest
            .char_indices()
            .enumerate()
            .find_map(|(count, (at, ch))| {
                if count == PAGE_CHARACTERS {
                    return Some(at);
                }
                lines += usize::from(ch == '\n');
                (lines == PAGE_LINES).then_some(at + ch.len_utf8())
            })
            .unwrap_or(rest.len());
        let end = if full == rest.len() {
            full
        } else {
            rest[..full]
                .char_indices()
                .rev()
                .find(|(_, ch)| ch.is_whitespace())
                .map(|(at, ch)| at + ch.len_utf8())
                .filter(|end| *end > full / 2)
                .unwrap_or(full)
        };
        pages.push(start..start + end);
        start += end;
    }
    pages
}

impl Controls {
    /// Call once, for the accepted report of this visit.
    pub(in crate::studio) fn offer_values(&mut self, report: &RunReport, cx: &App) {
        self.reader.offers = report
            .outputs
            .iter()
            .map(|(_, value)| needs_reader(value).then(|| Placed::new(cx)))
            .collect();
        self.reader.log_offers = report
            .log
            .entries
            .iter()
            .map(|entry| text_needs_reader(&entry.text).then(|| Placed::new(cx)))
            .collect();
    }

    pub(in crate::studio) fn reading_output(&self) -> bool {
        self.reader.open.is_some()
    }

    pub(in crate::studio) fn export_page(&self) -> Option<super::super::result_export::Page> {
        let open = self.reader.open.as_ref()?;
        let (Subject::Output(output), Shown::Table(pages)) = (open.subject, &open.shown) else {
            return None;
        };
        let page = pages.get(open.page)?;
        Some(super::super::result_export::Page {
            output,
            rows: page.rows.clone(),
            columns: page.columns.clone(),
        })
    }

    /// Current page and page count of the open reader.
    #[cfg(test)]
    pub(in crate::studio) fn reader_position(&self) -> Option<(usize, usize)> {
        let open = self.reader.open.as_ref()?;
        Some((open.page, open.shown.pages()))
    }

    pub(super) fn close_reader(&mut self) {
        self.reader.open = None;
    }

    /// Apply one step from its painted control and say where focus goes.
    pub(in crate::studio) fn turn(
        &mut self,
        step: PageStep,
        painted: &FocusHandle,
        report: &RunReport,
    ) -> Option<FocusHandle> {
        let keep =
            |more: bool, reading: &FocusHandle| Some(if more { painted } else { reading }.clone());
        match step {
            PageStep::Open(subject) if self.reader.open.is_none() => {
                let offer = self.offer(subject)?;
                if &offer.focus != painted {
                    return None;
                }
                let text = |text: String| Shown::Text {
                    pages: paginate(&text),
                    text,
                };
                let shown = match subject {
                    Subject::Log(entry) => {
                        let entry = report.log.entries.get(entry)?;
                        let mut value = readable(&entry.text, false);
                        if entry.truncated {
                            value.push('…');
                        }
                        text(value)
                    }
                    Subject::Output(output) => match &report.outputs.get(output)?.1 {
                        Value::Text(value) => text(readable(value, false)),
                        Value::Table(table) => {
                            Shown::Table(table::pages(table.rows().len(), table.columns().len()))
                        }
                        value => text(readable(&structured(value)?, true)),
                    },
                };
                self.reader.open = Some(Open {
                    subject,
                    shown,
                    page: 0,
                });
                self.reader.scroll.set_offset(point(px(0.), px(0.)));
                self.scroll = self.reader.scroll.clone();
                Some(self.reading.clone())
            }
            PageStep::Close => {
                let open = self.reader.open.take()?;
                // The tab kept its own reading position.
                self.scroll = self.tab_scrolls[self.section.index()].clone();
                Some(self.offer(open.subject)?.focus.clone())
            }
            PageStep::Read { from, to } => {
                let open = self.reader.open.as_mut()?;
                if open.page != from || to >= open.shown.pages() {
                    return None;
                }
                open.page = to;
                self.reader.scroll.set_offset(point(px(0.), px(0.)));
                let more = if to < from {
                    to > 0
                } else {
                    to + 1 < open.shown.pages()
                };
                keep(more, &self.reading)
            }
            PageStep::Trace { from, to } => {
                let pages = report.events.len().div_ceil(TRACE_PAGE);
                if self.section != NativeTab::Debugger
                    || self.reading_output()
                    || self.reader.trace_page != from
                    || to >= pages
                {
                    return None;
                }
                self.reader.trace_page = to;
                keep(
                    if to < from { to > 0 } else { to + 1 < pages },
                    &self.reading,
                )
            }
            PageStep::Open(_) => None,
        }
    }

    /// Focusable controls of the open reader, in reading order.
    pub(in crate::studio) fn reader_order(&self) -> Vec<FocusHandle> {
        let reader = &self.reader;
        [&self.reading, &reader.previous, &reader.next, &reader.close]
            .into_iter()
            .chain(
                self.export_page()
                    .iter()
                    .flat_map(|_| [&self.export_save, &self.export_copy]),
            )
            .cloned()
            .collect()
    }

    /// Controls inside the scrolled report. Tab must also scroll to them.
    pub(in crate::studio) fn placed(&self) -> Vec<Placed> {
        if self.reading_output() {
            return Vec::new();
        }
        let reader = &self.reader;
        let outputs = reader.offers.iter().flatten();
        let log = reader.log_offers.iter().flatten();
        match self.section {
            NativeTab::Summary => outputs.chain(log).cloned().collect(),
            NativeTab::Values => outputs.cloned().collect(),
            NativeTab::Debugger => log
                .chain([&reader.trace_previous, &reader.trace_next])
                .cloned()
                .collect(),
            NativeTab::History => Vec::new(),
        }
    }

    pub(super) fn offer(&self, subject: Subject) -> Option<&Placed> {
        match subject {
            Subject::Output(output) => self.reader.offers.get(output)?.as_ref(),
            Subject::Log(entry) => self.reader.log_offers.get(entry)?.as_ref(),
        }
    }

    /// The step that Left or Right takes while the reading area has focus.
    pub(super) fn arrow_steps(&self, report: &RunReport) -> [Option<PageStep>; 2] {
        if let Some(open) = &self.reader.open {
            let (from, count) = (open.page, open.shown.pages());
            turns(from, count, |to| PageStep::Read { from, to })
        } else if self.section == NativeTab::Debugger {
            let from = self.reader.trace_page;
            let count = report.events.len().div_ceil(TRACE_PAGE);
            turns(from, count, |to| PageStep::Trace { from, to })
        } else {
            [None, None]
        }
    }
}

fn turns(from: usize, count: usize, step: impl Fn(usize) -> PageStep) -> [Option<PageStep>; 2] {
    [
        from.checked_sub(1).map(&step),
        (from + 1 < count).then(|| step(from + 1)),
    ]
}

fn page_button(
    selector: &'static str,
    title: &'static str,
    focus: &FocusHandle,
    step: Option<PageStep>,
    on_page: &OnPage,
    theme: Theme,
) -> Stateful<Div> {
    let id = (ElementId::from(focus), selector);
    let Some(step) = step else {
        // Same place on both ends, but never a target.
        return div()
            .id(id)
            .role(Role::Button)
            .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
            .aria_label(title)
            .flex_none()
            .px_2()
            .text_color(rgb(theme.muted))
            .opacity(0.5)
            .child(title);
    };
    let (key, click) = (on_page.clone(), on_page.clone());
    let (key_focus, click_focus) = (focus.clone(), focus.clone());
    button(theme, id)
        .debug_selector(move || selector.into())
        .track_focus(focus)
        .key_context("ActivateChoice")
        .aria_label(title)
        .h(px(28.))
        .px_2()
        .text_color(rgb(theme.accent))
        .child(title)
        .on_action(move |_: &ActivateChoice, w, c| key(step, &key_focus, w, c))
        .on_click(move |_, w, c| click(step, &click_focus, w, c))
}

fn placed_button(
    selector: &'static str,
    title: &'static str,
    place: &Placed,
    step: Option<PageStep>,
    on_page: &OnPage,
    theme: Theme,
) -> Stateful<Div> {
    let bounds = place.bounds.clone();
    page_button(selector, title, &place.focus, step, on_page, theme)
        .relative()
        .child(
            canvas(move |at, _, _| bounds.set(Some(at)), |_, (), _, _| {})
                .absolute()
                .inset_0(),
        )
}

/// The row under a shortened value: how much is shown, and the way to the rest.
pub(super) fn offer_row(
    subject: Subject,
    name: &str,
    place: &Placed,
    on_page: &OnPage,
    table: bool,
    (locale, theme): (Locale, Theme),
) -> Div {
    let title = if table {
        label(locale, "Open table", "Mở bảng")
    } else {
        label(locale, "Read full value", "Đọc toàn bộ giá trị")
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_2()
        .when(!table, |row| {
            row.child(run_rows::note(
                theme,
                label(locale, "Shortened here", "Đã rút gọn ở đây"),
            ))
        })
        .child(
            placed_button(
                "run-results-read-output",
                title,
                place,
                Some(PageStep::Open(subject)),
                on_page,
                theme,
            )
            .debug_selector(move || match subject {
                Subject::Output(output) => format!("run-results-read-{output}"),
                Subject::Log(entry) => format!("run-log-read-{}", entry + 1),
            })
            .aria_label(format!("{title} · {name}")),
        )
}

fn position(locale: Locale, id: &'static str, text: String) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_none()
        .text_size(px(metrics::CAPTION))
        .child(text)
        .aria_description(label(
            locale,
            "Left and Right turn the page",
            "Phím Trái và Phải để lật trang",
        ))
}

/// Range and pager of a trace that is longer than one page.
pub(super) fn trace_pager(
    total: usize,
    controls: &Controls,
    on_page: &OnPage,
    locale: Locale,
    theme: Theme,
) -> Option<Div> {
    if total <= TRACE_PAGE {
        return None;
    }
    let from = controls.reader.trace_page;
    let [previous, next] = turns(from, total.div_ceil(TRACE_PAGE), |to| PageStep::Trace {
        from,
        to,
    });
    let shown = trace_range(controls, total);
    let text = format!(
        "{} {}–{} / {}",
        label(locale, "Events", "Sự kiện"),
        locale.quantity(shown.start + 1),
        locale.quantity(shown.end),
        locale.quantity(total)
    );
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_2()
            .child(position(locale, "run-trace-position", text))
            .child(placed_button(
                "run-trace-previous",
                label(locale, "Previous", "Trước"),
                &controls.reader.trace_previous,
                previous,
                on_page,
                theme,
            ))
            .child(placed_button(
                "run-trace-next",
                label(locale, "Next", "Tiếp"),
                &controls.reader.trace_next,
                next,
                on_page,
                theme,
            )),
    )
}

pub(super) fn trace_range(controls: &Controls, total: usize) -> Range<usize> {
    let start = (controls.reader.trace_page * TRACE_PAGE).min(total);
    start..(start + TRACE_PAGE).min(total)
}

/// The open reader: its bar replaces the tabs, its page replaces the report.
pub(super) fn view(
    native: &NativeReport<'_>,
    controls: &Controls,
    locale: Locale,
    theme: Theme,
) -> Option<(Stateful<Div>, Stateful<Div>)> {
    let open = controls.reader.open.as_ref()?;
    let (title, value) = match open.subject {
        Subject::Output(output) => {
            if !native.outputs_visible || native.stop != StopProgress::Unrequested {
                return None;
            }
            let (id, value) = native.report.outputs.get(output)?;
            let title = format!("{} · {}", native.output_name(id), output_type(value));
            (title, Some(value))
        }
        Subject::Log(entry) => {
            let entry = native.report.log.entries.get(entry)?;
            if !native.log_visible {
                return None;
            }
            let title = format!(
                "{} · {}",
                label(locale, "Run log", "Nhật ký lượt chạy"),
                native.step_title(&entry.node)
            );
            (title, None)
        }
    };
    let [previous, next] = controls.arrow_steps(native.report);
    let (place, body) = match (&open.shown, value) {
        (Shown::Table(pages), Some(Value::Table(table))) => {
            let page = pages.get(open.page)?;
            (
                table::place(table, page, locale),
                table::grid(table, page, title.clone(), locale, theme),
            )
        }
        (Shown::Text { text, pages }, _) => {
            let page = text[pages.get(open.page)?.clone()].to_owned();
            (
                format!(
                    "{} {} / {}",
                    label(locale, "Page", "Trang"),
                    locale.quantity(open.page + 1),
                    locale.quantity(pages.len())
                ),
                div()
                    .id("run-reader-page")
                    .debug_selector(|| "run-reader-page".into())
                    .role(Role::Label)
                    .aria_label(page.clone())
                    .min_w_0()
                    .whitespace_normal()
                    .child(page),
            )
        }
        _ => return None,
    };
    let reader = &controls.reader;
    let bar = div()
        .id("run-reader-bar")
        .debug_selector(|| "run-reader-bar".into())
        .role(Role::Group)
        .aria_label(title.clone())
        .flex()
        .items_center()
        .min_w_0()
        .min_h(px(metrics::BUTTON))
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(position(locale, "run-reader-position", place))
        .child(page_button(
            "run-reader-previous",
            label(locale, "Previous", "Trước"),
            &reader.previous,
            previous,
            &native.on_page,
            theme,
        ))
        .child(page_button(
            "run-reader-next",
            label(locale, "Next", "Tiếp"),
            &reader.next,
            next,
            &native.on_page,
            theme,
        ))
        .child(page_button(
            "run-reader-close",
            label(locale, "Close", "Đóng"),
            &reader.close,
            Some(PageStep::Close),
            &native.on_page,
            theme,
        ));
    Some((bar, body))
}

/// Left and Right turn the page only for the reading area itself.
pub(super) fn arrow(steps: [Option<PageStep>; 2], event: &gpui::KeyDownEvent) -> Option<PageStep> {
    if event.keystroke.modifiers != Modifiers::default() {
        return None;
    }
    match event.keystroke.key.as_str() {
        "left" => steps[0],
        "right" => steps[1],
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_cover_the_text_once_and_break_after_white_space() {
        assert!(paginate("").is_empty());
        let words = "Đơn hàng ".repeat(700);
        let lines = "dòng\n".repeat(95);
        let solid = "ắ".repeat(PAGE_CHARACTERS * 2 + 1);
        for text in [words.as_str(), &lines, &solid] {
            let pages = paginate(text);
            assert!(pages.len() > 1);
            assert_eq!(
                pages.iter().map(|p| &text[p.clone()]).collect::<String>(),
                text
            );
            for page in &pages {
                let page = &text[page.clone()];
                assert!(page.chars().count() <= PAGE_CHARACTERS);
                assert!(page.matches('\n').count() <= PAGE_LINES);
            }
        }
        let first = &words[paginate(&words)[0].clone()];
        assert!(first.ends_with(' '));
        assert_eq!(paginate(&solid).len(), 3);
    }

    #[test]
    fn short_values_stay_in_their_row_and_controls_stay_visible() {
        assert!(!needs_reader(&Value::Text("x".repeat(160))));
        assert!(needs_reader(&Value::Text("x".repeat(161))));
        assert!(needs_reader(&Value::Text("a\nb".into())));
        assert!(!needs_reader(&Value::Integer(i64::MIN)));
        assert!(!needs_reader(&Value::ListText(vec!["a".into(); 6])));
        assert!(needs_reader(&Value::ListText(vec!["a".into(); 7])));
        assert_eq!(readable("a\n\t\u{202e}b", false), "a\n[U+0009][U+202E]b");
        assert_eq!(readable("\"\u{202e}\"\n", true), "\"\\u202e\"\n");
    }
}
