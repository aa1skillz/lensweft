//! Typed script inputs, source and outputs. Try requires an explicit request.
//! Python is saved as data and must never enter the JavaScript preview.
use super::*;
use crate::{
    catalog::{Entry, Msg, fold_search, registered_entry},
    code_editor::{CodeDraft, Language, Request, Source},
    ui::{
        parts::{Button, Density, Parts, State},
        rows::RowsView,
    },
};
use lensweft_editor::{
    Bindings, Input, PriorTextTarget,
    script::{
        DEFAULT_SECONDS, Given, MAX_CODE_BYTES, MAX_NAMES, MAX_RESULT_COLUMNS, PYTHON_STEP,
        Returned, SCRIPT_STEP, ScriptSetting, is_name, script_step_for,
    },
    workflow::{
        DraftEditError, OpenedWorkflow,
        column_identity::{
            authoring_provider::{SavedTableTarget, StagedWire},
            saved::decode_for_run,
        },
        typed_table::RuleValue,
    },
};
use lensweft_runtime::runtime_v1::Value;
use lensweft_script::{Kind as Made, Problem as Fault};
use std::{collections::HashMap, sync::Arc, time::Duration};
use view::{Choices, Named, Pick, item_card, problem_line};

#[path = "python_trial.rs"]
mod python_trial;
use python_trial::ScriptStage;

pub(super) const PYTHON_STATUS: Msg = Msg::Source(
    "Python requires confirmation before each run.",
    "Bạn cần xác nhận trước mỗi lần chạy Python.",
);
/// The name in the code of the first result of a new step.
const FIRST_RESULT: &str = "result";
/// How much of a long text one value shows.
const SHOWN: usize = 4_000;
/// The lines of code that Properties shows.
const LINES: usize = 8;
const TIMES: [u32; 5] = [DEFAULT_SECONDS, 30, 60, 120, 300];
const TYPES: [(Scalar, Made); 7] = [
    (Scalar::Text, Made::Text),
    (Scalar::Integer, Made::Whole),
    (Scalar::Boolean, Made::YesNo),
    (Scalar::Date, Made::Date),
    (Scalar::List, Made::List),
    (Scalar::DataTable, Made::Table),
    (Scalar::Json, Made::Json),
];

const CHOOSE_VALUE: Msg = Msg::Source("Choose a value", "Chọn giá trị");
const GONE: Msg = Msg::Source("Data item not found", "Không tìm thấy mục dữ liệu");
const NO_VALUES: Msg = Msg::Source(
    "No step before this one makes a value yet.",
    "Phía trước chưa có bước nào tạo ra giá trị.",
);
const NOT_MADE: Msg = Msg::Source(
    "No step before this one always makes this value. Choose another one.",
    "Phía trước không có bước nào chắc chắn tạo ra giá trị này. Hãy chọn giá trị khác.",
);
const BAD_NAME: Msg = Msg::Source(
    "Use letters without accents, digits and _ here, and begin with a letter.",
    "Chỉ dùng chữ không dấu, chữ số và _, bắt đầu bằng một chữ.",
);
const SAME_NAME: Msg = Msg::Source(
    "Another one has this name. Each needs its own.",
    "Tên này đã được dùng ở trên. Mỗi mục cần một tên riêng.",
);
const NO_CODE: Msg = Msg::Source("Write some code first.", "Hãy viết code trước.");
const NO_RESULT: Msg = Msg::Source("Add at least one result.", "Hãy thêm ít nhất một kết quả.");
const TOO_LONG: Msg = Msg::Source(
    "The code is too long for one step. Use two steps.",
    "Code quá dài cho một bước. Hãy chia thành hai bước.",
);
const TOO_LARGE: Msg = Msg::Source(
    "The workflow would be too large to save. Take out some steps first.",
    "Quy trình sẽ quá lớn để lưu. Hãy bớt vài bước trước.",
);

/// `input.name`, and the variable behind it.
struct Goes {
    key: usize,
    name: ValueField,
    /// The name that Studio put there. Another variable brings another one, as
    /// long as nobody typed.
    offered: String,
    variable: Option<(Id, Scalar)>,
    /// The variable, Remove.
    focus: [FocusHandle; 2],
}

/// `return { name: … }`, and the variable that gets it.
struct Comes {
    key: usize,
    name: ValueField,
    ty: Scalar,
    /// Where it goes. An empty name is the one in the code.
    to: ValueField,
    /// The columns that the last try gave.
    columns: Vec<String>,
    /// The kind, Remove.
    focus: [FocusHandle; 2],
}

/// One press that makes the results fit what the code gives.
#[derive(Clone)]
struct Fix(String, Scalar);

enum Seen {
    Words(String),
    Table(Box<RowsView>, usize),
}

/// One value that the last try gave.
struct Answer {
    name: String,
    ty: Scalar,
    seen: Seen,
    focus: FocusHandle,
}

/// What the last try did.
struct Last {
    tried: ScriptSetting,
    selection: u64,
    values: Vec<Answer>,
    lines: Vec<String>,
    omitted: usize,
    problem: Option<(String, Option<Fix>)>,
    /// The code is in a loop.
    first_round: bool,
}

#[derive(PartialEq)]
pub(super) struct DraftInputs {
    code: String,
    seconds: u32,
    inputs: Vec<(String, Option<(Id, Scalar)>)>,
    results: Vec<(String, Scalar, RuleValue)>,
}

pub(super) struct Script {
    pub(super) entry: &'static Entry,
    editor: CodeDraft,
    inputs: Vec<Goes>,
    results: Vec<Comes>,
    seconds: u32,
    next: usize,
    /// One more input, one more result, the time, Try, the fix.
    focus: [FocusHandle; 5],
    interpreter_focus: Option<FocusHandle>,
    details_focus: FocusHandle,
    details_open: bool,
    can_try: bool,
    /// The user pressed Try, and there is no answer yet.
    pub(super) asked: bool,
    /// The settings that the columns of the results belong to.
    known: Option<ScriptSetting>,
    /// What runs now: the settings, the files and where the values go.
    running: Option<(ScriptSetting, u64, Vec<Id>)>,
    last: Option<Last>,
    /// The table that is open, when the code gives more than one.
    table: usize,
}

/// What a try gave, as it came from the run.
pub(super) struct Tried {
    pub(super) values: HashMap<Id, Value>,
    pub(super) lines: Vec<String>,
    pub(super) omitted: usize,
    pub(super) problem: Option<Fault>,
    pub(super) rounds: usize,
}

/// Whether the step is the code that this form can change.
pub(in crate::studio) fn holds_script(action: &Action) -> bool {
    matches!(action, Action::Catalog(node)
        if script_step_for((action.id(), action.version()), node.bindings()).is_some())
}

pub(in crate::studio) fn kind_words(ty: Scalar, locale: Locale) -> &'static str {
    let kind = TYPES.iter().find(|(known, _)| *known == ty);
    kind.map_or("", |(_, kind)| crate::script::kind(*kind, locale))
}

fn time_words(seconds: u32, locale: Locale) -> String {
    let (count, en, vi) = match seconds {
        seconds if seconds % 60 == 0 => (seconds / 60, "minute", "phút"),
        _ => (seconds, "second", "giây"),
    };
    match locale {
        Locale::En if count == 1 => format!("1 {en}"),
        Locale::En => format!("{count} {en}s"),
        Locale::Vi => format!("{count} {vi}"),
    }
}

/// "Đơn hàng" as code writes it: donHang.
fn code_name(label: &str) -> String {
    let mut name = String::new();
    for word in fold_search(label).split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut letters = word.chars();
        let Some(first) = letters.next() else {
            continue;
        };
        if name.is_empty() {
            if first.is_ascii_digit() {
                name.push('_');
            }
            name.push(first);
        } else {
            name.push(first.to_ascii_uppercase());
        }
        name.push_str(letters.as_str());
    }
    name.truncate(32);
    if name.is_empty() {
        name.push_str("value");
    }
    name
}

