//! What Home says about a workflow: how its last run went, as far as that is
//! certain, and what stands in its way.
use super::sketch::{Sketch, Went};
use super::*;
use crate::run_log::{End, Error, Run, place_of};
use results::row_words;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

pub(super) const FIND: Msg = Msg::Source("Locate…", "Tìm lại tệp…");
pub(super) const FORGET: Msg = Msg::Source("Remove from this list", "Bỏ khỏi danh sách này");
const BROKEN: Msg = Msg::Source("Can't be opened", "Không mở được");
const LOOK_ONLY: Msg = Msg::Source("Can only be viewed", "Chỉ xem được");
const GONE: Msg = Msg::Source("File not found", "Không tìm thấy tệp");
const UNSAVED: Msg = Msg::Source("Open now, not saved", "Đang mở, chưa lưu");
const CHANGED: Msg = Msg::Source("Open now, unsaved changes", "Đang mở, có thay đổi chưa lưu");
const NEVER: Msg = Msg::Source("Not run yet", "Chưa chạy lần nào");
const OFF: Msg = Msg::Source("The list of runs is off", "Danh sách lượt chạy đang tắt");
const NO_LIST: Msg = Msg::Source(
    "The list of runs is not available",
    "Không đọc được danh sách lượt chạy",
);

/// What the list of runs can say. Only one that is kept can say that there was
/// no run, and that no newer one is missing in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum History {
    Reading,
    Kept,
    Off,
    Unknown,
}

/// Whether the workflow is what ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Version {
    Same,
    Changed,
    /// The entry does not say what ran.
    Unknown,
}

impl Version {
    fn of(run: &Run, now: Option<u64>, history: History) -> Self {
        match run.body.zip(now).filter(|_| history == History::Kept) {
            Some((ran, now)) if ran == now => Self::Same,
            Some(_) => Self::Changed,
            None => Self::Unknown,
        }
    }
}

/// A workflow of the list, with what is known about it.
pub(super) struct Known {
    pub(super) row: Row,
    pub(super) name: String,
    /// Two files of one name are told apart by their folders.
    pub(super) folder: Option<String>,
    pub(super) state: State,
    /// Its steps are known, and not only its name.
    pub(super) read: bool,
    pub(super) sketch: Arc<Sketch>,
    /// What a press on the card is about.
    pub(super) seen: Seen,
    /// The last run that is certain to be one of this file.
    pub(super) run: Option<Run>,
    /// Only of what ran can the run stand on the picture and be told in full.
    version: Version,
    /// The step at which the last run stopped, when that is certain.
    step: Option<Id>,
    /// One line on how it stands.
    pub(super) line: String,
}

impl Known {
    pub(super) fn went(&self) -> Went {
        match &self.run {
            Some(run) if self.version != Version::Same || run.pending.is_some() => Went::Unknown,
            Some(run) if is_through(run) => Went::Through,
            Some(run) => (run.step.as_ref()).map_or(Went::Unknown, |step| Went::To(step.number)),
            None => Went::Unknown,
        }
    }

    /// Its last run ended in an error, and it is still the same workflow.
    pub(super) fn failed(&self) -> bool {
        self.is_what_ran() && self.run.as_ref().is_some_and(is_failed)
    }

    fn is_what_ran(&self) -> bool {
        self.version == Version::Same && !self.lost()
    }

    /// A card stays the card of its workflow when the order changes. The number
    /// stands for its path, which a screen reader could read out.
    pub(super) fn id(&self) -> ElementId {
        let mut hash = DefaultHasher::new();
        self.row.hash(&mut hash);
        ("home-row", hash.finish()).into()
    }

    /// There is no workflow to show, only the name and what can be done.
    pub(super) fn lost(&self) -> bool {
        matches!(self.state, State::Missing | State::Broken)
    }

    pub(super) fn can_run(&self) -> bool {
        self.state == State::Fine && (self.row == Row::Open || self.seen.body.is_some())
    }

    /// The place of the step at which the last run stopped, and the step.
    pub(super) fn stopped(&self) -> Option<(u32, Option<Id>)> {
        match self.went() {
            Went::To(step) => Some((step, self.step.clone())),
            _ => None,
        }
    }

