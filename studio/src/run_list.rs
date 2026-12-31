//! The page "Earlier runs" of the view Results: when this workflow ran, how
//! each run ended, with which files and how many rows. The list itself, and
//! what it may hold, is `run_log.rs`.
use super::results::{Page, row_words, took_words};
use super::*;
use crate::run_log::{self, End, Error, Problem, Run, Unsaved};
use crate::ui::parts::{Button, Density, Parts};
use gpui::{Modifiers, ScrollHandle, UniformListScrollHandle, uniform_list};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use std::{
    ops::Range,
    time::{Duration, SystemTime},
};

const ROW: f32 = 40.;
/// Below this the list has one line above its rows.
const LOW: f32 = 240.;
/// And below this none under them.
const LOWEST: f32 = 150.;
/// The room of the Details button in the head, which the rows leave free too:
/// their numbers stand below their names.
const DETAILS: f32 = 72.;
/// In a low sheet the settings of the list stand beside it.
const DETAILS_LOW: f32 = 112.;
const WITH_FILES: f32 = 1020.;
const WITH_TIME: f32 = 800.;
const WITH_COUNTS: f32 = 700.;
const WITH_ROWS: f32 = 600.;
const WITH_SEPARATE_TIMESTAMP: f32 = 380.;
const ONLY_BY_NAME: Msg = Msg::Source(
    "It is not certain that this file made this run. A copy, the file in an earlier place, or another workflow with this name can have made it.",
    "Chưa chắc lượt này là của đúng tệp này. Nó có thể từ một bản sao, từ chỗ cũ của tệp, hoặc từ quy trình khác trùng tên.",
);
/// Another window can add a run at any time.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// The writing thread has read the file by then, or it is slow.
const FIRST_LOOK: Duration = Duration::from_millis(50);

type SettingBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

/// The runs of this window since this workflow was opened, by their start. A new
/// workflow is saved under another name after its first runs, and the list only
/// has names.
#[derive(Default)]
pub(super) struct OwnRuns(Vec<(SystemTime, String)>);

impl OwnRuns {
    /// A run that began then goes into the list under this name.
    pub(super) fn begin(&mut self, started: SystemTime, workflow: &str) {
        self.0.push(run_log::key_of(started, workflow));
        let extra = self.0.len().saturating_sub(run_log::MAX_RUNS);
        self.0.drain(..extra);
    }

    fn has(&self, run: &Run) -> bool {
        let same = |(started, name): &(SystemTime, String)| {
            (*started, name) == (run.started, &run.workflow)
        };
        self.0.iter().any(same)
    }
}

pub(super) struct RunList {
    /// Of this workflow, the newest first.
    runs: Rc<[Run]>,
    /// Which of them are certain to be runs of this file.
    sure: Rc<[bool]>,
    /// None until the file was read.
    recording: Option<bool>,
    problem: Option<Problem>,
    unsaved: Unsaved,
    only_problems: bool,
    /// The run that was chosen, by its place among those that are shown.
    chosen: usize,
    /// The day that the rows were drawn for.
    today: Option<Date>,
    /// The question before the list is removed is open.
    clearing: bool,
    view: ListView,
    focus: ListFocus,
    scroll: UniformListScrollHandle,
    details: ScrollHandle,
    settings_bounds: [SettingBounds; 2],
    settings_focus: Option<[gpui::Subscription; 2]>,
    /// The page that looks at the list. A new visit ends the one before.
    visit: Rc<()>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListView {
    Runs,
    Details,
    Settings,
}

struct ListFocus {
    /// All, and only problems.
    which: [FocusHandle; 2],
    list: FocusHandle,
    open_details: FocusHandle,
    settings: FocusHandle,
    details: FocusHandle,
    back: FocusHandle,
    keep: FocusHandle,
    clear: FocusHandle,
    /// Remove, and not.
    answers: [FocusHandle; 2],
}

/// The time of a run, as the clock of this computer says it.
pub(super) struct Clock {
    zone: TimeZone,
    /// The zone of the computer is not known, so the time is in UTC.
    utc: bool,
    today: Date,
}

impl Clock {
    pub(super) fn now() -> Self {
        let zone = TimeZone::try_system().ok();
        let utc = zone.is_none();
        let zone = zone.unwrap_or(TimeZone::UTC);
        let today = Timestamp::now().to_zoned(zone.clone()).date();
        Self { zone, utc, today }
    }