/// The name, or with a number when it is taken.
fn free_code_name(name: String, taken: &[String]) -> String {
    let mut names = (2..).map(|n| format!("{name}{n}"));
    match taken.contains(&name) {
        true => names.find(|one| !taken.contains(one)).expect("no end"),
        false => name,
    }
}

fn first_code(locale: Locale, language: Language) -> String {
    if language == Language::Python {
        let words = locale.label(Msg::Source(
            "# Read inputs with input[\"name\"]",
            "# Đọc đầu vào bằng input[\"name\"]",
        ));
        return format!("{words}\noutput = {{\"{FIRST_RESULT}\": \"\"}}\n");
    }
    let words = locale.label(Msg::Source(
        "// Read inputs with input.name",
        "// Đọc đầu vào bằng input.name",
    ));
    format!("{words}\nreturn {{ {FIRST_RESULT}: \"\" }};\n")
}

/// A value in words. The start of a long one.
fn value_words(value: &Value, locale: Locale) -> String {
    let text = match value {
        Value::Text(text) => run_results::readable(text).to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Boolean(yes) => locale
            .label(match yes {
                true => Msg::Source("Yes", "Đúng"),
                false => Msg::Source("No", "Sai"),
            })
            .to_owned(),
        Value::Date(date) => date.to_string(),
        other => run_results::structured(other).unwrap_or_default(),
    };
    match text.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn typed(field: &ValueField, cx: &App) -> String {
    field.input.read(cx).value().trim().to_owned()
}

/// No variable is chosen and no name is typed.
fn is_empty(field: &ValueField, cx: &App) -> bool {
    field.variable.is_none() && typed(field, cx).is_empty()
}

impl Script {
    fn step(&self) -> (&'static str, u32) {
        (self.entry.id, self.entry.version)
    }

    pub(super) fn is_javascript(&self) -> bool {
        self.step() == SCRIPT_STEP
    }

    fn new(
        entry: &'static Entry,
        saved: Option<&ScriptSetting>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let language = match (entry.id, entry.version) {
            SCRIPT_STEP => Language::JavaScript,
            PYTHON_STEP => Language::Python,
            _ => return None,
        };
        let text = saved.map_or_else(|| first_code(locale, language), |saved| saved.code.clone());
        let host = cx.weak_entity();
        let changed = move |cx: &mut App| {
            if let Some(host) = host.upgrade() {
                host.update(cx, |studio, cx| studio.table_form_changed(cx));
            }
        };
        let source = Source::Code(language, text);
        let editor = CodeDraft::open_with_code_change(&source, window, cx, Some(changed)).ok()?;
        Some(Self {
            entry,
            editor,
            inputs: Vec::new(),
            results: Vec::new(),
            seconds: saved.map_or(DEFAULT_SECONDS, |saved| saved.seconds),
            next: 0,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            details_focus: cx.focus_handle().tab_stop(true),
            details_open: false,
            interpreter_focus: (language == Language::Python)
                .then(|| cx.focus_handle().tab_stop(true)),
            can_try: language == Language::JavaScript,
            asked: false,
            known: None,
            running: None,
            last: None,
            table: 0,
        })
    }

    pub(super) fn input_kind(&self, key: usize) -> Option<Scalar> {
        self.inputs
            .iter()
            .find(|r| r.key == key)?
            .variable
            .as_ref()
            .map(|(_, ty)| *ty)
    }

    pub(super) fn python_height(&self, cx: &App) -> f32 {
        let code = self.editor.text(cx).split('\n').count().max(8) as f32 * 20. + 228.;
        let settings = (self.inputs.len() + self.results.len()) as f32 * 44.
            + if self.details_open { 430. } else { 312. };
        code.max(settings)
    }

    fn fresh(&mut self) -> usize {
        self.next += 1;
        self.next - 1
    }

    fn add_input(
        &mut self,
        name: String,
        variable: Option<(Id, Scalar)>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let label = locale.label(Msg::Source("Name in the code", "Tên trong code"));
        let row = Goes {
            key: self.fresh(),
            name: ValueField::named(&name, label, cx),
            offered: name,
            variable,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        };
        if !self.is_javascript() {
            row.name.input.update(cx, |i, _| {
                i.stage_ink(crate::input::StageInk::Plain);
                i.leave_room(3.);
            });
        }
        self.inputs.push(row);
    }

    fn add_result(
        &mut self,
        returned: Returned,
        to: Option<Id>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let label = locale.label(Msg::Source("Name in the code", "Tên trong code"));
        let into = locale.label(Msg::Source("Save it as", "Lưu thành"));
        let row = Comes {
            key: self.fresh(),
            name: ValueField::named(&returned.name, label, cx),
            ty: returned.ty,
            to: ValueField::result(to, "", into, cx),
            columns: returned.columns,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        };
        if !self.is_javascript() {
            row.name.input.update(cx, |i, _| {
                i.stage_ink(crate::input::StageInk::Plain);
                i.leave_room(3.);
            });
            row.to.input.update(cx, |i, _| {
                i.set_result_name(variables::type_tile(row.ty).family)
            });
        }
        self.results.push(row);
    }

    /// The results say something else than the code gives: add what is missing.
    fn fix(&mut self, Fix(name, ty): Fix, locale: Locale, cx: &mut Context<Studio>) {
        // The result that Studio put there was only a start.
        if let [only] = &self.results[..]
            && typed(&only.name, cx) == FIRST_RESULT
            && is_empty(&only.to, cx)
        {
            self.results.clear();
        }
        let columns = Vec::new();
        self.add_result(Returned { name, ty, columns }, None, locale, cx);
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let names = self.inputs.iter().map(|one| &one.name);
        let results = self.results.iter().flat_map(|one| [&one.name, &one.to]);
        let mut fields = names.chain(results);
        self.editor.composing(cx) || fields.any(|field| field.input.read(cx).is_composing())
    }

    /// Each input, one more, each result, one more, the time.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let [more_in, more_out, time, ..] = &self.focus;
        let mut blocks = Vec::new();
        for one in &self.inputs {
            let [variable, remove] = one.focus.clone();
            blocks.push(vec![variable, remove, one.name.input.focus_handle(cx)]);
        }
        blocks.push(vec![more_in.clone()]);
        for one in &self.results {
            let [kind, remove] = one.focus.clone();
            let mut stops = vec![one.name.input.focus_handle(cx), kind, remove];
            stops.extend(one.to.stops(cx));
            blocks.push(stops);
        }
        blocks.push(vec![more_out.clone()]);
        if !self.is_javascript() {
            let split = self.inputs.len() + 1;
            blocks[..split].rotate_right(1);
            blocks[split..].rotate_right(1);
            blocks.push(vec![self.details_focus.clone()]);
            if !self.details_open {
                return blocks;
            }
        }
        blocks.push(vec![time.clone()]);
        blocks.extend(
            self.interpreter_focus
                .iter()
                .map(|focus| vec![focus.clone()]),
        );
        blocks
    }

    /// What takes the keyboard beside the settings.
    pub(super) fn side_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let [.., again, fix] = &self.focus;
        let mut stops = vec![self.editor.focus_handle(cx)];
        if !self.can_try {
            return stops;
        }
        stops.extend([again.clone(), fix.clone()]);
        for one in self.last.iter().flat_map(|last| &last.values) {
            stops.push(one.focus.clone());
            if let Seen::Table(rows, _) = &one.seen {
                stops.push(rows.focus_handle(cx));
            }
        }
        stops
    }

    pub(super) fn part_focus(&self, place: Open) -> Option<FocusHandle> {
        let Open::Rule(key, part) = place else {
            return matches!(place, Open::Option(_)).then(|| self.focus[2].clone());
        };
        let input = self.inputs.iter().find(|one| one.key == key);
        let result = self.results.iter().find(|one| one.key == key);
        match part {
            Part::Column => Some(input?.focus[0].clone()),
            Part::Reading => Some(result?.focus[0].clone()),
            Part::Value(_) => Some(result?.to.focus.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn code(&self) -> &CodeDraft {
        &self.editor
    }

    /// The values, the lines of the console and the fault of the last try. A
    /// table is its number of rows.
    #[cfg(test)]
    pub(super) fn answer(&self) -> (Vec<(String, String)>, Vec<String>, Option<String>) {
        let last = self.last.as_ref().expect("a try has ended");
        let values = last.values.iter().map(|one| {
            let words = match &one.seen {
                Seen::Words(words) => words.clone(),
                Seen::Table(_, rows) => rows.to_string(),
            };
            (one.name.clone(), words)
        });
        let fault = last.problem.as_ref().map(|(words, _)| words.clone());
        (values.collect(), last.lines.clone(), fault)
    }

    pub(super) fn editor_focus(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }

    /// The control to change in the block at this place.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        if let Some(one) = self.inputs.get(at) {
            return Some(match one.variable {
                Some(_) if !is_name(&typed(&one.name, cx)) => one.name.input.focus_handle(cx),
                _ => one.focus[0].clone(),
            });
        }
        let Some(at) = at.checked_sub(self.inputs.len() + 1) else {
            return Some(self.focus[0].clone());
        };
        let Some(one) = self.results.get(at) else {
            return Some(self.focus[1].clone());
        };
        match is_name(&typed(&one.name, cx)) {
            true => one.to.stops(cx).next(),
            false => Some(one.name.input.focus_handle(cx)),
        }
    }

    pub(super) fn draft_inputs(&self, cx: &App) -> DraftInputs {
        DraftInputs {
            code: self.editor.text(cx),
            seconds: self.seconds,
            inputs: self
                .inputs
                .iter()
                .map(|row| (typed(&row.name, cx), row.variable.clone()))
                .collect(),
            results: self
                .results
                .iter()
                .map(|row| {
                    let name = typed(&row.name, cx);
                    let to = match &row.to.variable {
                        Some(id) => RuleValue::Variable(id.clone()),
                        None => {
                            let to = typed(&row.to, cx);
                            RuleValue::Literal(if to.is_empty() { name.clone() } else { to })
                        }
                    };
                    (name, row.ty, to)
                })
                .collect(),
        }
    }

    /// The settings as they are now, finished or not. Without the columns of the
    /// tables: only a try finds those.
    fn now(&self, cx: &App) -> ScriptSetting {
        let inputs = self.inputs.iter().filter_map(|one| {
            let (variable, ty) = one.variable.clone()?;
            Some(Given {
                name: typed(&one.name, cx),
                variable,
                ty,
            })
        });
        let results = self.results.iter().map(|one| Returned {
            name: typed(&one.name, cx),
            ty: one.ty,
            columns: Vec::new(),
        });
        ScriptSetting {
            code: self.editor.text(cx),
            inputs: inputs.collect(),
            results: results.collect(),
            seconds: self.seconds,
        }
    }

    /// The same settings give the same columns, however long they may take.
    fn knows_columns(&self, now: &ScriptSetting) -> bool {
        self.known.as_ref().is_some_and(|known| {
            (&known.code, &known.inputs, &known.results) == (&now.code, &now.inputs, &now.results)
        })
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<ScriptSetting, Problem> {
        let wrong = |at: usize, words: Msg| Problem {
            at: Spot::Item(at),
            words: locale.label(words),
        };
        let code = |words: Msg| Problem {
            at: Spot::Code,
            words: locale.label(words),
        };
        let mut seen = Vec::new();
        for (at, one) in self.inputs.iter().enumerate() {
            if one.variable.is_none() {
                return Err(wrong(at, CHOOSE_VALUE));
            }
            let name = typed(&one.name, cx);
            if !is_name(&name) {
                return Err(wrong(at, BAD_NAME));
            }
            if seen.contains(&name) {
                return Err(wrong(at, SAME_NAME));
            }
            seen.push(name);
        }
        seen.clear();
        let first = self.inputs.len() + 1;
        for (at, one) in self.results.iter().enumerate() {
            let name = typed(&one.name, cx);
            if !is_name(&name) {
                return Err(wrong(first + at, BAD_NAME));
            }
            if seen.contains(&name) {
                return Err(wrong(first + at, SAME_NAME));
            }
            seen.push(name);
        }
        let now = self.now(cx);
        if now.code.trim().is_empty() {
            return Err(code(NO_CODE));
        }
        if now.code.len() > MAX_CODE_BYTES {
            return Err(code(TOO_LONG));
        }
        if self.step() == SCRIPT_STEP && now.results.is_empty() {
            return Err(wrong(first, NO_RESULT));
        }
        match now.is_valid_for(self.step()) {
            true => Ok(now),
            false => Err(Problem::form(STALE, locale)),
        }
    }

    /// A try begins. How long the code may take.
    pub(super) fn runs(&mut self, selection: u64, ids: &[Id], cx: &App) -> Duration {
        self.running = Some((self.now(cx), selection, ids.to_vec()));
        Duration::from_secs(self.seconds.into())
    }

    /// Keep what the try gave.
    pub(super) fn tried(
        &mut self,
        tried: Tried,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        let Some((setting, selection, ids)) = self.running.take() else {
            return;
        };
        let uses_real_data = self.is_javascript();
        let same = self.knows_columns(&setting);
        // A result that got another name during the try keeps its old columns.
        let mut found_all = true;
        let mut found = tried.values;
        let mut values = Vec::new();
        for (one, id) in setting.results.iter().zip(&ids) {
            let Some(value) = found.remove(id) else {
                continue;
            };
            let seen = match value {
                Value::Table(table) => {
                    if uses_real_data {
                        let columns = table.columns().map(|column| column.name.to_string());
                        let columns: Vec<_> = columns.collect();
                        let mut rows = self.results.iter_mut();
                        let row =
                            rows.find(|row| typed(&row.name, cx) == one.name && row.ty == one.ty);
                        found_all &= row.is_some();
                        // No rows say nothing about the columns, so what an earlier
                        // try of the same code found stays.
                        if let Some(row) = row.filter(|_| !(same && columns.is_empty())) {
                            // Without them the step takes whatever comes.
                            row.columns = match columns.len() <= MAX_RESULT_COLUMNS {
                                true => columns,
                                false => Vec::new(),
                            };
                        }
                    }
                    let count = table.rows().len();
                    let rows = RowsView::new(Arc::new(table), None, locale, window, cx);
                    Seen::Table(Box::new(rows), count)
                }
                value => Seen::Words(value_words(&value, locale)),
            };
            values.push(Answer {
                name: one.name.clone(),
                ty: one.ty,
                seen,
                focus: cx.focus_handle().tab_stop(true),
            });
        }
        let line = match &tried.problem {
            Some(Fault::Syntax { line, .. } | Fault::Threw { line, .. }) => *line,
            _ => None,
        };
        if uses_real_data && tried.problem.is_none() && found_all {
            self.known = Some(setting.clone());
        }
        let problem = tried.problem.map(|problem| {
            let fix = match &problem {
                Fault::UnknownResult {
                    name,
                    kind: Some(kind),
                } if is_name(name) && setting.results.len() < MAX_NAMES => {
                    let ty = TYPES.iter().find(|(_, made)| made == kind);
                    ty.map(|(ty, _)| Fix(name.clone(), *ty))
                }
                _ => None,
            };
            let words = if self.is_javascript() {
                crate::script::words(&problem, locale)
            } else {
                python_run::Outcome::ScriptError
                    .detail(Some(&problem), locale)
                    .expect("script error")
            };
            (words, fix)
        });
        // The user may have gone on typing: only the code that ran has this line.
        if let Some(line) = line
            && self.editor.text(cx) == setting.code
        {
            self.editor.go_to_line(line, cx);
        }
        self.table = 0;
        self.last = Some(Last {
            tried: setting,
            selection,
            values,
            lines: tried.lines,
            omitted: tried.omitted,
            problem,
            first_round: tried.rounds > 1,
        });
    }
}

impl TableForm {
    pub(super) fn script(&self) -> Option<&Script> {
        match &self.kind {
            Kind::Script(script) => Some(script),
            _ => None,
        }
    }

    pub(super) fn script_mut(&mut self) -> Option<&mut Script> {
        match &mut self.kind {
            Kind::Script(script) => Some(script),
            _ => None,
        }
    }
}

impl Studio {
    /// Open the form for a new step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_script_form(
        &mut self,
        entry: &'static Entry,
        saved: Option<&Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(pin), Some(picker)) = (DraftPin::current(self), &self.picker) else {
            return;
        };
        let place = Place {
            pin,
            slot: picker.target.slot.clone(),
            locale: picker.filter.locale,
            known: None,
        };
        let locale = place.locale;
        let step = (entry.id, entry.version);
        // Bindings alone cannot distinguish Python with outputs from JavaScript.
        let saved = match saved {
            None => None,
            Some(action @ Action::Catalog(node)) if (action.id(), action.version()) == step => {
                Some(node.as_ref())
            }
            _ => return,
        };
        let setting = saved.and_then(|node| script_step_for(step, node.bindings()));
        if saved.is_some() && setting.is_none() {
            return;
        }
        let Some(mut script) = Script::new(entry, setting.as_ref(), locale, window, cx) else {
            return;
        };
        script.can_try |= self.python_available();
        match (setting, saved) {
            (Some(setting), Some(node)) => {
                for one in setting.inputs {
                    script.add_input(one.name, Some((one.variable, one.ty)), locale, cx);
                }
                let outputs = &node.bindings().outputs;
                for one in setting.results {
                    let to = outputs.get(&one.name).cloned();
                    script.add_result(one, to, locale, cx);
                }
                script.known = Some(script.now(cx));
            }
            _ => {
                let first = Returned {
                    name: FIRST_RESULT.to_owned(),
                    ty: Scalar::Text,
                    columns: Vec::new(),
                };
                script.add_result(first, None, locale, cx);
            }
        }
        let kind = Kind::Script(Box::new(script));
        self.show_table_form(place, kind, saved, window, cx);
    }

    /// The saved step in a popup of its own, from Properties.
    pub(in crate::studio) fn reopen_script_form(
        &mut self,
        pin: &DraftPin,
        step: &Id,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.may_open_form(window) || !pin.matches(self) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let selected = draft.selected.as_ref() == Some(step) && draft.additional_steps.is_empty();
        let Some(Node::Action { action, .. }) = draft.selected_node().filter(|_| selected) else {
            return;
        };
        let Some(entry) =
            registered_entry(action.id(), action.version()).filter(|e| e.has_script_form())
        else {
            return;
        };
        let action = action.clone();
        let target = SavedTableTarget {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: step.clone(),
        };
        let after = draft.target_after_selection();
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.saved_table = Some(target);
            self.open_script_form(entry, Some(&action), window, cx);
        }
    }

    /// The variables that can go into the code.
    fn values_for_script(&self, form: &TableForm) -> Vec<(Id, Scalar, String)> {
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let saved = self.picker.as_ref().and_then(|p| p.saved_table.as_ref());
        let place = match saved {
            Some(step) => PriorTextTarget::Saved {
                workflow: &step.workflow,
                revision: step.revision,
                node: &step.node_id,
            },
            None => PriorTextTarget::Insert(&form.place.slot),
        };
        let Some(script) = form.script() else {
            return Vec::new();
        };
        let made = draft
            .editor()
            .sources_of_step(script.step(), place)
            .unwrap_or_default();
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let fit = variables.iter().filter(|one| made.contains(&&one.id));
        fit.map(|one| {
            let label = file_form::variable_label(one, &names);
            (one.id.clone(), one.ty, label)
        })
        .collect()
    }

    /// The first input that is not there for certain when the step runs.
    fn script_input_gone(&self, form: &TableForm) -> Option<Problem> {
        let values = self.values_for_script(form);
        let mut inputs = form.script()?.inputs.iter();
        let at = inputs.position(|one| {
            let id = one.variable.as_ref().map(|(id, _)| id);
            !values.iter().any(|(known, ..)| Some(known) == id)
        })?;
        Some(Problem {
            at: Spot::Item(at),
            words: form.place.locale.label(NOT_MADE),
        })
    }

    /// The variables that get the results, and those to declare.
    fn script_results(
        &self,
        form: &TableForm,
        script: &Script,
        cx: &App,
    ) -> Result<(Vec<Id>, Vec<Variable>), Problem> {
        let locale = form.place.locale;
        let draft = self.document.editable();
        let draft = draft.ok_or_else(|| Problem::form(STALE, locale))?;
        let mut ids = Vec::new();
        let mut declare: Vec<Variable> = Vec::new();
        for (at, one) in script.results.iter().enumerate() {
            let wrong = |words: Msg| Problem {
                at: Spot::Item(script.inputs.len() + 1 + at),
                words: locale.label(words),
            };
            if let Some(id) = &one.to.variable {
                let mut variables = draft.document().destinations();
                if !variables.any(|known| known.id == *id && known.ty == one.ty) {
                    return Err(wrong(GONE));
                }
                if ids.contains(id) {
                    return Err(wrong(SAME_RESULT));
                }
                ids.push(id.clone());
                continue;
            }
            let mut name = typed(&one.to, cx);
            if name.is_empty() {
                name = typed(&one.name, cx);
            }
            let folded = name.to_lowercase();
            let mut before = declare.iter();
            if name_is_taken(draft, &name) || before.any(|one| one.name.to_lowercase() == folded) {
                return Err(wrong(NAME_TAKEN));
            }
            let revision = draft.document().revision();
            let id = draft.fresh_authored_id(&format!("result{at}"), revision);
            ids.push(id.clone());
            declare.push(Variable {
                id,
                name,
                ty: one.ty,
                scope: Scope::Local,
            });
        }
        Ok((ids, declare))
    }

    pub(super) fn edit_with_script_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let script = form.script().expect("the form is for a script");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let mut setting = script.config(locale, cx)?;
        if let Some(problem) = self.script_input_gone(form) {
            return Err(problem);
        }
        // Columns of other code would refuse the tables of this one.
        if script.knows_columns(&setting) {
            for (one, row) in setting.results.iter_mut().zip(&script.results) {
                one.columns = row.columns.clone();
            }
        }
        let (ids, declare) = self.script_results(form, script, cx)?;
        let bindings = script_bindings(&setting, &ids).ok_or_else(stale)?;
        let saved = picker.saved_table.as_ref().map(|step| step.node_id.clone());
        let target = picker.target.clone();
        let anchor = (saved.is_none())
            .then(|| self.capture_insert_edit_point(&target, window))
            .flatten();
        let step = script.step();
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        let slot = saved.is_none().then_some(&target.slot);
        draft
            .write_step(step, slot, saved, bindings, declare)
            .map_err(|error| match error {
                DraftEditError::WireTooLarge => Problem::form(TOO_LARGE, locale),
                DraftEditError::Edit(_) => stale(),
            })?;
        self.close_picker(window, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The workflow with this code in it, the step, and a variable of its own for
    /// each result: the names of the user are perhaps not finished.
    pub(super) fn script_wire(
        &self,
        form: &TableForm,
        cx: &App,
    ) -> Result<(StagedWire, Id, Vec<Id>), &'static str> {
        let locale = form.place.locale;
        let script = form.script().expect("the form is for a script");
        // Python with declared outputs can also be valid JavaScript form data.
        // Check the action before building any copy for the pure runner.
        if !script.is_javascript() {
            return Err(locale.label(PYTHON_STATUS));
        }
        let stage = self.script_stage(form, cx)?;
        let (copy, step, outputs, _) = stage.build().ok_or_else(|| locale.label(STALE))?;
        Ok((
            StagedWire {
                revision: copy.editor().document().revision(),
                bytes: copy.to_bytes().map_err(|_| locale.label(STALE))?,
            },
            step,
            outputs,
        ))
    }

    fn script_stage(&self, form: &TableForm, cx: &App) -> Result<ScriptStage, &'static str> {
        let locale = form.place.locale;
        let script = form.script().expect("script form");
        let setting = script.config(locale, cx).map_err(|one| one.words)?;
        if let Some(problem) = self.script_input_gone(form) {
            return Err(problem.words);
        }
        let make = || {
            let draft = self.document.editable()?;
            let revision = draft.document().revision();
            let mut taken = Vec::new();
            let mut variables = Vec::new();
            for (at, one) in setting.results.iter().enumerate() {
                let name = draft.free_name(&one.name, &taken);
                taken.push(name.clone());
                variables.push(Variable {
                    id: draft.fresh_authored_id(&format!("result{at}"), revision),
                    name,
                    ty: one.ty,
                    scope: Scope::Local,
                });
            }
            let ids: Vec<_> = variables.iter().map(|one| one.id.clone()).collect();
            let bindings = script_bindings(&setting, &ids)?;
            let saved = self.picker.as_ref()?.saved_table.as_ref();
            let node_id = match saved {
                Some(step) => step.node_id.clone(),
                None => draft.fresh_authored_id("read", revision),
            };
            Some(ScriptStage {
                snapshot: draft.workflow_draft().wire_snapshot(),
                step: script.step(),
                slot: saved.is_none().then(|| form.place.slot.clone()),
                node_id,
                bindings,
                variables,
                ids,
            })
        };
        make().ok_or_else(|| locale.label(STALE))
    }

    /// JavaScript previews its producers. Python tries only this step.
    pub(super) fn try_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.table_form_current(window, cx) {
            return;
        }
        let Some(form) = self.table_form() else {
            return;
        };
        let Some(script) = form.script() else { return };
        if !script.can_try
            || self.python_trial
            || matches!(form.preview.state, preview::State::Working)
        {
            return;
        }
        let ready = script.config(form.place.locale, cx);
        let ready = ready.and_then(|_| self.script_input_gone(form).map_or(Ok(()), Err));
        if let Err(problem) = ready {
            self.show_form_problem(problem, window, cx);
            return;
        }
        if !script.is_javascript() {
            self.try_python(window, cx);
            return;
        }
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        form.problem = None;
        form.shows_rows = true;
        if let Some(script) = form.script_mut() {
            script.asked = true;
        }
        self.preview_asked(window, cx);
    }

    fn script_request(&mut self, request: &Request, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            Request::Apply => self.try_script(window, cx),
            // Tab belongs to the code, so Escape is the way out of it. The next
            // one closes the form.
            Request::Cancel => {
                if let Some(picker) = &self.picker
                    && let Some(script) = picker.table_form.as_ref().and_then(TableForm::script)
                {
                    let next = if script.can_try {
                        &script.focus[3]
                    } else {
                        &picker.cancel
                    };
                    window.focus(next, cx);
                }
            }
            Request::Rejected(_) => {
                let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
                if let Some(form) = form {
                    form.problem = Some(Problem {
                        at: Spot::Code,
                        words: form.place.locale.label(TOO_LONG),
                    });
                    cx.notify();
                }
            }
        }
    }

    /// The blocks of the settings, one for each of `Script::blocks`.
    pub(super) fn script_settings(
        &self,
        form: &TableForm,
        script: &Script,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let values = self.values_for_script(form);
        let heading = |words: &'static str, more: &'static str| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(words))
                .child(parts.note(more))
        };
        let block = |heading: Option<Div>, item: AnyElement| {
            let block = div().flex().flex_col().flex_none().gap_2();
            block.children(heading).child(item).into_any_element()
        };
        let full = |count: usize| {
            (count >= MAX_NAMES).then(|| say("There can be at most 32.", "Có tối đa 32 mục."))
        };
        let mut blocks = Vec::new();
        let python = !script.is_javascript();
        let group = |title: &'static str, more: Div| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(more)
                .into_any_element()
        };
        let mut first = (!python).then(|| {
            heading(
                say("Inputs", "Đầu vào"),
                if script.step() == PYTHON_STEP {
                    say(
                        "Read a value with input[\"name\"].",
                        "Đọc giá trị bằng input[\"name\"].",
                    )
                } else {
                    say(
                        "Read a value with input.name.",
                        "Đọc giá trị bằng input.name.",
                    )
                },
            )
        });
        for (at, one) in script.inputs.iter().enumerate() {
            let item = self.script_input(form, (at, one), &values, parts, cx);
            blocks.push(block(first.take(), item));
        }
        let none = values.is_empty().then(|| locale.label(NO_VALUES));
        let more = self.add_button(
            "script-add-input",
            say("Add input", "Thêm đầu vào"),
            full(script.inputs.len()).or(none),
            &script.focus[0],
            move |form, window, cx| {
                let Some(script) = form.script_mut() else {
                    return;
                };
                script.add_input(String::new(), None, locale, cx);
                let at = script.inputs.len() - 1;
                window.focus(&script.inputs[at].focus[0].clone(), cx);
                form.scroll.scroll_to_item(at);
            },
            cx,
        );
        if python {
            blocks.insert(0, group(say("Uses", "Dùng"), more));
        } else {
            blocks.push(block(first.take(), more.into_any_element()));
        }
        let mut first = (!python).then(|| {
            heading(
                say("Outputs", "Đầu ra"),
                if script.step() == PYTHON_STEP {
                    say(
                        "Optional. Set output = {\"name\": value}.",
                        "Không bắt buộc. Gán output = {\"name\": value}.",
                    )
                } else {
                    say(
                        "Use return { name: value } in your code.",
                        "Dùng return { name: value } trong code.",
                    )
                },
            )
        });
        for (at, one) in script.results.iter().enumerate() {
            let item = self.script_result(form, script, (at, one), parts, cx);
            blocks.push(block(first.take(), item));
        }
        let wrong = form.problem.as_ref();
        let wrong = wrong.filter(|_| script.results.is_empty());
        let wrong = wrong.filter(|one| one.at == Spot::Item(script.inputs.len() + 1));
        let more = self.add_button(
            "script-add-result",
            say("Add output", "Thêm đầu ra"),
            full(script.results.len()),
            &script.focus[1],
            move |form, window, cx| {
                let Some(script) = form.script_mut() else {
                    return;
                };
                let names = script.results.iter().map(|one| typed(&one.name, cx));
                let names: Vec<_> = names.collect();
                let returned = Returned {
                    name: free_code_name(FIRST_RESULT.to_owned(), &names),
                    ty: Scalar::Text,
                    columns: Vec::new(),
                };
                script.add_result(returned, None, locale, cx);
                let last = script.results.last().expect("just added");
                window.focus(&last.name.input.focus_handle(cx), cx);
                let at = script.inputs.len() + script.results.len();
                form.scroll.scroll_to_item(at);
            },
            cx,
        );
        let more = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(more)
            .children(wrong.map(|one| problem_line("script-problem", one.words, parts.theme)));
        if python {
            blocks.insert(script.inputs.len() + 1, group(say("Gives", "Trả về"), more));
        } else {
            blocks.push(block(first.take(), more.into_any_element()));
        }
        if !script.is_javascript() {
            let open = script.details_open;
            let label = say("Python and time limit", "Python và giới hạn thời gian");
            let pin = script.details_focus.clone();
            let toggle = move |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if !s.table_form_current(w, c) {
                    return;
                }
                if let Some(script) = s
                    .picker
                    .as_mut()
                    .and_then(|p| p.table_form.as_mut())
                    .and_then(|form| form.script_mut())
                    && script.details_focus == pin
                    && !script.is_composing(c)
                {
                    script.details_open = !script.details_open;
                    w.focus(&pin, c);
                    c.notify();
                }
            };
            let key = toggle.clone();
            blocks.push(
                parts
                    .row("python-details", label, true)
                    .px_0()
                    .debug_selector(|| "python-details".into())
                    .track_focus(&script.details_focus)
                    .key_context("ActivateChoice")
                    .aria_expanded(open)
                    .child(div().flex_1().child(label))
                    .child(parts.caption(format!("{} s", script.seconds)))
                    .child(
                        if open {
                            Icon::Expanded
                        } else {
                            Icon::Collapsed
                        }
                        .glyph(parts.theme.muted),
                    )
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key(s, w, c)))
                    .on_click(cx.listener(move |s, _, w, c| toggle(s, w, c)))
                    .into_any_element(),
            );
            if !open {
                return blocks;
            }
        }
        let mut times = TIMES.to_vec();
        if !times.contains(&script.seconds) {
            times.push(script.seconds);
            times.sort_unstable();
        }
        let label = say("Time limit", "Giới hạn thời gian");
        let choices = Choices {
            place: Open::Option(0),
            id: "script-time".into(),
            label: label.into(),
            words: time_words(script.seconds, locale).into(),
            chosen: times.iter().position(|one| *one == script.seconds),
            items: { times.iter() }
                .map(|one| time_words(*one, locale).into())
                .collect(),
        };
        let pick: Pick = Rc::new(move |form, choice, _, _| {
            if let (Some(script), Some(seconds)) = (form.script_mut(), times.get(choice)) {
                script.seconds = *seconds;
            }
        });
        let time = self.choice(form, choices, &script.focus[2], parts, pick, cx);
        blocks.push(
            div()
                .id("script-time-group")
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().whitespace_normal().child(label))
                .child(div().w(px(148.)).child(time))
                .into_any_element(),
        );
        if let Some(focus) = &script.interpreter_focus {
            blocks.push(
                self.python_interpreter_field(Some(focus), parts.theme, cx)
                    .into_any_element(),
            );
        }
        blocks
    }

    fn script_input(
        &self,
        form: &TableForm,
        (at, one): (usize, &Goes),
        values: &[(Id, Scalar, String)],
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let key = one.key;
        let name = format!("{} {}", say("Value", "Giá trị"), at + 1);
        let id = one.variable.as_ref().map(|(id, _)| id);
        let chosen = id.and_then(|id| values.iter().position(|(known, ..)| known == id));
        // A value that is not offered here keeps its name.
        let named = || {
            let variables = self.document.editable()?.document().variables();
            let one = variables.iter().find(|one| Some(&one.id) == id)?;
            Some(file_form::variable_label(
                one,
                &file_form::name_counts(variables),
            ))
        };
        let words = match (id, chosen) {
            (None, _) => locale.label(CHOOSE_VALUE).to_owned(),
            (_, Some(at)) => values[at].2.clone(),
            (_, None) => named().unwrap_or_else(|| locale.label(GONE).to_owned()),
        };
        let choices = Choices {
            place: Open::Rule(key, Part::Column),
            id: format!("script-{key}-value").into(),
            label: name.clone().into(),
            words: words.into(),
            chosen,
            items: values.iter().map(|one| one.2.clone().into()).collect(),
        };
        let known = values.to_vec();
        let pick: Pick = Rc::new(move |form, choice, window, cx| {
            let Some(script) = form.script_mut() else {
                return;
            };
            let Some((id, ty, label)) = known.get(choice).cloned() else {
                return;
            };
            let others = script.inputs.iter().filter(|one| one.key != key);
            let taken: Vec<_> = others.map(|one| typed(&one.name, cx)).collect();
            let mut rows = script.inputs.iter_mut();
            let Some(row) = rows.find(|row| row.key == key) else {
                return;
            };
            row.variable = Some((id, ty));
            // A name that the user typed is in the code already.
            if typed(&row.name, cx) == row.offered {
                let name = code_name(&label);
                row.offered = free_code_name(name, &taken);
                let name = row.offered.clone();
                row.name
                    .input
                    .update(cx, |input, cx| input.restore_value(&name, window, cx));
            }
        });
        let list = self.choice(form, choices, &one.focus[0], parts, pick, cx);
        let remove = self.item_button(
            format!("script-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            &one.focus[1],
            move |form, window, cx| {
                let Some(script) = form.script_mut() else {
                    return;
                };
                script.inputs.retain(|one| one.key != key);
                window.focus(&script.focus[0].clone(), cx);
            },
            cx,
        );
        let python = form
            .script()
            .is_some_and(|script| script.step() == PYTHON_STEP);
        let help = one.variable.as_ref().map(|(_, ty)| match ty {
            Scalar::DataTable if python => say(
                "A dict with keys \"columns\" and \"rows\".",
                "Một dict có hai khóa \"columns\" và \"rows\".",
            ),
            Scalar::DataTable => say(
                "A list of rows. Read a cell with row[\"Column\"].",
                "Danh sách các hàng. Đọc một ô bằng row[\"Cột\"].",
            ),
            Scalar::Date => say(
                "The code gets the date as \"2026-12-31\".",
                "Code nhận ngày ở dạng \"2026-12-31\".",
            ),
            ty => kind_words(*ty, locale),
        });
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let problem = problem.map(|problem| problem.words).or_else(|| {
            let gone = id.is_some() && chosen.is_none();
            gone.then(|| locale.label(NOT_MADE))
        });
        if python {
            return div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(list))
                        .child(parts.caption(say("as", "với tên")))
                        .child(div().w(px(100.)).child(name_line(
                            ("", ""),
                            &one.name,
                            format!("script-{key}-name"),
                            theme,
                        )))
                        .child(remove.mr(px(-8.))),
                )
                .children(problem.map(|words| problem_line("script-problem", words, theme)))
                .into_any_element();
        }
        item_card(format!("script-{key}"), name, problem.is_some(), theme)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(list))
                    .child(remove),
            )
            .child(name_line(
                if python {
                    ("input[\"", "\"]")
                } else {
                    ("input.", "")
                },
                &one.name,
                format!("script-{key}-name"),
                theme,
            ))
            .children(help.map(|words| parts.note(words)))
            .children(problem.map(|words| problem_line("script-problem", words, theme)))
            .into_any_element()
    }

    fn script_result(
        &self,
        form: &TableForm,
        script: &Script,
        (at, one): (usize, &Comes),
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let (key, ty) = (one.key, one.ty);
        let name = format!("{} {}", say("Result", "Kết quả"), at + 1);
        let kind = Choices {
            place: Open::Rule(key, Part::Reading),
            id: format!("script-{key}-kind").into(),
            label: format!("{name}, {}", say("kind", "loại")).into(),
            words: kind_words(ty, locale).into(),
            chosen: TYPES.iter().position(|(known, _)| *known == ty),
            items: { TYPES.iter() }
                .map(|(ty, _)| kind_words(*ty, locale).into())
                .collect(),
        };
        let python = !script.is_javascript();
        let pick: Pick = Rc::new(move |form, choice, _, cx| {
            let rows = form.script_mut().map(|script| &mut script.results);
            let row = rows.and_then(|rows| rows.iter_mut().find(|row| row.key == key));
            if let (Some(row), Some((ty, _))) = (row, TYPES.get(choice))
                && row.ty != *ty
            {
                row.ty = *ty;
                if python {
                    row.to.input.update(cx, |i, _| {
                        i.set_result_name(variables::type_tile(*ty).family)
                    });
                }
                row.columns.clear();
                // The variable holds something else.
                row.to.variable = None;
            }
        });
        let kind = self.choice(form, kind, &one.focus[0], parts, pick, cx);
        let remove = self.item_button(
            format!("script-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            &one.focus[1],
            move |form, window, cx| {
                let Some(script) = form.script_mut() else {
                    return;
                };
                script.results.retain(|one| one.key != key);
                window.focus(&script.focus[1].clone(), cx);
            },
            cx,
        );
        let items = self.document.editable().map(|draft| {
            let variables = draft.document().variables();
            let names = file_form::name_counts(variables);
            let fit = draft.document().destinations().filter(|one| one.ty == ty);
            fit.map(|one| (one.id.clone(), file_form::variable_label(one, &names)))
                .collect()
        });
        let label = say("Save it as", "Lưu thành");
        let to = self.typed_or_chosen(
            form,
            &one.to,
            Named {
                place: Open::Rule(key, Part::Value(0)),
                id: format!("script-{key}-to").into(),
                label: format!("{name}, {label}").into(),
                button: say("Use existing data", "Dùng dữ liệu hiện có"),
                gone: locale.label(GONE),
                icon: Icon::Variable,
                type_again: Some(say("Make a new data item", "Tạo mục dữ liệu mới")),
                kind: ty,
                items: items.unwrap_or_default(),
            },
            move |form| {
                let mut rows = form.script_mut()?.results.iter_mut();
                Some(&mut rows.find(|row| row.key == key)?.to)
            },
            parts,
            cx,
        );
        let same = is_empty(&one.to, cx).then(|| {
            say(
                "Leave blank to use the name in code.",
                "Để trống thì lấy tên trong code.",
            )
        });
        let place = Spot::Item(script.inputs.len() + 1 + at);
        let problem = form.problem.as_ref().filter(|p| p.at == place);
        if python {
            return div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(68.)).child(name_line(
                            ("", ""),
                            &one.name,
                            format!("script-{key}-name"),
                            theme,
                        )))
                        .child(div().w(px(120.)).child(kind))
                        .child(Icon::Right.glyph(theme.muted))
                        .child(div().flex_1().min_w_0().child(to))
                        .child(remove.mr(px(-8.))),
                )
                .children(problem.map(|one| problem_line("script-problem", one.words, theme)))
                .into_any_element();
        }
        item_card(format!("script-{key}"), name, problem.is_some(), theme)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(name_line(
                        ("", ""),
                        &one.name,
                        format!("script-{key}-name"),
                        theme,
                    )))
                    .child(
                        div()
                            .w(px(if script.is_javascript() { 130. } else { 153. }))
                            .flex_none()
                            .child(kind),
                    )
                    .child(remove),
            )
            .child(
                parts
                    .field_group(
                        SharedString::from(format!("script-{key}-to-group")),
                        label,
                        to,
                        None,
                    )
                    .flex_none(),
            )
            .children(same.map(|words| parts.note(words)))
            .children(problem.map(|one| problem_line("script-problem", one.words, theme)))
            .into_any_element()
    }

    /// The code, Try, and what the last try gave.
    pub(super) fn script_side(
        &self,
        form: &TableForm,
        script: &Script,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let host = cx.weak_entity();
        let editor = script
            .editor
            .view(locale, 240., move |request, window, cx| {
                if let Some(host) = host.upgrade() {
                    host.update(cx, |studio, cx| studio.script_request(request, window, cx));
                }
            });
        let wrong = form.problem.as_ref().filter(|p| p.at == Spot::Code);
        let state = match form.preview.state {
            preview::State::Working => {
                State::Disabled(say("The code is running.", "Code đang chạy."))
            }
            _ => State::Rest,
        };
        let again = || {
            parts
                .state(state)
                .button(
                    "script-try",
                    Button::Secondary,
                    say("Try", "Chạy thử"),
                    Some(Icon::Start),
                )
                .debug_selector(|| "script-try".into())
                .flex_none()
                .track_focus(&script.focus[3])
                .on_click(cx.listener(|studio, _, window, cx| studio.try_script(window, cx)))
        };
        let (language, rights) = if script.is_javascript() {
            (
                "JavaScript",
                say(
                    "No file or network access.",
                    "Code không thể truy cập tệp hoặc mạng.",
                ),
            )
        } else {
            (
                "Python",
                say(
                    "Python runs with your permissions.",
                    "Python chạy với quyền của bạn.",
                ),
            )
        };
        let edge = match wrong {
            Some(_) => theme.danger,
            None => theme.border,
        };
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(language))
                    .when(!script.is_javascript(), |el| {
                        let hint = say(
                            "Press Esc, then Tab to leave the editor.",
                            "Nhấn Esc rồi Tab để rời trình soạn thảo.",
                        );
                        el.child(
                            div()
                                .id("script-help")
                                .role(Role::Note)
                                .aria_label(hint)
                                .tooltip(commands::tip(theme, hint))
                                .child(Icon::Info.glyph(theme.muted)),
                        )
                    })
                    .child(
                        parts
                            .note(rights)
                            .flex_1()
                            .text_right()
                            .id("script-rights")
                            .role(Role::Note)
                            .aria_label(rights)
                            .debug_selector(|| "script-rights".into()),
                    ),
            )
            .child(
                div()
                    .id("script-code")
                    .debug_selector(|| "script-code".into())
                    // The editor hears its own keys only below this.
                    .key_context("LensweftKit")
                    .flex_1()
                    .min_h(px(80.))
                    .overflow_hidden()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(edge))
                    .when(!script.is_javascript() && wrong.is_none(), |e| {
                        e.border_0().bg(rgb(theme.panel))
                    })
                    .child(editor),
            )
            .children(wrong.map(|one| problem_line("script-problem", one.words, theme)))
            .when(script.can_try, |side| {
                side.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .child(again())
                        .child(parts.note("Ctrl+Enter")),
                )
                .children(self.script_answer(form, script, theme, cx))
            })
    }

    /// Below the code: a file to choose, that it works, or what it gave.
    fn script_answer(
        &self,
        form: &TableForm,
        script: &Script,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let locale = form.place.locale;
        let preview = &form.preview;
        let note = |words: SharedString| {
            div()
                .id("table-form-rows-note")
                .debug_selector(|| "table-form-rows-note".into())
                .role(Role::Status)
                .aria_label(words.clone())
                .flex_none()
                .whitespace_normal()
                .text_color(rgb(theme.muted))
                .child(words)
        };
        match &preview.state {
            preview::State::None(words) => {
                return Some(note(words.clone()).into_any_element());
            }
            preview::State::Files => {
                let words = locale.label(Msg::Source(
                    "Choose the file to try the code with. Only the steps before this one run.",
                    "Chọn tệp để chạy thử code. Chỉ các bước trước bước này được chạy.",
                ));
                let files = preview.files.as_ref();
                let files = files.map(|files| self.run_file_rows(files, theme, cx));
                let files = files.into_iter().flatten();
                let body = div().flex().flex_col().flex_none().gap_3();
                let body = body.child(note(words.into())).children(files);
                return Some(body.into_any_element());
            }
            preview::State::Stopped(words) => {
                let stopped = self.stopped_view(form, *words, theme, cx);
                return Some(stopped.into_any_element());
            }
            _ => {}
        }
        if let Some(waits) = self.waiting_words(form, theme, cx) {
            return Some(waits.into_any_element());
        }
        let last = script.last.as_ref()?;
        let shown = self.script_last(form, script, last, theme, cx);
        Some(shown.into_any_element())
    }

    fn script_last(
        &self,
        form: &TableForm,
        script: &Script,
        last: &Last,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let line = |words: &'static str| parts.note(words).flex_none();
        let old = last.tried != script.now(cx) || last.selection != form.preview.selection;
        let old = old.then(|| {
            line(say(
                "From before your last change. Try the code again.",
                "Kết quả từ trước lần sửa cuối. Hãy chạy thử lại.",
            ))
            .id("script-old")
            .debug_selector(|| "script-old".into())
        });
        let round = last.first_round.then(|| {
            line(say(
                "This step is in a loop. This is its first round.",
                "Bước này nằm trong vòng lặp. Đây là vòng đầu tiên.",
            ))
        });
        let problem = last.problem.as_ref().map(|(words, fix)| {
            let fix = fix.clone().map(|fix| {
                let Fix(name, ty) = &fix;
                let kind = kind_words(*ty, locale);
                let words = match locale {
                    Locale::En => format!("Add result {name} ({kind})"),
                    Locale::Vi => format!("Thêm kết quả {name} ({kind})"),
                };
                parts
                    .button("script-fix", Button::Secondary, words, Some(Icon::Plus))
                    .debug_selector(|| "script-fix".into())
                    .track_focus(&script.focus[4])
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        let fix = fix.clone();
                        // This button is gone after the press.
                        studio.change_table_form(window, cx, move |form, window, cx| {
                            if let Some(script) = form.script_mut() {
                                script.fix(fix, locale, cx);
                                let again = script.focus[3].clone();
                                window.focus(&again, cx);
                            }
                        });
                        studio.try_script(window, cx);
                    }))
            });
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_start()
                .gap_2()
                .child(problem_line("script-fault", words.clone(), theme))
                .children(fix)
        });
        let words = last.values.iter().filter_map(|one| {
            let Seen::Words(words) = &one.seen else {
                return None;
            };
            let kind = kind_words(one.ty, locale);
            let id = format!("script-value-{}", one.name);
            let shown = match words.is_empty() {
                true => say("(empty)", "(trống)").to_owned(),
                false => words.clone(),
            };
            Some(
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id)
                    .role(Role::Note)
                    .aria_label(format!("{}, {kind}: {shown}", one.name))
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(140.))
                            .flex_none()
                            .whitespace_normal()
                            .font_weight(FontWeight::MEDIUM)
                            .child(one.name.clone())
                            .child(parts.caption(kind)),
                    )
                    .child(div().flex_1().min_w_0().whitespace_normal().child(shown)),
            )
        });
        let tables = last.values.iter().filter_map(|one| match &one.seen {
            Seen::Table(rows, count) => Some((one, rows, *count)),
            Seen::Words(_) => None,
        });
        let tables: Vec<_> = tables.collect();
        let open = script.table.min(tables.len().saturating_sub(1));
        let choose = (tables.len() > 1).then(|| {
            let segments = parts.segments("script-tables", say("Tables", "Các bảng"));
            tables
                .iter()
                .enumerate()
                .fold(segments, |all, (at, (one, ..))| {
                    let id = SharedString::from(format!("script-table-{at}"));
                    all.child(
                        parts
                            .segment(id, one.name.clone(), at == open)
                            .flex_auto()
                            .debug_selector(move || format!("script-table-{at}"))
                            .track_focus(&one.focus)
                            .on_click(cx.listener(move |studio, _, _, cx| {
                                let picker = studio.picker.as_mut();
                                let form = picker.and_then(|picker| picker.table_form.as_mut());
                                if let Some(script) = form.and_then(TableForm::script_mut) {
                                    script.table = at;
                                    cx.notify();
                                }
                            })),
                    )
                })
        });
        let table = tables.get(open).map(|(one, rows, count)| {
            let total = locale.quantity(*count);
            let total = match locale {
                Locale::En if *count == 1 => format!("{}: 1 row", one.name),
                Locale::En => format!("{}: {total} rows", one.name),
                Locale::Vi => format!("{}: {total} hàng", one.name),
            };
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_2()
                .child(
                    div()
                        .id("script-table-total")
                        .debug_selector(|| "script-table-total".into())
                        .role(Role::Status)
                        .aria_label(total.clone())
                        .child(total),
                )
                .child(div().h(px(200.)).min_w_0().child(rows.view(&one.name, cx)))
        });
        let lines = (!last.lines.is_empty()).then(|| {
            let more = (last.omitted > 0).then(|| {
                let count = locale.quantity(last.omitted);
                parts.caption(match locale {
                    Locale::En => format!("{count} more lines are not shown."),
                    Locale::Vi => format!("Còn {count} dòng không được hiện."),
                })
            });
            div()
                .id("script-lines")
                .debug_selector(|| "script-lines".into())
                .role(Role::Log)
                .aria_label(say("What the code wrote", "Code đã ghi"))
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .border_t_1()
                .border_color(rgb(theme.border))
                .pt_2()
                .child(div().font_weight(FontWeight::MEDIUM).child("console.log"))
                .children(last.lines.iter().map(|line| {
                    let line = run_results::readable(line).to_string();
                    div().whitespace_normal().child(line)
                }))
                .children(more)
        });
        div()
            .id("script-answer")
            .debug_selector(|| "script-answer".into())
            .role(Role::Group)
            .aria_label(say("What the code gave", "Kết quả của code"))
            .min_h_0()
            .max_h(gpui::relative(0.42))
            .border_t_1()
            .border_color(rgb(theme.border))
            .pt_2()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(
                if last.problem.is_some() {
                    say("Error", "Lỗi")
                } else {
                    say("Results", "Kết quả")
                },
            ))
            .when(!script.is_javascript(), |answer| {
                let sample = say("From sample data", "Từ dữ liệu mẫu");
                answer.aria_description(sample).child(line(sample))
            })
            .children(old)
            .children(round)
            .children(problem)
            .children(words)
            .children(choose)
            .children(table)
            .children(lines)
    }

    /// The code of the saved step, what it gives, and the way to the form.
    pub(in crate::studio) fn saved_script_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        let step_kind = (action.id(), action.version());
        let setting = script_step_for(step_kind, node.bindings())?;
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let pin = DraftPin::current(self)?;
        let step = draft.selected.clone()?;
        let variables = draft.document().variables();
        let mut lines = setting.code.lines();
        let mut code: Vec<String> = { lines.by_ref().take(LINES) }
            .map(|line| line.chars().take(200).collect())
            .collect();
        if lines.next().is_some() {
            code.push("…".to_owned());
        }
        let results = setting.destinations(node.bindings()).map(|(_, id)| {
            let one = variables.iter().find(|one| one.id == *id);
            one.map_or(locale.label(GONE), |one| one.name.trim())
        });
        let results = results.collect::<Vec<_>>().join(", ");
        let parts = Parts::new(theme, Density::Compact);
        let open = Rc::new(
            move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let restore = studio.edit_all_focus.clone();
                studio.reopen_script_form(&pin, &step, restore, window, cx);
            },
        );
        let panel = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .id("saved-script")
                    .debug_selector(|| "saved-script".into())
                    .role(Role::Note)
                    .aria_label(SharedString::from(code.join("\n")))
                    .min_w_0()
                    .p_2()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .overflow_hidden()
                    .children(code.into_iter().map(|line| {
                        // An empty line keeps its height.
                        let line = if line.is_empty() { " ".into() } else { line };
                        div().truncate().child(line)
                    })),
            )
            .when(!results.is_empty(), |panel| {
                panel.child(
                    parts
                        .caption(format!("{} {results}", say("Result:", "Kết quả:")))
                        .whitespace_normal(),
                )
            })
            .when(step_kind == PYTHON_STEP, |panel| {
                panel.child(self.python_interpreter_field(None, theme, cx))
            })
            .child(self.edit_step_button("saved-script-edit", open, theme, cx));
        Some(panel.into_any_element())
    }
}