    /// The name, how the last run ended and how many steps, as one sentence.
    pub(super) fn sentence(&self, locale: Locale) -> String {
        let steps = match (self.sketch.steps as usize, locale) {
            (0, _) => None,
            (1, Locale::En) => Some("1 step".to_owned()),
            (steps, Locale::En) => Some(format!("{} steps", locale.quantity(steps))),
            (steps, Locale::Vi) => Some(format!("{} bước", locale.quantity(steps))),
        };
        let parts = [
            Some(self.name.clone()),
            self.folder.clone(),
            Some(self.line.clone()),
            steps,
        ];
        let parts: Vec<_> = { parts.into_iter().flatten() }
            .filter(|part| !part.is_empty())
            .collect();
        parts.join(", ")
    }

    /// The column that was missing: the one at this place of the step that
    /// stopped, from 0. Its name comes from the workflow and never from the list
    /// of runs, so only while the workflow is what ran.
    pub(super) fn column_at(&self, place: Option<usize>) -> Option<&str> {
        self.sketch.column_of(self.stopped()?.0, place?)
    }

    /// What was wrong there, with the name of the step.
    pub(super) fn why(&self, locale: Locale) -> Option<String> {
        let run = self.run.as_ref().filter(|_| self.failed())?;
        let error = run.error?;
        let name = { run.step.as_ref() }.map(|step| {
            // The name of today, which the picture has too.
            let now = self.sketch.name_of(step.number);
            now.unwrap_or(&step.name).to_owned()
        });
        // The list of runs says no place yet, so the sentence stays general.
        let column = self.column_at(None);
        Some(match name {
            Some(name) => named(&name, error, column, &run.files.names, locale),
            None => run_list::reason(error, locale).to_owned(),
        })
    }
}

/// One that still goes in another window is in the list as failed until it
/// ends, so that nothing is lost when its window is.
fn is_failed(run: &Run) -> bool {
    run.end == End::Failed && run.pending.is_none()
}

fn is_through(run: &Run) -> bool {
    matches!(run.end, End::Finished | End::FinishedAfterErrors)
}

/// The list of runs keeps the kind of an error and no name of a table.
pub(super) fn named(
    step: &str,
    error: Error,
    column: Option<&str>,
    files: &[String],
    locale: Locale,
) -> String {
    let vi = locale == Locale::Vi;
    if let (Error::Column, Some(column)) = (error, column) {
        return match vi {
            true => format!("{step} cần cột {column}."),
            false => format!("{step} needs the column {column}."),
        };
    }
    match (error, files) {
        (Error::Column, _) if vi => {
            format!("{step} cần một cột mà bảng không có, hoặc có hai lần.")
        }
        (Error::Column, _) => {
            format!("{step} needs a column that the table does not have, or has twice.")
        }
        (Error::Cell, _) if vi => format!("{step} cần số hoặc ngày, nhưng một ô không phải vậy."),
        (Error::Cell, _) => format!("{step} needs a number or a date, and one cell is neither."),
        (Error::File, [file]) if vi => format!("{step} không đọc được {file}."),
        (Error::File, [file]) => format!("{step} could not read {file}."),
        (Error::File, _) if vi => format!("{step} không đọc được một tệp."),
        (Error::File, _) => format!("{step} could not read a file."),
        (Error::FileTooLarge, [file]) if vi => format!("{file} quá lớn cho {step}."),
        (Error::FileTooLarge, [file]) => format!("{file} is too large for {step}."),
        (Error::RepeatedKey, _) if vi => {
            format!("{step} gặp hai hàng có cùng một giá trị ở nơi chỉ được có một.")
        }
        (Error::RepeatedKey, _) => {
            format!("{step} found the same value in two rows where only one may have it.")
        }
        (Error::Step, _) if vi => format!("{step} chưa chạy được với cài đặt hiện tại."),
        (Error::Step, _) => format!("{step} cannot run with the settings that it has."),
        _ => run_list::reason(error, locale).to_owned(),
    }
}

impl Studio {
    fn home_runs(&self) -> (Vec<Run>, History) {
        let Some(log) = &self.run_log else {
            return (Vec::new(), History::Unknown);
        };
        let log = log.snapshot();
        let history = match (log.recording, log.problem) {
            (Some(true), _) => History::Kept,
            (Some(false), _) => History::Off,
            (None, None) => History::Reading,
            (None, Some(_)) => History::Unknown,
        };
        (log.runs, history)
    }