    /// "Today" or "Dec 22", and "8:14 AM".
    pub(super) fn words(&self, time: SystemTime, locale: Locale) -> (String, String) {
        let Ok(stamp) = Timestamp::try_from(time) else {
            return Default::default();
        };
        let at = stamp.to_zoned(self.zone.clone());
        let day = at.date();
        let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
        let (month, number, year) = (day.month(), day.day(), day.year());
        let words = if day == self.today {
            say("Today", "Hôm nay")
        } else if self.today.yesterday().is_ok_and(|before| before == day) {
            say("Yesterday", "Hôm qua")
        } else {
            let same = year == self.today.year();
            match locale {
                Locale::En => {
                    const MONTHS: [&str; 12] = [
                        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
                        "Nov", "Dec",
                    ];
                    let month = MONTHS[month as usize - 1];
                    match same {
                        true => format!("{month} {number}"),
                        false => format!("{month} {number}, {year}"),
                    }
                }
                Locale::Vi if same => format!("{number}/{month}"),
                Locale::Vi => format!("{number}/{month}/{year}"),
            }
        };
        let (hour, minute) = (at.hour(), at.minute());
        let mut time = match locale {
            Locale::En => {
                let half = if hour < 12 { "AM" } else { "PM" };
                format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
            }
            Locale::Vi => format!("{hour:02}:{minute:02}"),
        };
        if self.utc {
            time.push_str(" UTC");
        }
        (words, time)
    }
}

/// How a run ended: the mark, its colour and the words.
fn ended(run: &Run, locale: Locale, theme: Theme) -> (Icon, u32, String) {
    use in_memory_run::ExecutionStatus as Status;
    let status = match run.end {
        End::Finished | End::FinishedAfterErrors => Status::Succeeded,
        End::Failed
            if matches!(
                run.error,
                Some(Error::PythonUncertain | Error::WebUncertain)
            ) =>
        {
            Status::Uncertain
        }
        End::Failed => Status::Failed,
        End::WorkflowStopped => Status::WorkflowStopped,
        End::Stopped => Status::Stopped,
        End::BusinessReason => Status::BusinessException,
    };
    let words = status.label(locale);
    if run.end == End::FinishedAfterErrors {
        let (en, vi) = run_results::WENT_ON;
        let words = format!("{words}, {}", locale.label(Msg::Source(en, vi)));
        return (Icon::Warning, theme.warning, words);
    }
    let words = match (&run.step, locale) {
        (None, _) => words.to_owned(),
        (Some(step), Locale::En) => format!("{words} at step {}", step.number),
        (Some(step), Locale::Vi) => format!("{words} ở bước {}", step.number),
    };
    (status.icon(), status.tone(theme), words)
}

pub(super) fn reason(error: Error, locale: Locale) -> &'static str {
    locale.label(match error {
        Error::Step => Msg::Source(
            "The step or one of its settings cannot run as it is.",
            "Bước này hoặc một cài đặt của nó chưa chạy được.",
        ),
        Error::File => Msg::Source("A file could not be read.", "Không đọc được một tệp."),
        Error::FileTooLarge => Msg::Source("A file is too large.", "Một tệp quá lớn."),
        Error::Column => Msg::Source(
            "A table does not have a column that the step needs, or has two with one name.",
            "Bảng thiếu một cột mà bước này cần, hoặc có hai cột trùng tên.",
        ),
        Error::Cell => Msg::Source(
            "A cell is not a number or a date where the step needs one.",
            "Một ô không phải số hoặc ngày ở nơi bước này cần.",
        ),
        Error::RepeatedKey => Msg::Source(
            "Two rows have the same value where only one row may have it.",
            "Hai hàng có cùng một giá trị ở nơi chỉ được có một hàng.",
        ),
        Error::Limit => Msg::Source(
            "It had more data, items or waiting than one run may have.",
            "Dữ liệu, số phần tử hoặc thời gian chờ vượt giới hạn của một lượt chạy.",
        ),
        Error::Time => Msg::Source(
            "The time for one run was over.",
            "Đã hết thời gian cho một lượt chạy.",
        ),
        Error::PythonUncertain => python_run::UNCERTAIN,
        Error::WebUncertain => web_run::UNCERTAIN,
        Error::Lost => Msg::Source(
            "The run ended without saying how.",
            "Lượt chạy kết thúc mà không báo kết quả.",
        ),
    })
}

/// The step that ended the run, and what was wrong there.
fn where_and_why(run: &Run, locale: Locale) -> Option<Vec<String>> {
    let step = run.step.as_ref().map(|step| match locale {
        Locale::En => format!("Step {}: {}", step.number, step.name),
        Locale::Vi => format!("Bước {}: {}", step.number, step.name),
    });
    let why = run.error.map(|error| reason(error, locale).to_owned());
    let lines: Vec<_> = step.into_iter().chain(why).collect();
    (!lines.is_empty()).then_some(lines)
}

fn trouble(problem: Problem, locale: Locale) -> &'static str {
    locale.label(match problem {
        Problem::Damaged => Msg::Source(
            "The file with the list cannot be read. Remove the list to start a new one.",
            "Không đọc được tệp chứa danh sách. Hãy xóa danh sách để bắt đầu lại.",
        ),
        Problem::Newer => Msg::Source(
            "A newer Studio wrote the list. This one leaves it as it is.",
            "Danh sách do một bản Studio mới hơn ghi. Bản này để nguyên.",
        ),
        Problem::ReadOnly => Msg::Source(
            "The list cannot be saved: its file is read-only.",
            "Không lưu được danh sách vì tệp chỉ cho đọc.",
        ),
        Problem::Busy => Msg::Source(
            "Another window is using the list. Studio tries again soon.",
            "Cửa sổ khác đang dùng danh sách. Studio sẽ thử lại sau.",
        ),
        Problem::Unavailable => Msg::Source(
            "The list cannot be saved now. Studio tries again soon.",
            "Chưa lưu được danh sách. Studio sẽ thử lại sau.",
        ),
    })
}

/// What the user asked for that did not reach the file: another window, and the
/// next start, still have the list as it was.
fn not_yet(unsaved: Unsaved, locale: Locale) -> Option<&'static str> {
    Some(locale.label(match unsaved {
        Unsaved { clear: true, .. } => {
            Msg::Source("The list is not removed yet.", "Danh sách chưa được xóa.")
        }
        Unsaved {
            recording: Some(false),
            ..
        } => Msg::Source(
            "The list is not turned off yet.",
            "Danh sách chưa được tắt.",
        ),
        Unsaved {
            recording: Some(true),
            ..
        } => Msg::Source("The list is not turned on yet.", "Danh sách chưa được bật."),
        _ => return None,
    }))
}

/// "orders.csv", "orders.csv and 2 more", or the folder.
fn file_words(run: &Run, locale: Locale) -> String {
    let files = &run.files;
    let more = files.names.len().saturating_sub(1) + files.more as usize;
    let more = locale.quantity(more);
    match (files.names.first(), more.as_str(), locale) {
        (Some(first), "0", _) => first.clone(),
        (Some(first), more, Locale::En) => format!("{first} and {more} more"),
        (Some(first), more, Locale::Vi) => format!("{first} và {more} tệp nữa"),
        (None, ..) if files.folder => {
            let words = Msg::Source("Files in a folder", "Các tệp trong một thư mục");
            locale.label(words).to_owned()
        }
        (None, ..) => String::new(),
    }
}

fn rows_words(rows: Option<u64>, locale: Locale) -> Option<String> {
    let rows = rows.and_then(|rows| usize::try_from(rows).ok())?;
    Some(locale.quantity(rows))
}

/// A line in small print that goes on in the next one where it has to.
fn small(theme: Theme) -> impl Fn(SharedString) -> Div {
    move |words| {
        div()
            .whitespace_normal()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .child(words)
    }
}

/// "33 more than the last time it succeeded". None when one of them is not known.
fn change(now: Option<u64>, before: Option<u64>, locale: Locale) -> Option<String> {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let (now, before) = (now?, before?);
    let by = locale.quantity(usize::try_from(now.abs_diff(before)).ok()?);
    Some(match (now.cmp(&before), locale) {
        (Equal, Locale::En) => "The same as the last time it succeeded".into(),
        (Equal, Locale::Vi) => "Bằng lần thành công trước".into(),
        (Greater, Locale::En) => format!("{by} more than the last time it succeeded"),
        (Greater, Locale::Vi) => format!("Nhiều hơn lần thành công trước {by}"),
        (Less, Locale::En) => format!("{by} fewer than the last time it succeeded"),
        (Less, Locale::Vi) => format!("Ít hơn lần thành công trước {by}"),
    })
}