fn script_bindings(setting: &ScriptSetting, ids: &[Id]) -> Option<Bindings> {
    let names = setting.results.iter().map(|one| one.name.clone());
    Some(Bindings {
        inputs: [("script".to_owned(), Input::Json(setting.setting().ok()?))].into(),
        outputs: names.zip(ids.iter().cloned()).collect(),
    })
}

/// Show the access syntax around the editable name.
fn name_line(
    (before, after): (&'static str, &'static str),
    field: &ValueField,
    id: String,
    theme: Theme,
) -> Div {
    let syntax = |text: &'static str| {
        (!text.is_empty()).then(|| div().flex_none().text_color(rgb(theme.muted)).child(text))
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .children(syntax(before))
        .child(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .flex_1()
                .min_w_0()
                .child(field.input.clone()),
        )
        .children(syntax(after))
}

#[cfg(test)]
mod name_tests {
    use super::{code_name, free_code_name};

    #[std::prelude::v1::test]
    fn a_label_becomes_a_name_for_the_code() {
        for (label, name) in [
            ("Đơn hàng", "donHang"),
            ("Customer list", "customerList"),
            ("2026 orders", "_2026Orders"),
            ("…", "value"),
        ] {
            assert_eq!(code_name(label), name);
            assert!(lensweft_editor::script::is_name(&code_name(label)));
        }
        let taken = ["donHang".to_owned(), "donHang2".to_owned()];
        assert_eq!(free_code_name("donHang".into(), &taken), "donHang3");
    }
}