    /// The last run of the workflow with this ID in this place. A run of the
    /// same file in the same place is certain, and for the open workflow what
    /// its own list says.
    fn last_run_of<'a>(&self, row: &Row, flow: Option<&Id>, runs: &'a [Run]) -> Option<&'a Run> {
        match row {
            Row::Open => {
                let owner = self.owner();
                runs.iter().find(|run| owner(run) == Some(true))
            }
            Row::File(path) => {
                let place = place_of(flow?, path);
                runs.iter().find(|run| run.place == Some(place))
            }
        }
    }

    /// What stands first: the rows whose last run failed. Of a file that was
    /// not looked at yet the list of runs alone says it. The card says nothing
    /// before the file was read.
    pub(super) fn home_troubles(&self) -> Vec<Row> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        let (runs, history) = self.home_runs();
        let clock = run_list::Clock::now();
        let failed = |row: &Row| match row {
            Row::File(path) if !home.facts.contains_key(path) => {
                let last = runs.iter().find(|run| {
                    let flow = run.flow.as_ref();
                    run.place.is_some() && flow.map(|flow| place_of(flow, path)) == run.place
                });
                history == History::Kept && last.is_some_and(is_failed)
            }
            _ => { self.known_row(home, row.clone(), &runs, history, &clock) }.failed(),
        };
        { self.home_order("").into_iter() }.filter(failed).collect()
    }

    pub(super) fn known(&self, home: &Home, rows: Vec<Row>) -> Vec<Known> {
        let (runs, history) = self.home_runs();
        let clock = run_list::Clock::now();
        rows.into_iter()
            .map(|row| self.known_row(home, row, &runs, history, &clock))
            .collect()
    }

    fn known_row(
        &self,
        home: &Home,
        row: Row,
        runs: &[Run],
        history: History,
        clock: &run_list::Clock,
    ) -> Known {
        let path = match &row {
            Row::Open => self.document.path(),
            Row::File(path) => Some(path.as_path()),
        };
        // What is open is known better than what lies on the disk.
        let fact = match &row {
            Row::Open => home.open.as_ref(),
            Row::File(path) => home.facts.get(path),
        };
        let seen = fact.map(|fact| fact.seen.clone()).unwrap_or_default();
        let run = self.last_run_of(&row, seen.flow.as_ref(), runs).cloned();
        let step = { run.as_ref().and_then(|run| run.step.as_ref()) }
            .and_then(|step| (step.number as usize).checked_sub(1))
            .and_then(|at| fact?.steps.get(at).cloned());
        let version =
            { run.as_ref() }.map_or(Version::Unknown, |run| Version::of(run, seen.body, history));
        let mut known = Known {
            name: self.row_name(&row),
            folder: path
                .and_then(|path| {
                    workflow_manager::duplicate_recent_folder(path, &self.recent_workflows)
                })
                .map(|folder| folder.to_string()),
            state: fact.map(|fact| fact.state).unwrap_or_default(),
            read: fact.is_some(),
            sketch: fact.map(|fact| fact.sketch.clone()).unwrap_or_default(),
            seen,
            run,
            version,
            step,
            line: String::new(),
            row,
        };
        known.line = self.line_of(&known, fact, history, clock);
        known
    }

    fn line_of(
        &self,
        known: &Known,
        fact: Option<&Fact>,
        history: History,
        clock: &run_list::Clock,
    ) -> String {
        let locale = self.locale;
        let label = |text: Msg| locale.label(text).to_owned();
        match (known.state, &known.row) {
            (State::Missing, _) => return label(GONE),
            (State::Broken, _) => return label(BROKEN),
            (State::ReadOnly, _) => return label(LOOK_ONLY),
            (State::Fine, Row::Open) if self.document.path().is_none() => return label(UNSAVED),
            (State::Fine, Row::Open) if self.document.editable().is_some_and(Draft::is_dirty) => {
                return label(CHANGED);
            }
            _ => {}
        }
        // Nothing is said of a run before it is known which workflow this is.
        let Some(fact) = fact.filter(|_| history != History::Reading) else {
            return String::new();
        };
        let Some(run) = &known.run else {
            let edited = fact.edited.map(|edited| {
                let ago = workflow_manager::RecentHistory::elapsed_label(
                    locale,
                    edited,
                    preferences::now(),
                );
                let mut letters = ago.chars();
                let ago = letters.next().map_or_else(String::new, |first| {
                    first.to_lowercase().chain(letters).collect()
                });
                format!(", {} {ago}", label(Msg::Source("edited", "sửa")))
            });
            return label(no_run(history)) + &edited.unwrap_or_default();
        };
        run_words(run, known.version, clock, locale)
    }

    /// How the last run of the open workflow went, in the words of its card on
    /// Home. It is one of this file, in this place.
    pub(in crate::studio) fn last_run_told(&self) -> Option<String> {
        let (runs, history) = self.home_runs();
        let run = self.last_run_of(&Row::Open, None, &runs)?;
        let version = Version::of(run, self.body_now(), history);
        let clock = run_list::Clock::now();
        Some(run_words(run, version, &clock, self.locale))
    }

    /// The words for a workflow of which the list has no run, when it cannot be
    /// said that there was none.
    pub(in crate::studio) fn no_run_told(&self) -> Option<Msg> {
        self.document.path()?;
        let history = self.home_runs().1;
        (history != History::Kept).then(|| no_run(history))
    }

    /// The fingerprint of the open workflow, once for each version.
    fn body_now(&self) -> Option<u64> {
        let pin = DraftPin::current(self)?;
        let mut seen = self.body_seen.borrow_mut();
        if let Some((_, body)) = seen.as_ref().filter(|(of, _)| of.same_steps(self)) {
            return *body;
        }
        let wire = { self.document.editable()? }.portable_test_wire().ok();
        let body = wire.and_then(|wire| crate::run_log::body_of(&wire));
        *seen = Some((pin, body));
        body
    }

    /// Only for more than one that stopped: which, and how many finished.
    pub(super) fn several(&self, known: &[Known]) -> Option<String> {
        let failed: Vec<_> = known.iter().filter(|known| known.failed()).collect();
        let [first, second, rest @ ..] = failed.as_slice() else {
            return None;
        };
        let fine = { known.iter() }
            .filter(|known| known.is_what_ran())
            .filter(|known| known.run.as_ref().is_some_and(is_through))
            .count();
        let vi = self.locale == Locale::Vi;
        let who = match (rest.len(), vi) {
            (0, true) => format!("{} và {} đã dừng.", first.name, second.name),
            (0, false) => format!("{} and {} stopped.", first.name, second.name),
            (_, true) => format!("{} quy trình đã dừng.", failed.len()),
            (_, false) => format!("{} workflows stopped.", failed.len()),
        };
        Some(match (fine, vi) {
            (0, _) => who,
            (_, true) => format!("{who} {fine} quy trình đã chạy xong."),
            (_, false) => format!("{who} {fine} finished."),
        })
    }
}