impl RunList {
    fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            runs: Rc::new([]),
            sure: Rc::new([]),
            recording: None,
            problem: None,
            unsaved: Unsaved::default(),
            only_problems: false,
            chosen: 0,
            today: None,
            clearing: false,
            view: ListView::Runs,
            focus: ListFocus {
                which: [stop(), stop()],
                list: stop(),
                open_details: stop(),
                settings: stop(),
                details: stop(),
                back: stop(),
                keep: stop(),
                clear: stop(),
                answers: [stop(), stop()],
            },
            scroll: UniformListScrollHandle::new(),
            details: ScrollHandle::new(),
            settings_bounds: Default::default(),
            settings_focus: None,
            visit: Rc::new(()),
        }
    }

    fn troubled(run: &Run) -> bool {
        matches!(
            run.end,
            End::Failed | End::BusinessReason | End::FinishedAfterErrors
        )
    }

    /// Compared with the last complete success in the unfiltered history, when
    /// both are certain to be runs of this file.
    fn row_counts(
        &self,
        place: usize,
        locale: Locale,
    ) -> Vec<(&'static str, String, Option<String>)> {
        let run = &self.runs[place];
        let sure = |at: &usize| self.sure.get(*at).copied().unwrap_or_default();
        let before = (place + 1..self.runs.len())
            .filter(|_| sure(&place))
            .filter(sure)
            .map(|at| &self.runs[at])
            .find(|run| run.end == End::Finished);
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let counts = [
            (
                say("Rows read", "Số hàng đọc"),
                run.rows_read,
                before.and_then(|run| run.rows_read),
            ),
            (
                say("Rows made", "Số hàng tạo ra"),
                run.rows_made,
                before.and_then(|run| run.rows_made),
            ),
        ];
        let counts = counts.into_iter().filter_map(|(title, now, before)| {
            Some((title, rows_words(now, locale)?, change(now, before, locale)))
        });
        counts.collect()
    }

    /// The places in `runs` of those that are shown.
    fn shown(&self) -> Vec<usize> {
        let runs = self.runs.iter().enumerate();
        let runs = runs.filter(|(_, run)| !self.only_problems || Self::troubled(run));
        runs.map(|(at, _)| at).collect()
    }
}

impl Studio {
    /// The page that the view Results shows. Without a run in this window the
    /// earlier ones are all there is.
    pub(super) fn results_page(&self) -> Page {
        let results = self.results.as_ref();
        results.map_or(Page::Earlier, |results| results.page)
    }

    fn run_list_visible(&self) -> bool {
        self.sheet.results && self.results_page() == Page::Earlier
    }

    fn workflow_name(&self) -> String {
        let title = self.document.title();
        run_log::name_of(title.strip_suffix(".lwflow").unwrap_or(&title))
    }

    /// The page opens: read the list, and look again while it is there.
    pub(super) fn visit_run_list(&mut self, cx: &mut Context<Self>) {
        let list = self.run_list.get_or_insert_with(|| RunList::new(cx));
        let visit = Rc::new(());
        list.visit = visit.clone();
        (list.chosen, list.clearing) = (0, false);
        list.view = ListView::Runs;
        if let Some(log) = &self.run_log {
            log.refresh();
        }
        self.read_run_list(cx);
        cx.spawn(async move |this, cx| {
            let mut pause = FIRST_LOOK;
            loop {
                cx.background_executor().timer(pause).await;
                let goes_on = this.update(cx, |studio, cx| {
                    let same = |list: &RunList| Rc::ptr_eq(&list.visit, &visit);
                    let goes_on =
                        studio.run_list.as_ref().is_some_and(same) && studio.run_list_visible();
                    // Under Home or during a run nobody sees the list.
                    if goes_on && !studio.is_covered() && studio.in_memory.is_none() {
                        studio.read_run_list(cx);
                        // The answer is there at the next look.
                        if let Some(log) = &studio.run_log {
                            log.refresh();
                        }
                    }
                    goes_on
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
                // A slow disk has not answered the user yet.
                let current = this.read_with(cx, |studio, _| {
                    let log = studio.run_log.as_ref();
                    log.is_none_or(|log| log.is_current())
                });
                pause = match current {
                    Ok(false) => FIRST_LOOK,
                    _ => LOOK_AGAIN,
                };
            }
        })
        .detach();
    }

    fn read_run_list(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.run_log.as_ref().filter(|_| self.run_list.is_some()) else {
            return;
        };
        // What the user just asked for shows already. The list from before that
        // must not come back until the writing thread has seen it.
        if !log.is_current() {
            return;
        }
        let snapshot = log.snapshot();
        let owner = self.owner();
        let runs = snapshot.runs.into_iter();
        let (runs, sure): (Vec<_>, Vec<_>) = runs
            .filter_map(|run| owner(&run).map(|sure| (run, sure)))
            .unzip();
        drop(owner);
        let Some(list) = self.run_list.as_mut() else {
            return;
        };
        let today = Some(Clock::now().today);
        if *list.runs == *runs
            && *list.sure == *sure
            && list.today == today
            && (list.recording, list.problem) == (snapshot.recording, snapshot.problem)
            && list.unsaved == snapshot.unsaved
        {
            return;
        }
        // The chosen run stays chosen when a newer one comes.
        let chosen = list.shown().get(list.chosen).map(|&at| &list.runs[at]);
        let chosen = chosen.map(|run| run.started);
        (list.runs, list.sure) = (runs.into(), sure.into());
        list.today = today;
        // The choice between all and problems goes with the last run.
        list.only_problems &= !list.runs.is_empty();
        (list.recording, list.problem) = (snapshot.recording, snapshot.problem);
        list.unsaved = snapshot.unsaved;
        let shown = list.shown();
        let place = shown
            .iter()
            .position(|&at| Some(list.runs[at].started) == chosen);
        list.chosen = place.unwrap_or_default();
        if list.view == ListView::Details && place.is_none() {
            list.view = ListView::Runs;
        }
        cx.notify();
    }

    fn open_run_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &mut self.run_list else {
            return;
        };
        list.clearing = false;
        list.view = ListView::Details;
        list.details.set_offset(Default::default());
        window.focus(&list.focus.details, cx);
        cx.notify();
    }

    pub(super) fn dismiss_run_list_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.run_list_visible() {
            return false;
        }
        let Some(list) = self
            .run_list
            .as_mut()
            .filter(|list| list.view != ListView::Runs)
        else {
            return false;
        };
        list.view = ListView::Runs;
        list.scroll
            .scroll_to_item(list.chosen, gpui::ScrollStrategy::Nearest);
        window.focus(&list.focus.list, cx);
        cx.notify();
        true
    }

    fn choose_run(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &mut self.run_list else {
            return;
        };
        list.chosen = at.min(list.shown().len().saturating_sub(1));
        list.scroll
            .scroll_to_item(list.chosen, gpui::ScrollStrategy::Nearest);
        list.details.set_offset(Default::default());
        window.focus(&list.focus.list, cx);
        cx.notify();
    }

    fn run_list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(list) = &self.run_list else {
            return false;
        };
        let at = list.chosen;
        let next = match key {
            "down" => at + 1,
            "up" => at.saturating_sub(1),
            "pagedown" => at + 10,
            "pageup" => at.saturating_sub(10),
            "home" => 0,
            "end" => usize::MAX,
            _ => return false,
        };
        self.choose_run(next, window, cx);
        true
    }

    fn show_problem_runs(&mut self, only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &mut self.run_list else {
            return;
        };
        (list.only_problems, list.chosen) = (only, 0);
        list.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        window.focus(&list.focus.which[usize::from(only)], cx);
        cx.notify();
    }

    fn keep_run_list(&mut self, cx: &mut Context<Self>) {
        let Some((log, list)) = self.run_log.as_ref().zip(self.run_list.as_mut()) else {
            return;
        };
        let Some(on) = list.recording else {
            return;
        };
        // The writing thread says when it could not save this.
        log.set_recording(!on);
        list.recording = Some(!on);
        cx.notify();
    }

    fn ask_to_clear_runs(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &mut self.run_list else {
            return;
        };
        list.clearing = open;
        if list.view == ListView::Settings {
            list.details = ScrollHandle::new();
        }
        let focus = match open {
            // Not the one that removes.
            true => &list.focus.answers[1],
            false => &list.focus.clear,
        };
        window.focus(focus, cx);
        cx.notify();
    }

    fn clear_runs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((log, list)) = self.run_log.as_ref().zip(self.run_list.as_mut()) {
            log.clear();
            (list.runs, list.only_problems) = (Rc::new([]), false);
        }
        self.ask_to_clear_runs(false, window, cx);
        let view = self.run_list.as_ref().map(|list| list.view);
        self.visit_run_list(cx);
        if let (Some(list), Some(view)) = (&mut self.run_list, view) {
            list.view = view;
        }
    }

    /// Escape closes the question first.
    pub(super) fn dismiss_clearing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.run_list.as_ref().is_some_and(|list| list.clearing);
        let open = open && self.run_list_visible();
        if open {
            self.ask_to_clear_runs(false, window, cx);
        }
        open
    }

    /// The view Results opened. Where the list is what it shows, the list has
    /// the keyboard.
    pub(super) fn open_run_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_list_visible() {
            self.visit_run_list(cx);
            // Without a file of runs there is no list to give the keyboard to.
            let alone = self.results.is_none() && self.run_log.is_some();
            if let Some(list) = self.run_list.as_ref().filter(|_| alone) {
                window.focus(&list.focus.list, cx);
            }
        }
    }

    /// Without a run in this window the earlier ones are the whole view.
    pub(in crate::studio) fn has_run_list(&self) -> bool {
        self.run_log.is_some()
    }

    /// The list has a run of this workflow.
    pub(in crate::studio) fn ran_before(&self) -> bool {
        let owner = self.owner();
        let log = self.run_log.as_ref();
        log.is_some_and(|log| log.has(|run| owner(run).is_some()))
    }

    /// Reads the list for a workflow that opens. Its line comes when the
    /// writing thread has answered.
    pub(super) fn look_for_earlier_runs(&self, cx: &mut Context<Self>) {
        let Some(log) = self.run_log.clone() else {
            return;
        };
        log.refresh();
        cx.spawn(async move |this, cx| {
            // A disk that is slower than this shows it with the next change.
            for _ in 0..20 {
                cx.background_executor().timer(FIRST_LOOK).await;
                if log.was_read() {
                    let _ = this.update(cx, |_, cx| cx.notify());
                    break;
                }
            }
        })
        .detach();
    }

    /// The list of earlier runs, also when this workflow has none.
    pub(super) fn open_earlier_runs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_results(window, cx);
        if self.results_sheet().is_some() {
            self.choose_results_page(Page::Earlier, window, cx);
        }
    }

    /// Whether a run is one of this workflow. None: it is not. A run of the
    /// same file in the same place is, and one of this window from before the
    /// workflow had a file: a copy of a file has its name and its ID. A run
    /// keeps the place that it had, so after Save As the earlier ones are of
    /// another file. What only the ID or the name says is `false`, and the list
    /// shows that. Every new workflow has the same name until it is saved, so
    /// the runs of others that never were are not taken for it.
    pub(super) fn owner(&self) -> impl Fn(&Run) -> Option<bool> {
        let name = self.workflow_name();
        let id = self.document.editable().map(|draft| draft.document().id());
        let file = id.zip(self.document.path());
        let place = file.map(|(id, path)| run_log::place_of(id, path));
        move |run| {
            let here = run.place.is_some() && run.place == place;
            if self.own_runs.has(run) {
                return Some(here || run.place.is_none());
            }
            let named = self.document.path().is_some() && run.workflow == name;
            match (&run.flow, file) {
                // Many workflows can have an ID from an example, so the ID
                // alone gives a mark, and never hides a run.
                (Some(flow), Some((id, _))) if flow == id => Some(here),
                (Some(_), Some(_)) => None,
                _ => named.then_some(false),
            }
        }
    }

    pub(in crate::studio) fn run_list_view(
        &self,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let small = small(theme);
        let page = div()
            .id("results-earlier")
            .debug_selector(|| "results-earlier".into())
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0();
        let words = |words: &'static str| {
            div()
                .id("run-list-words")
                .debug_selector(|| "run-list-words".into())
                .role(Role::Status)
                .aria_label(words)
                .p_4()
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let (Some(_), Some(list)) = (&self.run_log, &self.run_list) else {
            return page
                .child(words(say(
                    "Studio cannot keep a list of runs here, because it has no folder for its settings.",
                    "Studio không lưu được danh sách lượt chạy ở đây vì không có thư mục cài đặt.",
                )))
                .into_any_element();
        };
        // A low sheet is for the list. Its storage controls and retention notice
        // remain reachable from the header.
        let room = self.sheet.height.get() as f32 - results_sheet::HEAD;
        let tight = room < LOW;
        let shown = list.shown();
        let chosen = shown.get(list.chosen).copied();
        let retention = say(
            "Kept by name for 90 days on this computer. The rows themselves are not kept.",
            "Được giữ theo tên trong 90 ngày trên máy này. Nội dung các hàng không được lưu.",
        );
        let detail = match list.view {
            ListView::Details => chosen.map(|place| {
                (
                    "run-details-back",
                    self.run_details(list, place, &Clock::now(), theme),
                )
            }),
            ListView::Settings => Some((
                "run-list-settings-back",
                self.run_list_settings(list, retention, theme, cx),
            )),
            ListView::Runs => None,
        };
        if let Some((id, content)) = detail {
            let back = parts
                .button(
                    id,
                    Button::Quiet,
                    if tight {
                        say("Back to runs", "Về lượt chạy")
                    } else {
                        say("Back to runs", "Về danh sách lượt chạy")
                    },
                    None,
                )
                .debug_selector(move || id.into())
                .track_focus(&list.focus.back);
            let back = in_memory_run::pressed(back, cx, |s, w, c| {
                s.dismiss_run_list_page(w, c);
            });
            return page
                .flex_col()
                .when(!list.clearing, |page| {
                    page.child(div().flex().flex_none().px_2().child(back))
                })
                .child(content)
                .into_any_element();
        }
        let problems = list.runs.iter().filter(|run| RunList::troubled(run));
        let problems = problems.count();
        let name = self.document.title();
        let name = name.strip_suffix(".lwflow").unwrap_or(&name);
        let title = match locale {
            Locale::En => format!("Runs of {name}"),
            Locale::Vi => format!("Các lượt chạy của {name}"),
        };
        let which = [
            ("run-list-all", say("All", "Tất cả"), list.runs.len()),
            ("run-list-problems", say("Problems", "Có vấn đề"), problems),
        ];
        let which = which
            .into_iter()
            .enumerate()
            .map(|(at, (id, name, count))| {
                let only = at == 1;
                let count = locale.quantity(count);
                let selected = list.only_problems == only;
                let choice = if tight && width < WITH_ROWS {
                    let (label, full_name, count_id) = if only {
                        (
                            say("Issues", "Vấn đề"),
                            say("Runs with problems", "Lượt chạy có vấn đề"),
                            "run-list-problems-count",
                        )
                    } else {
                        (
                            name,
                            say("All runs", "Tất cả lượt chạy"),
                            "run-list-all-count",
                        )
                    };
                    parts
                        .segment(id, label, selected)
                        .aria_label(format!("{label} {count}, {full_name}"))
                        .flex_auto()
                        .gap(px(2.))
                        .px(px(2.))
                        .text_size(px(metrics::CAPTION))
                        .child(
                            div()
                                .debug_selector(move || count_id.into())
                                .flex_none()
                                .child(count),
                        )
                } else {
                    parts
                        .segment(id, format!("{name} {count}"), selected)
                        .flex_none()
                };
                choice
                    .debug_selector(move || id.into())
                    .key_context("ActivateChoice")
                    .track_focus(&list.focus.which[at])
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.show_problem_runs(only, w, c)
                    }))
                    .on_click(cx.listener(move |s, _, w, c| s.show_problem_runs(only, w, c)))
            });
        let mut filters = (!list.runs.is_empty()).then(|| {
            parts
                .segments("run-list-which", say("Which runs", "Lượt chạy nào"))
                .flex_none()
                .when(tight, |filters| filters.gap(px(2.)).p(px(2.)))
                .children(which)
        });
        let narrow = width < WITH_ROWS;
        let head = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_2()
            .px_4()
            .py_3()
            .when(narrow, |head| head.py_1().px_2())
            .when(tight, |head| head.px_1())
            .when(!tight || list.runs.is_empty(), |head| {
                head.child(
                    div()
                        .flex_1()
                        .min_w(px(if narrow { 0. } else { 220. }))
                        .child(
                            div()
                                .id("run-list-title")
                                .role(Role::Heading)
                                .aria_label(title.clone())
                                .truncate()
                                .text_size(px(metrics::TITLE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .when(!narrow, |column| column.child(small(retention.into()))),
                )
            })
            .children(filters.take_if(|_| !tight || shown.is_empty()))
            .when(tight && shown.is_empty(), |head| {
                head.child(self.run_list_settings_button(list, theme, cx))
            });
        let head = (!tight || shown.is_empty()).then_some(head);
        let why = chosen.and_then(|at| where_and_why(&list.runs[at], locale));
        // With the side panels docked, even a large window can have a
        // narrow results column. Keep comparisons available below the list.
        let comparison = why.is_none();
        let why = why.map(|lines| lines.join(". ")).or_else(|| {
            let counts = list.row_counts(chosen?, locale);
            // Lead with output on narrow screens where only one line fits.
            let changes = counts
                .into_iter()
                .rev()
                .filter_map(|(title, rows, delta)| Some(format!("{title}: {rows} ({})", delta?)))
                .collect::<Vec<_>>();
            (!changes.is_empty()).then(|| changes.join(" · "))
        });
        let body = if shown.is_empty() {
            // The keyboard has a place here before the first run is listed.
            words(match (list.recording, list.only_problems) {
                // What is wrong with it stands under the list.
                (None, _) if list.problem.is_some() => {
                    say("The list cannot be shown.", "Chưa hiện được danh sách.")
                }
                (None, _) => {
                    say("Reading the list…", "Đang đọc danh sách…")
                }
                (_, true) => say("No run had a problem.", "Không lượt chạy nào có vấn đề."),
                (Some(false), _) => say(
                    "The list is off, so no runs are added to it.",
                    "Danh sách đang tắt nên không ghi thêm lượt chạy nào.",
                ),
                _ => say(
                    "No run of this workflow is in the list. The next one is added when it ends.",
                    "Danh sách chưa có lượt chạy nào của quy trình này. Lượt chạy tới sẽ được thêm khi kết thúc.",
                ),
            })
            .track_focus(&list.focus.list)
            .focus_visible(move |area| theme.focus_ring(area))
            .flex_1()
            .into_any_element()
        } else {
            let rows = self.run_rows(list, shown, width, tight, theme, cx);
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                // Before the rows for the keyboard, and in the line above them.
                .children(filters.map(|which| which.absolute().top_0().left(px(6.))))
                .child(rows)
                .into_any_element()
        };
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(head)
            .when(narrow && !tight, |main| {
                let brief = say(
                    "Kept by name on this device for 90 days. No row data.",
                    "Lưu theo tên 90 ngày trên máy này. Không lưu nội dung hàng.",
                );
                main.child(small(brief.into()).px_2().flex_none())
            })
            .child(body)
            .children(why.filter(|_| room >= LOWEST).map(|why| {
                small(why.clone().into())
                    .id("run-list-why")
                    .debug_selector(|| "run-list-why".into())
                    .role(Role::Status)
                    .when(narrow, |line| {
                        line.when_else(
                            comparison,
                            |line| line.truncate(),
                            |line| line.line_clamp(2),
                        )
                        .tooltip(commands::tip(theme, &why))
                    })
                    .aria_label(why)
                    .flex_none()
                    .px_4()
                    .py_2()
                    .when(narrow, |line| line.px_2().py_1())
                    .border_t_1()
                    .border_color(rgb(theme.border))
            }))
            .when(!tight, |main| {
                main.child(
                    self.run_list_foot(list, width < WITH_SEPARATE_TIMESTAMP, theme, cx)
                        .when(narrow, |foot| foot.px_2().py_1()),
                )
            });
        page.child(main).into_any_element()
    }

    fn run_rows(
        &self,
        list: &RunList,
        shown: Vec<usize>,
        width: f32,
        // The line above the rows says which runs these are, not what the
        // columns are.
        low: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let tight = low && width < WITH_ROWS;
        let files = width >= WITH_FILES;
        let with_time = width >= WITH_TIME;
        let counts = width >= WITH_COUNTS;
        let end = if low { DETAILS_LOW } else { DETAILS };
        let compact = width < WITH_SEPARATE_TIMESTAMP;
        let cell = |width: f32| div().flex_none().w(px(width)).truncate();
        let number = move |width: f32| cell(width).text_right();
        let parts = Parts::new(theme, Density::Compact);
        let details = parts
            .button(
                "run-list-details",
                Button::Quiet,
                say("Details", "Chi tiết"),
                None,
            )
            .debug_selector(|| "run-list-details".into())
            .track_focus(&list.focus.open_details);
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(parts.height() + 2.))
            .px_4()
            .border_b_1()
            .border_color(rgb(theme.border))
            .when(!low, |row| row.bg(rgb(theme.panel)))
            .text_size(px(metrics::CAPTION))
            .font_weight(FontWeight::SEMIBOLD)
            .when(compact, |row| row.px_2().gap_2())
            .when(compact && !tight, |row| {
                row.child(
                    div()
                        .w(px(64.))
                        .min_w_0()
                        .truncate()
                        .child(say("When", "Thời điểm")),
                )
            })
            .when(!compact && !low, |row| {
                row.child(cell(84.).child(say("Day", "Ngày")))
                    .child(cell(76.).child(say("Time", "Giờ")))
            })
            .when(low, |row| row.child(div().flex_1()))
            .when(!low, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(say("How it ended", "Kết thúc")),
                )
            })
            .when(files, |row| row.child(cell(200.).child(say("File", "Tệp"))))
            .when(counts, |row| {
                row.child(number(84.).child(say("Rows read", "Hàng đọc")))
                    .child(number(84.).child(say("Rows made", "Hàng ra")))
            })
            .when(with_time, |row| {
                row.child(
                    number(84.)
                        .debug_selector(|| "run-list-took".into())
                        .child(say("Took", "Chạy trong")),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .when(counts, |cell| cell.w(px(end)))
                    .child(in_memory_run::pressed(
                        details.flex_none(),
                        cx,
                        Self::open_run_details,
                    ))
                    .when(low, |cell| {
                        cell.child(self.run_list_settings_button(list, theme, cx))
                    }),
            );
        let (runs, chosen) = (list.runs.clone(), list.chosen);
        let sure = list.sure.clone();
        let count = shown.len();
        let rows = move |range: Range<usize>, _: &mut Window, cx: &mut Context<Self>| {
            let clock = Clock::now();
            let day_of = |at: usize| clock.words(runs[shown[at]].started, locale).0;
            range
                .map(|at| {
                    let run = &runs[shown[at]];
                    let by_name = !sure[shown[at]];
                    let (day, time) = clock.words(run.started, locale);
                    let (icon, tone, words) = ended(run, locale, theme);
                    let took = took_words(run.duration, locale);
                    let file = file_words(run, locale);
                    let read = rows_words(run.rows_read, locale);
                    let made = rows_words(run.rows_made, locale);
                    let mut name = format!("{day}, {time}. {words}. {took}");
                    let rows_of = |rows: Option<u64>, en, vi| {
                        let rows = row_words(usize::try_from(rows?).ok()?, locale);
                        Some(format!("{rows} {}", locale.label(Msg::Source(en, vi))))
                    };
                    let facts = [
                        (!file.is_empty()).then(|| file.clone()),
                        rows_of(run.rows_read, "read", "đọc"),
                        rows_of(run.rows_made, "made", "tạo ra"),
                    ];
                    for fact in facts.into_iter().flatten() {
                        name.push_str(". ");
                        name.push_str(&fact);
                    }
                    if by_name {
                        name.push_str(". ");
                        name.push_str(locale.label(ONLY_BY_NAME));
                    }
                    // A day is said once, above its runs.
                    let first = at == 0 || day_of(at - 1) != day;
                    let on = at == chosen;
                    div()
                        .id(("run-list-row", at))
                        .debug_selector(move || format!("run-list-row-{at}"))
                        .role(Role::ListItem)
                        .when(tight, |row| row.tooltip(rail::status_tip(theme, &name)))
                        .aria_label(name)
                        .aria_selected(on)
                        .aria_position_in_set(at + 1)
                        .aria_size_of_set(count)
                        .flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .h(px(ROW))
                        .px_4()
                        .border_b_1()
                        .border_color(rgb(theme.border))
                        .hover(move |row| {
                            row.bg(rgb(if on { theme.selection } else { theme.hover }))
                        })
                        .when(on, |row| {
                            row.bg(rgb(theme.selection)).aria_active_descendant()
                        })
                        .when(compact, |row| row.px_2().gap_2())
                        .when(compact && !tight, |row| {
                            row.child(
                                cell(64.)
                                    .text_size(px(metrics::CAPTION))
                                    .line_height(px(metrics::CAPTION_LINE))
                                    .child(div().truncate().when(first, |day_line| {
                                        day_line
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(day.clone())
                                    }))
                                    .child(div().truncate().child(time.clone())),
                            )
                        })
                        .when(!compact, |row| {
                            row.child(cell(84.).when(first, |cell| {
                                cell.font_weight(FontWeight::SEMIBOLD).child(day.clone())
                            }))
                            .child(cell(76.).child(time.clone()))
                        })
                        .child(
                            div()
                                .debug_selector(move || format!("run-list-ended-{at}"))
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(icon.glyph(tone).flex_none())
                                .child(
                                    div()
                                        .min_w_0()
                                        .when(tight, |labels| {
                                            labels.child(
                                                small(theme)(format!("{day} · {time}").into())
                                                    .truncate(),
                                            )
                                        })
                                        .child(div().truncate().child(words)),
                                )
                                .when(by_name, |ended| {
                                    ended.child(
                                        div()
                                            .id(("run-list-by-name", at))
                                            .debug_selector(move || {
                                                format!("run-list-by-name-{at}")
                                            })
                                            .flex_none()
                                            .tooltip(rail::status_tip(
                                                theme,
                                                locale.label(ONLY_BY_NAME),
                                            ))
                                            .child(Icon::Info.glyph(theme.muted)),
                                    )
                                }),
                        )
                        .when(files, |row| row.child(cell(200.).child(file)))
                        .when(counts, |row| {
                            row.child(number(84.).children(read))
                                .child(number(84.).children(made))
                        })
                        .when(with_time, |row| {
                            row.child(
                                number(84.)
                                    .debug_selector(move || format!("run-list-took-{at}"))
                                    .text_color(rgb(theme.muted))
                                    .child(took),
                            )
                        })
                        .when(counts, |row| row.child(cell(end)))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .on_click(cx.listener(move |s, _, w, c| s.choose_run(at, w, c)))
                })
                .collect()
        };
        div()
            .id("run-list")
            .debug_selector(|| "run-list".into())
            .role(Role::List)
            .aria_label(say("Earlier runs", "Lượt chạy trước"))
            .track_focus(&list.focus.list)
            .focus_visible(move |list| theme.focus_ring(list))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mx_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            .overflow_hidden()
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers == Modifiers::default()
                    && s.run_list_key(&event.keystroke.key, w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .child(header)
            .child(
                uniform_list(
                    "run-list-rows",
                    count,
                    cx.processor(move |_, range, w, c| rows(range, w, c)),
                )
                .track_scroll(&list.scroll)
                .flex_1()
                .min_h_0(),
            )
    }

    fn run_list_settings_button(
        &self,
        list: &RunList,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self
            .locale
            .label(Msg::Source("Run history settings", "Cài đặt lịch sử chạy"));
        let button = Parts::new(theme, Density::Compact)
            .button(
                "run-list-settings",
                Button::Icon,
                label,
                Some(Icon::Settings),
            )
            .debug_selector(|| "run-list-settings".into())
            .tooltip(rail::status_tip(theme, label))
            .track_focus(&list.focus.settings)
            .flex_none();
        in_memory_run::pressed(button, cx, |s, w, c| {
            if let Some(list) = &mut s.run_list {
                list.view = ListView::Settings;
                list.details.set_offset(Default::default());
                if list.settings_focus.is_none() {
                    let focuses = [&list.focus.keep, &list.focus.clear];
                    list.settings_focus = Some(std::array::from_fn(|at| {
                        c.on_focus_in(focuses[at], w, move |studio, w, _| {
                            studio.reveal_run_list_setting(at, w);
                        })
                    }));
                }
                w.focus(&list.focus.back, c);
                c.notify();
            }
        })
    }

    fn reveal_run_list_setting(&self, at: usize, window: &mut Window) {
        let Some(list) = &self.run_list else { return };
        if list.view == ListView::Settings
            && !list.clearing
            && let Some(bounds) = list.settings_bounds[at].get()
        {
            let before = list.details.offset();
            Self::scroll_to_control(&list.details, bounds, window);
            if list.details.offset() != before {
                // The focus listener runs at the end of a draw.
                window.on_next_frame(|w, _| w.refresh());
            }
        }
    }

    fn measure_run_list_setting(bounds: SettingBounds) -> impl IntoElement {
        canvas(
            move |current, _, _| {
                // Include the border and the focus shadow outside the canvas.
                bounds.set(Some(current.dilate(px(1. + metrics::FOCUS * 2.))));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn run_list_settings(
        &self,
        list: &RunList,
        retention: &'static str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("run-list-storage")
            .debug_selector(|| "run-list-storage".into())
            .role(Role::Group)
            .aria_label(
                self.locale
                    .label(Msg::Source("Run history settings", "Cài đặt lịch sử chạy")),
            )
            .aria_keyshortcuts("PageUp PageDown Home End")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&list.details)
            .on_key_down({
                let scroll = list.details.clone();
                move |event, w, c| {
                    if event.keystroke.modifiers == Modifiers::default()
                        && run_results::scroll_reading(&scroll, &event.keystroke.key, w)
                    {
                        c.stop_propagation();
                    }
                }
            })
            .child(self.run_list_foot(list, true, theme, cx).px_2().py_1())
            .when(!list.clearing, |settings| {
                settings.child(
                    small(theme)(retention.into())
                        .id("run-list-retention")
                        .debug_selector(|| "run-list-retention".into())
                        .role(Role::Note)
                        .aria_label(retention)
                        .px_2()
                        .pb_2()
                        .flex_none(),
                )
            })
    }

    /// The list goes on or off here, and here it is removed.
    fn run_list_foot(
        &self,
        list: &RunList,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let foot = div()
            .id("run-list-foot")
            .debug_selector(|| "run-list-foot".into())
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(rgb(theme.border));
        if list.clearing {
            let question = say(
                "Remove the runs of all workflows from this computer? This cannot be undone.",
                "Xóa lượt chạy của mọi quy trình khỏi máy này? Không thể hoàn tác.",
            );
            let answer = |id: &'static str, kind, words: &'static str, focus: &FocusHandle| {
                parts
                    .button(id, kind, words, None)
                    .debug_selector(move || id.into())
                    .when_else(
                        list.view == ListView::Settings,
                        |button| button.flex_1().px_1(),
                        |button| button.flex_none(),
                    )
                    .track_focus(focus)
            };
            let [yes, no] = &list.focus.answers;
            return foot
                .child(
                    div()
                        .id("run-list-question")
                        .debug_selector(|| "run-list-question".into())
                        .role(Role::Alert)
                        .aria_label(question)
                        .when_else(
                            compact,
                            |question| question.w_full().flex_none().min_w_0(),
                            |question| question.flex_1().min_w(px(220.)),
                        )
                        .whitespace_normal()
                        .child(question),
                )
                .child(
                    answer(
                        "run-list-remove",
                        Button::Secondary,
                        say("Remove", "Xóa"),
                        yes,
                    )
                    .on_click(cx.listener(|s, _, w, c| s.clear_runs(w, c))),
                )
                .child(
                    answer(
                        "run-list-remain",
                        Button::Secondary,
                        locale.label(Msg::Cancel),
                        no,
                    )
                    .on_click(cx.listener(|s, _, w, c| s.ask_to_clear_runs(false, w, c))),
                );
        }
        foot.child(
            div()
                .flex()
                .flex_1()
                .flex_wrap()
                .items_center()
                .gap_2()
                .map(|controls| {
                    if list.view == ListView::Settings {
                        controls.w_full().min_w_0().flex_none()
                    } else {
                        controls.min_w(px(if compact { 148. } else { 180. }))
                    }
                })
                // Until the file is read, nobody knows whether it is on.
                .children(list.recording.map(|on| {
                    let label = if list.view == ListView::Settings {
                        say("Keep history", "Lưu lịch sử")
                    } else {
                        say("Keep a list of runs", "Lưu danh sách lượt chạy")
                    };
                    parts
                        .check("run-list-keep", label, on)
                        .debug_selector(|| "run-list-keep".into())
                        .flex_none()
                        .max_w_full()
                        .when(list.view == ListView::Settings, |button| {
                            button.relative().child(Self::measure_run_list_setting(
                                list.settings_bounds[0].clone(),
                            ))
                        })
                        // A click comes when the key is let go: once, however
                        // long it was held. The same holds for the ones below.
                        .track_focus(&list.focus.keep)
                        .on_click(cx.listener(|s, _, _, c| s.keep_run_list(c)))
                }))
                .children(list.problem.map(|problem| {
                    let words = not_yet(list.unsaved, locale).into_iter();
                    let words = words.chain([trouble(problem, locale)]);
                    let words = SharedString::from(words.collect::<Vec<_>>().join(" "));
                    small(theme)(words.clone())
                        .id("run-list-trouble")
                        .debug_selector(|| "run-list-trouble".into())
                        .role(Role::Status)
                        .aria_label(words)
                        .text_color(rgb(theme.danger))
                })),
        )
        .child(
            parts
                .button(
                    "run-list-clear",
                    Button::Quiet,
                    say("Remove the list…", "Xóa danh sách…"),
                    None,
                )
                .debug_selector(|| "run-list-clear".into())
                .flex_none()
                .when(list.view == ListView::Settings, |button| {
                    button.min_w_0().max_w_full().px_2().relative().child(
                        Self::measure_run_list_setting(list.settings_bounds[1].clone()),
                    )
                })
                .track_focus(&list.focus.clear)
                .on_click(cx.listener(|s, _, w, c| s.ask_to_clear_runs(true, w, c))),
        )
    }

    /// More about the chosen run, in the same dock as the list.
    fn run_details(
        &self,
        list: &RunList,
        place: usize,
        clock: &Clock,
        theme: Theme,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let run = &list.runs[place];
        let (day, time) = clock.words(run.started, locale);
        let (icon, tone, words) = ended(run, locale, theme);
        let took = took_words(run.duration, locale);
        // One thing for a screen reader, which reads it from the top.
        let mut spoken = vec![format!("{day}, {time}"), format!("{words}, {took}")];
        let line = |words: String| div().whitespace_normal().child(words);
        let small = small(theme);
        let block = |title: &'static str| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .child(parts.caption(title).font_weight(FontWeight::SEMIBOLD))
        };
        let counts = list.row_counts(place, locale);
        let files = &run.files;
        let more = (files.more > 0).then(|| {
            let more = locale.quantity(files.more as usize);
            match locale {
                Locale::En => format!("and {more} more"),
                Locale::Vi => format!("và {more} tệp nữa"),
            }
        });
        let folder = files
            .folder
            .then(|| say("Files in a folder", "Các tệp trong một thư mục").to_owned());
        let names = files.names.iter().cloned().chain(more).chain(folder);
        let names: Vec<_> = names.collect();
        let why = where_and_why(run, locale);
        spoken.extend(why.iter().flatten().chain(&names).cloned());
        for (title, rows, change) in &counts {
            spoken.push(format!("{title}: {rows}"));
            spoken.extend(change.clone());
        }
        let by_name = (!list.sure[place]).then(|| locale.label(ONLY_BY_NAME));
        spoken.extend(by_name.map(str::to_owned));
        let name = spoken[0].clone();
        div()
            .id("run-details")
            .debug_selector(|| "run-details".into())
            .track_focus(&list.focus.details)
            .focus_visible(move |area| theme.focus_ring(area))
            .aria_keyshortcuts("PageUp PageDown Home End")
            .track_scroll(&list.details)
            .on_key_down({
                let scroll = list.details.clone();
                move |event, w, c| {
                    if event.keystroke.modifiers == Modifiers::default()
                        && run_results::scroll_reading(&scroll, &event.keystroke.key, w)
                    {
                        c.stop_propagation();
                    }
                }
            })
            .role(Role::Group)
            .aria_label(spoken.join(". "))
            .flex()
            .flex_col()
            .flex_1()
            .gap_4()
            .min_w_0()
            .min_h_0()
            .p_3()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(run_rows::disc(icon, tone))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(metrics::TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(parts.note(format!("{words}, {took}"))),
                    ),
            )
            .children(why.map(|why| {
                block(say("Where and why", "Ở đâu và vì sao")).children(why.into_iter().map(line))
            }))
            .when(!names.is_empty(), |view| {
                view.child(
                    block(say("Files", "Tệp")).children(names.into_iter().enumerate().map(
                        |(at, name)| {
                            line(name).debug_selector(move || format!("run-details-file-{at}"))
                        },
                    )),
                )
            })
            .children(counts.into_iter().map(|(title, rows, change)| {
                let change = change.map(|change| small(change.into()));
                let rows = line(rows).debug_selector(|| "run-details-made".into());
                block(title).child(rows).children(change)
            }))
            .children(by_name.map(|words| {
                small(words.into())
                    .flex_none()
                    .whitespace_normal()
                    .debug_selector(|| "run-details-by-name".into())
            }))
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "run_list_test.rs"]
mod tests;