/// What to say when the list has no run of a workflow.
fn no_run(history: History) -> Msg {
    match history {
        History::Kept => NEVER,
        History::Off => OFF,
        History::Reading => Msg::Source("", ""),
        History::Unknown => NO_LIST,
    }
}

/// How a run ended and when. Without a proof that the workflow is what ran, only
/// that it ran and when.
fn run_words(run: &Run, version: Version, clock: &run_list::Clock, locale: Locale) -> String {
    let when = when(run, clock, locale);
    let vi = locale == Locale::Vi;
    if run.pending.is_some() {
        return match vi {
            true => format!("Đang chạy, hoặc chưa rõ kết thúc ra sao. Bắt đầu {when}"),
            false => format!("Running, or its end is not known. Started {when}"),
        };
    }
    match version {
        Version::Same => {}
        Version::Changed if vi => return format!("Đã sửa từ lần chạy {when}"),
        Version::Changed => return format!("Changed since the last run, {when}"),
        Version::Unknown if vi => return format!("Đã chạy {when}"),
        Version::Unknown => return format!("Ran {when}"),
    }
    match (&run.step, run.rows_made) {
        (Some(step), _) if vi => format!("Dừng ở bước {}, {when}", step.number),
        (Some(step), _) => format!("Stopped at step {}, {when}", step.number),
        (None, _) if run.end == End::Failed && vi => format!("Chưa chạy xong, {when}"),
        (None, _) if run.end == End::Failed => format!("Did not finish, {when}"),
        (None, _) if run.end == End::Stopped && vi => format!("Bạn đã dừng, {when}"),
        (None, _) if run.end == End::Stopped => format!("You stopped it, {when}"),
        (None, Some(rows)) => {
            let rows = row_words(usize::try_from(rows).unwrap_or(usize::MAX), locale);
            match vi {
                true => format!("Tạo {rows}, {when}"),
                false => format!("{rows} made {when}"),
            }
        }
        _ if vi => format!("Đã chạy {when}"),
        _ => format!("Ran {when}"),
    }
}

/// "today at 8:14 AM"
fn when(run: &Run, clock: &run_list::Clock, locale: Locale) -> String {
    let (day, time) = clock.words(run.started, locale);
    let day = match locale {
        Locale::En if day == "Today" || day == "Yesterday" => day.to_lowercase(),
        Locale::En => format!("on {day}"),
        Locale::Vi => day.to_lowercase(),
    };
    match locale {
        Locale::En => format!("{day} at {time}"),
        Locale::Vi => format!("{time} {day}"),
    }
}
