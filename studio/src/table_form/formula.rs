//! Calculate a value: one line as in Excel, with the names of the workflow in
//! it. The form offers names and functions while the user types, and works the
//! line out for example values. Nothing of the workflow runs for that.
use super::*;
use crate::{
    catalog::Msg,
    ui::parts::{Button, Density, Parts},
};
use lensweft_editor::{
    Bindings, Date, Input, PriorTextTarget,
    formula::{FORMULA_STEP, Formula, Mistake, VARIABLE_TYPES, What, formula_step},
    workflow::DraftEditError,
};
use lensweft_runtime::runtime_v1::{Failure, Value, evaluate_formula};
use lensweft_wait::{Deadline, StopSignal};
use std::{collections::HashMap, ops::Range, time::Duration};
use view::{Choices, Pick, problem_line};

pub(super) const ID: &str = FORMULA_STEP.0;
pub(super) use crate::catalog::CALCULATE_NAME as NAME;
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the value", "Tên của giá trị"),
    name: Msg::Source("Value", "Giá trị"),
}];
/// The rows under the line while the user types.
const OFFERS: usize = 5;
/// The letters shown of the place that is wrong.
const EXCERPT: usize = 12;
/// The letters that Properties shows of a long line.
const SHOWN: usize = 400;
const GONE: Msg = Msg::Source("Data item not found", "Không tìm thấy mục dữ liệu");
const EXAMPLE: Msg = Msg::Source("Example value", "Giá trị thử");
const NOTHING: Msg = Msg::Source(
    "Type a formula, such as 2 + 3 or UPPER(\"abc\").",
    "Hãy nhập công thức, ví dụ 2 + 3 hoặc UPPER(\"abc\").",
);
const NOT_MADE: Msg = Msg::Source(
    "No step before this one always makes a value that the formula uses.",
    "Phía trước không có bước nào chắc chắn tạo ra một giá trị mà công thức dùng.",
);
const TOO_LARGE: Msg = Msg::Source(
    "The workflow would be too large to save. Take out some steps first.",
    "Quy trình sẽ quá lớn để lưu. Hãy bớt vài bước trước.",
);
const OWN_RESULT: Msg = Msg::Source(
    "The formula uses this data item. Choose another one for the result.",
    "Công thức đang dùng mục dữ liệu này. Hãy chọn mục khác cho kết quả.",
);
const OTHER_KIND: Msg = Msg::Source(
    "This data item holds a different kind of value than the formula gives. Choose another one, or create one.",
    "Mục dữ liệu này giữ kiểu giá trị khác với kết quả công thức. Hãy chọn mục khác hoặc tạo mục mới.",
);

const TARGET_GONE: Msg = Msg::Source(
    "The data item for the result is unavailable. Choose another one.",
    "Mục dữ liệu nhận kết quả không còn. Hãy chọn mục khác.",
);

/// What each function takes and gives, in the order of the menu.
const HELP: [(&str, Msg, Msg); 26] = [
    (
        "IF",
        Msg::Source("IF(condition, yes, no)", "IF(điều kiện, đúng, sai)"),
        Msg::Source("one of two values", "một trong hai giá trị"),
    ),
    (
        "AND",
        Msg::Source("AND(condition, …)", "AND(điều kiện, …)"),
        Msg::Source("whether all are true", "tất cả đều đúng?"),
    ),
    (
        "OR",
        Msg::Source("OR(condition, …)", "OR(điều kiện, …)"),
        Msg::Source("whether one is true", "có điều kiện nào đúng?"),
    ),
    (
        "NOT",
        Msg::Source("NOT(condition)", "NOT(điều kiện)"),
        Msg::Source("the opposite", "điều ngược lại"),
    ),
    (
        "TRIM",
        Msg::Source("TRIM(text)", "TRIM(văn bản)"),
        Msg::Source("without spare spaces", "bỏ khoảng trắng thừa"),
    ),
    (
        "UPPER",
        Msg::Source("UPPER(text)", "UPPER(văn bản)"),
        Msg::Source("in capital letters", "viết hoa hết"),
    ),
    (
        "LOWER",
        Msg::Source("LOWER(text)", "LOWER(văn bản)"),
        Msg::Source("in small letters", "viết thường hết"),
    ),
    (
        "LEFT",
        Msg::Source("LEFT(text, count)", "LEFT(văn bản, số ký tự)"),
        Msg::Source("the first letters", "các ký tự đầu"),
    ),
    (
        "RIGHT",
        Msg::Source("RIGHT(text, count)", "RIGHT(văn bản, số ký tự)"),
        Msg::Source("the last letters", "các ký tự cuối"),
    ),
    (
        "MID",
        Msg::Source(
            "MID(text, start, count)",
            "MID(văn bản, vị trí đầu, số ký tự)",
        ),
        Msg::Source("letters from the middle", "các ký tự ở giữa"),
    ),
    (
        "LEN",
        Msg::Source("LEN(text)", "LEN(văn bản)"),
        Msg::Source("how many letters", "số ký tự"),
    ),
    (
        "SUBSTITUTE",
        Msg::Source(
            "SUBSTITUTE(text, old, new)",
            "SUBSTITUTE(văn bản, chữ cũ, chữ mới)",
        ),
        Msg::Source("another word in its place", "thay chữ này bằng chữ khác"),
    ),
    (
        "REPT",
        Msg::Source("REPT(text, times)", "REPT(văn bản, số lần)"),
        Msg::Source("again and again", "lặp lại"),
    ),
    (
        "EXACT",
        Msg::Source("EXACT(text, text)", "EXACT(văn bản, văn bản)"),
        Msg::Source(
            "whether both are the same, capitals too",
            "giống hệt nhau, kể cả chữ hoa?",
        ),
    ),
    (
        "TEXT",
        Msg::Source("TEXT(date, \"dd/MM/yyyy\")", "TEXT(ngày, \"dd/MM/yyyy\")"),
        Msg::Source("a date as text", "ngày viết thành chữ"),
    ),
    (
        "TODAY",
        Msg::Source("TODAY()", "TODAY()"),
        Msg::Source("the day of the run", "ngày chạy"),
    ),
    (
        "DATE",
        Msg::Source("DATE(year, month, day)", "DATE(năm, tháng, ngày)"),
        Msg::Source("a date from its parts", "ghép thành ngày"),
    ),
    (
        "DAYS",
        Msg::Source("DAYS(end, start)", "DAYS(ngày cuối, ngày đầu)"),
        Msg::Source("days between two dates", "số ngày giữa hai ngày"),
    ),
    (
        "YEAR",
        Msg::Source("YEAR(date)", "YEAR(ngày)"),
        Msg::Source("its year", "năm"),
    ),
    (
        "MONTH",
        Msg::Source("MONTH(date)", "MONTH(ngày)"),
        Msg::Source("its month, 1 to 12", "tháng, 1 đến 12"),
    ),
    (
        "DAY",
        Msg::Source("DAY(date)", "DAY(ngày)"),
        Msg::Source("its day of the month", "ngày trong tháng"),
    ),
    (
        "WEEKDAY",
        Msg::Source("WEEKDAY(date, 2)", "WEEKDAY(ngày, 2)"),
        Msg::Source(
            "1 for Monday to 7 for Sunday",
            "1 là thứ Hai, 7 là Chủ nhật",
        ),
    ),
    (
        "ABS",
        Msg::Source("ABS(number)", "ABS(số)"),
        Msg::Source("without its minus", "bỏ dấu trừ"),
    ),
    (
        "MIN",
        Msg::Source("MIN(number, …)", "MIN(số, …)"),
        Msg::Source("the smallest", "số nhỏ nhất"),
    ),
    (
        "MAX",
        Msg::Source("MAX(number, …)", "MAX(số, …)"),
        Msg::Source("the largest", "số lớn nhất"),
    ),
    (
        "QUOTIENT",
        Msg::Source("QUOTIENT(number, by)", "QUOTIENT(số, số chia)"),
        Msg::Source("division without the remainder", "chia lấy phần nguyên"),
    ),
];

fn signature(name: &str) -> Option<Msg> {
    HELP.iter()
        .find(|(known, ..)| *known == name)
        .map(|(_, one, _)| *one)
}

/// One variable that a formula can read by its name.
struct Known {
    id: Id,
    ty: Scalar,
    /// No other one is written the same way.
    label: String,
    /// A step before this one makes it for certain.
    ready: bool,
}

/// An example for one variable. It stays while the form is open.
struct Sample {
    id: Id,
    ty: Scalar,
    field: ValueField,
    yes: bool,
    focus: [FocusHandle; 2],
}

pub(super) enum Tried {
    /// There is no right formula yet.
    None,
    Value(Value),
    Failed(Failure),
    /// The example of this variable cannot be read.
    Example(Id),
}

pub(super) struct Calculation {
    pub(super) text: ValueField,
    known: Vec<Known>,
    now: Result<Formula, Mistake>,
    /// Of the last right formula, so that the result does not flicker.
    ty: Scalar,
    samples: Vec<Sample>,
    pub(super) answer: Tried,
    /// The values, the functions.
    focus: [FocusHandle; 2],
    offers: [FocusHandle; OFFERS],
}

/// What the user is writing at the caret.
#[derive(Debug, Default, Eq, PartialEq)]
struct Typing {
    /// The started word, and whether it is a name after `[`.
    word: Option<(Range<usize>, bool)>,
    /// The part of the word before the caret.
    start: String,
    /// The function whose brackets are around the caret.
    inside: Option<String>,
}

fn typing(text: &str, caret: usize) -> Typing {
    let word_end = |from: usize| {
        let rest = &text[from..];
        from + rest
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(rest.len())
    };
    let mut brackets: Vec<Option<&str>> = Vec::new();
    let mut last: Option<&str> = None;
    let inside = |brackets: &[Option<&str>]| {
        let name = brackets.iter().rev().flatten().next();
        name.map(|name| name.to_uppercase())
    };
    let mut at = 0;
    while at < caret {
        let rest = &text[at..];
        let first = rest.chars().next().expect("the caret is after it");
        if first == '"' || first == '[' {
            let close = if first == '"' { '"' } else { ']' };
            // A doubled mark is a letter of the text or the name.
            let mut end = None;
            let mut letters = rest.char_indices().skip(1).peekable();
            while let Some((place, letter)) = letters.next() {
                if letter == close {
                    if letters.peek().is_some_and(|(_, next)| *next == close) {
                        letters.next();
                        continue;
                    }
                    end = Some(at + place + 1);
                    break;
                }
            }
            if end.is_none_or(|end| end > caret) {
                // The caret is in it.
                let word = (first == '[').then(|| {
                    let start = text[at + 1..caret].to_owned();
                    // A name that goes on after the caret is replaced whole.
                    (at..end.unwrap_or(caret), start)
                });
                let (word, start) = word.unzip();
                return Typing {
                    word: word.map(|range| (range, true)),
                    start: start.unwrap_or_default(),
                    inside: inside(&brackets),
                };
            }
            at = end.expect("it was there");
            last = None;
        } else if first.is_alphanumeric() {
            let end = word_end(at);
            if end >= caret {
                let called = text[end..].trim_start().starts_with('(');
                let word = (first.is_alphabetic() && !called).then_some((at..end, false));
                return Typing {
                    start: word
                        .as_ref()
                        .map(|_| text[at..caret].to_owned())
                        .unwrap_or_default(),
                    word,
                    inside: inside(&brackets),
                };
            }
            last = Some(&text[at..end]);
            at = end;
        } else {
            match first {
                '(' => brackets.push(last.take()),
                ')' => {
                    brackets.pop();
                    last = None;
                }
                _ if first.is_whitespace() => {}
                _ => last = None,
            }
            at += first.len_utf8();
        }
    }
    Typing {
        inside: inside(&brackets),
        ..Typing::default()
    }
}

/// A name as it stands in a formula.
fn in_brackets(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// A function with its first bracket, ready for its values.
fn opened(name: &str) -> String {
    match name {
        "TODAY" => "TODAY()".to_owned(),
        name => format!("{name}("),
    }
}

/// One row under the line.
struct Offer {
    words: String,
    help: &'static str,
    insert: String,
}

impl Calculation {
    fn new(known: Vec<Known>, text: &str, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let example = locale.label(Msg::Source("Example: 10 * 2", "Ví dụ: 10 * 2"));
        let label = locale.label(Msg::Source("Formula", "Công thức"));
        let stop = || cx.focus_handle().tab_stop(true);
        let focus = std::array::from_fn(|_| stop());
        let offers = std::array::from_fn(|_| stop());
        Self {
            text: ValueField::lines(text, example, label, cx),
            known,
            now: Err(Mistake {
                at: 0,
                what: What::Missing,
            }),
            ty: Scalar::Text,
            samples: Vec::new(),
            answer: Tried::None,
            focus,
            offers,
        }
    }

    pub(super) fn ty(&self) -> Scalar {
        self.ty
    }

    fn find(&self, name: &str) -> Option<(Id, Scalar)> {
        let exact = self.known.iter().find(|one| one.label == name);
        let one = exact.or_else(|| {
            let folded = name.to_lowercase();
            let mut same = self
                .known
                .iter()
                .filter(|one| one.label.to_lowercase() == folded);
            same.next().filter(|_| same.next().is_none())
        })?;
        Some((one.id.clone(), one.ty))
    }

    /// Read the line again, and work it out for the examples.
    pub(super) fn refresh(&mut self, locale: Locale, cx: &mut Context<Studio>) {
        let text = self.text.input.read(cx).value().to_owned();
        self.now = Formula::read(&text, &|name| self.find(name));
        self.answer = Tried::None;
        let Ok(formula) = &self.now else { return };
        self.ty = formula.ty();
        let used: Vec<_> = { formula.variables().into_iter() }
            .map(|(id, ty)| (id.clone(), ty))
            .collect();
        for (id, ty) in &used {
            if self.samples.iter().any(|one| one.id == *id) {
                continue;
            }
            let start = match ty {
                Scalar::Text => { self.known.iter() }
                    .find(|one| one.id == *id)
                    .map(|one| one.label.clone())
                    .unwrap_or_default(),
                Scalar::Integer => "1".to_owned(),
                Scalar::Date => crate::today::today().map_or_else(String::new, |d| d.to_string()),
                _ => String::new(),
            };
            self.samples.push(Sample {
                id: id.clone(),
                ty: *ty,
                field: ValueField::named(&start, locale.label(EXAMPLE), cx),
                yes: true,
                focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            });
        }
        let mut values = HashMap::new();
        for (id, _) in used {
            let sample = self.samples.iter().find(|one| one.id == id);
            let sample = sample.expect("each used variable has one");
            let typed = sample.field.input.read(cx).value();
            let value = match sample.ty {
                Scalar::Text => Some(Value::Text(typed.to_owned())),
                Scalar::Integer => typed.trim().parse().ok().map(Value::Integer),
                Scalar::Date => Date::from_wire(typed.trim()).map(Value::Date),
                _ => Some(Value::Boolean(sample.yes)),
            };
            let Some(value) = value else {
                self.answer = Tried::Example(id);
                return;
            };
            values.insert(id, value);
        }
        // The text in a formula is short, so this takes no time worth a thread.
        let Ok(deadline) = Deadline::after(Duration::from_secs(1)) else {
            return;
        };
        let control = StopSignal::default().control();
        let today = crate::today::today();
        self.answer = match evaluate_formula(formula, &values, today, &control, deadline) {
            Ok(value) => Tried::Value(value),
            Err(failure) => Tried::Failed(failure),
        };
    }

    /// The examples that the formula of now needs, in the order of its values.
    fn used_samples(&self) -> impl Iterator<Item = &Sample> {
        let used = match (&self.now, &self.answer) {
            (Ok(formula), _) => formula.variables(),
            _ => Vec::new(),
        };
        used.into_iter()
            .filter_map(|(id, _)| self.samples.iter().find(|one| one.id == *id))
    }

    /// The formula is complete, so there is an answer to show or an example to
    /// give.
    pub(super) fn has_answer(&self) -> bool {
        !matches!(self.answer, Tried::None) || self.used_samples().next().is_some()
    }

    /// Whether a value of the formula may not be there when the step runs.
    fn lost(&self) -> bool {
        let used = self.now.iter().flat_map(Formula::variables);
        let mut known = used.map(|(id, _)| self.known.iter().find(|one| one.id == *id));
        known.any(|one| one.is_none_or(|one| !one.ready))
    }

    fn typing(&self, cx: &App) -> Typing {
        let input = self.text.input.read(cx);
        typing(input.value(), input.caret())
    }

    /// What can be written in the place of the started word.
    fn offers(
        &self,
        typing: &Typing,
        result: Option<&Id>,
        locale: Locale,
    ) -> (Range<usize>, Vec<Offer>) {
        let Some((range, in_name)) = &typing.word else {
            return (0..0, Vec::new());
        };
        let start = typing.start.trim_start().to_lowercase();
        let names = self.ready(result);
        let names = names.filter(|one| one.label.to_lowercase().starts_with(&start));
        let names = names.map(|one| Offer {
            words: one.label.clone(),
            help: steps_place::kind(one.ty, locale),
            insert: in_brackets(&one.label),
        });
        let functions = HELP
            .iter()
            .filter(|(name, ..)| !in_name && name.to_lowercase().starts_with(&start));
        let functions = functions.map(|(name, words, help)| Offer {
            words: locale.label(*words).to_owned(),
            help: locale.label(*help),
            insert: opened(name),
        });
        (range.clone(), names.chain(functions).take(OFFERS).collect())
    }

    fn ready(&self, result: Option<&Id>) -> impl Iterator<Item = &Known> {
        let known = self.known.iter();
        known.filter(move |one| one.ready && Some(&one.id) != result)
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let mut samples = self.samples.iter().map(|one| &one.field);
        self.text.input.read(cx).is_composing()
            || samples.any(|field| field.input.read(cx).is_composing())
    }

    /// The line with its offers, then the two lists.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let (_, offers) = self.offers(&self.typing(cx), None, Locale::En);
        let mut line = vec![self.text.input.focus_handle(cx)];
        line.extend(self.offers.iter().take(offers.len()).cloned());
        vec![line, self.focus.to_vec()]
    }

    /// The examples beside the settings.
    pub(super) fn side_stops(&self, cx: &App) -> Vec<FocusHandle> {
        self.used_samples()
            .flat_map(|one| match one.ty {
                Scalar::Boolean => one.focus.to_vec(),
                _ => vec![one.field.input.focus_handle(cx)],
            })
            .collect()
    }

    pub(super) fn part_focus(&self, place: Open) -> Option<FocusHandle> {
        match place {
            Open::Option(at) => self.focus.get(at).cloned(),
            _ => None,
        }
    }

    pub(super) fn line_focus(&self, cx: &App) -> FocusHandle {
        self.text.input.focus_handle(cx)
    }

    pub(super) fn config(&self, locale: Locale) -> Result<Formula, Problem> {
        let wrong = |words| Problem {
            at: Spot::Item(0),
            words,
        };
        match &self.now {
            Ok(_) if self.lost() => Err(wrong(locale.label(NOT_MADE))),
            Ok(formula) => Ok(formula.clone()),
            Err(mistake) => Err(wrong(mistake_words(mistake.what, locale))),
        }
    }

    /// Put this in the line and go on typing after it.
    fn insert(
        &mut self,
        range: Range<usize>,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        let input = self.text.input.clone();
        window.focus(&input.focus_handle(cx), cx);
        input.update(cx, |input, cx| input.put_text(range, words, window, cx));
    }
}

fn mistake_words(what: What, locale: Locale) -> &'static str {
    locale.label(match what {
        What::Missing => Msg::Source(
            "The formula is not finished. A value is missing at the end.",
            "Công thức chưa xong. Còn thiếu một giá trị ở cuối.",
        ),
        What::Unexpected => Msg::Source(
            "This cannot stand here. Text goes in \"quotes\", names in [brackets].",
            "Chỗ này không viết như vậy được. Văn bản đặt trong \"ngoặc kép\", tên biến trong [ngoặc vuông].",
        ),
        What::Unclosed => Msg::Source(
            "What starts here is not closed.",
            "Phần bắt đầu từ đây chưa được đóng ngoặc.",
        ),
        What::UnknownFunction => Msg::Source(
            "There is no function with this name.",
            "Không có hàm nào tên này.",
        ),
        What::UnknownVariable => Msg::Source(
            "The workflow has no value with this name.",
            "Quy trình không có giá trị nào tên này.",
        ),
        What::Number => Msg::Source(
            "Only whole numbers can be used here.",
            "Ở đây chỉ dùng được số nguyên.",
        ),
        What::Inputs(_) => Msg::Source(
            "These values do not fit here.",
            "Các giá trị này không hợp ở đây.",
        ),
        What::DayPattern => Msg::Source(
            "Write the date as \"yyyy-MM-dd\", \"dd/MM/yyyy\" or \"MM/dd/yyyy\".",
            "Hãy viết ngày theo \"yyyy-MM-dd\", \"dd/MM/yyyy\" hoặc \"MM/dd/yyyy\".",
        ),
        What::TooLong => Msg::Source(
            "The formula is too long. Use two steps.",
            "Công thức quá dài. Hãy dùng hai bước.",
        ),
    })
}

/// Where the mistake is, or how the function is written.
fn mistake_place(mistake: Mistake, text: &str, locale: Locale) -> Option<String> {
    if let What::Inputs(function) = mistake.what
        && let Some(words) = signature(function.name())
    {
        let lead = locale.label(Msg::Source("Write it like this:", "Cách viết:"));
        return Some(format!("{lead} {}", locale.label(words)));
    }
    let rest = text.get(mistake.at..)?.trim();
    if rest.is_empty() {
        return None;
    }
    let mut shown: String = rest.chars().take(EXCERPT).collect();
    if rest.chars().count() > EXCERPT {
        shown.push('…');
    }
    let lead = locale.label(Msg::Source("Look at:", "Xem chỗ:"));
    Some(format!("{lead} {shown}"))
}

/// Why the examples give no value.
fn failure_words(failure: Failure, locale: Locale) -> String {
    run_results::data_message(failure, locale).unwrap_or_else(|| {
        locale
            .label(Msg::Source(
                "The formula gives no value for these examples.",
                "Công thức không cho ra giá trị với các ví dụ này.",
            ))
            .to_owned()
    })
}

/// The variables of the workflow that a formula can read.
fn known(draft: &Draft, made: &[&Id]) -> Vec<Known> {
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let fit = { variables.iter() }.filter(|one| VARIABLE_TYPES.contains(&one.ty));
    let mut known: Vec<Known> = fit
        .map(|one| Known {
            id: one.id.clone(),
            ty: one.ty,
            label: file_form::variable_label(one, &names).trim().to_owned(),
            ready: made.contains(&&one.id),
        })
        .collect();
    // Two names that differ only in the spaces around them.
    let labels: Vec<_> = known.iter().map(|one| one.label.clone()).collect();
    for one in &mut known {
        if labels.iter().filter(|label| **label == one.label).count() > 1 {
            one.label = format!("{} · {}", one.label, one.id.as_str());
        }
    }
    known
}

/// The formula with the names of the workflow.
fn written(formula: &Formula, known: &[Known], locale: Locale) -> String {
    formula.write(&|id| {
        let one = known.iter().find(|one| one.id == *id);
        one.map_or(locale.label(GONE).to_owned(), |one| one.label.clone())
    })
}

/// Variables that can hold what a formula gives.
pub(super) fn results(draft: &Draft) -> Vec<(Id, String)> {
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let fit = { variables.iter() }
        .filter(|one| one.scope != Scope::Input && VARIABLE_TYPES.contains(&one.ty));
    fit.map(|one| (one.id.clone(), file_form::variable_label(one, &names)))
        .collect()
}

/// Whether the step has this form.
pub(in crate::studio) fn holds_formula(action: &Action) -> bool {
    let Action::Catalog(node) = action else {
        return false;
    };
    (action.id(), action.version()) == FORMULA_STEP && formula_step(node.bindings()).is_some()
}

impl TableForm {
    pub(super) fn formula(&self) -> Option<&Calculation> {
        match &self.kind {
            Kind::Formula(one) => Some(one),
            _ => None,
        }
    }

    pub(super) fn formula_mut(&mut self) -> Option<&mut Calculation> {
        match &mut self.kind {
            Kind::Formula(one) => Some(one),
            _ => None,
        }
    }
}

impl Studio {
    /// Open the form for a new step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_formula_form(
        &mut self,
        saved: Option<&CatalogAction>,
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
        let Some(draft) = self.document.editable() else {
            return;
        };
        let target = match &picker.saved_table {
            Some(step) => PriorTextTarget::Saved {
                workflow: &step.workflow,
                revision: step.revision,
                node: &step.node_id,
            },
            None => PriorTextTarget::Insert(&place.slot),
        };
        let made = draft.editor().sources_of_step(FORMULA_STEP, target);
        let known = known(draft, &made.unwrap_or_default());
        let text = match saved {
            Some(node) => {
                let Some((formula, _)) = formula_step(node.bindings()) else {
                    return;
                };
                written(&formula, &known, locale)
            }
            None => String::new(),
        };
        let kind = Kind::Formula(Box::new(Calculation::new(known, &text, locale, cx)));
        self.show_table_form(place, kind, saved, window, cx);
    }

    /// The saved step in a popup of its own, from Properties.
    pub(in crate::studio) fn reopen_formula_form(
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
        let Action::Catalog(node) = action.clone() else {
            return;
        };
        let target =
            lensweft_editor::workflow::column_identity::authoring_provider::SavedTableTarget {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                node_id: step.clone(),
            };
        let after = draft.target_after_selection();
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.saved_table = Some(target);
            self.open_formula_form(Some(&node), window, cx);
        }
    }

    /// Read the open formula again.
    pub(super) fn refresh_formula(&mut self, cx: &mut Context<Self>) {
        let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
        let Some(form) = form else { return };
        let locale = form.place.locale;
        if let Some(formula) = form.formula_mut() {
            formula.refresh(locale, cx);
            cx.notify();
        }
    }

    pub(super) fn edit_with_formula_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        // What was typed last counts, even when its change is not told yet.
        self.refresh_formula(cx);
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let Config::Formula(formula) = form.kind.config(locale, cx)? else {
            return Err(stale());
        };
        let (values, declare) = self.table_form_results(form, cx)?;
        let [result] = &values[..] else {
            return Err(stale());
        };
        let wrong = |words: Msg| Problem {
            at: Spot::Result(0),
            words: locale.label(words),
        };
        if formula.variables().iter().any(|(id, _)| *id == result) {
            return Err(wrong(OWN_RESULT));
        }
        if declare.is_empty() {
            let draft = self.document.editable().ok_or_else(stale)?;
            let mut variables = draft.document().variables().iter();
            match variables.find(|one| one.id == *result) {
                None => return Err(wrong(TARGET_GONE)),
                Some(one) if one.ty != formula.ty() => return Err(wrong(OTHER_KIND)),
                Some(_) => {}
            }
        }
        let setting = formula.setting().map_err(|_| stale())?;
        let bindings = Bindings {
            inputs: [("formula".to_owned(), Input::Json(setting))].into(),
            outputs: [("value".to_owned(), result.clone())].into(),
        };
        let saved = picker.saved_table.as_ref().map(|step| step.node_id.clone());
        let target = picker.target.clone();
        let anchor = (saved.is_none())
            .then(|| self.capture_insert_edit_point(&target, window))
            .flatten();
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        let slot = saved.is_none().then_some(&target.slot);
        draft
            .write_step(FORMULA_STEP, slot, saved, bindings, declare)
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

    /// The blocks of the settings, one for each of `Calculation::blocks`.
    pub(super) fn formula_settings(
        &self,
        form: &TableForm,
        formula: &Calculation,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let label = say("Formula", "Công thức");
        let result = form.result.first().and_then(|one| one.variable.as_ref());
        let typing = formula.typing(cx);
        let (range, offers) = formula.offers(&typing, result, locale);
        let line = parts
            .field_group(
                "formula-line-group",
                label,
                div()
                    .id("formula-line")
                    .debug_selector(|| "formula-line".into())
                    .child(formula.text.input.clone()),
                None,
            )
            .flex_none();
        let help = self.formula_help(form, formula, &typing, offers.is_empty(), theme, cx);
        let offers = (!offers.is_empty())
            .then(|| self.formula_offers(formula, range, offers, theme, locale, cx));
        let values: Vec<_> = formula.ready(result).collect();
        let list = |at: usize, id: &'static str, label: &'static str, items, inserts| {
            let choices = Choices {
                place: Open::Option(at),
                id: id.into(),
                label: label.into(),
                words: label.into(),
                chosen: None,
                items,
            };
            let inserts: Vec<String> = inserts;
            let pick: Pick = Rc::new(move |form, choice, window, cx| {
                let (Some(formula), Some(words)) = (form.formula_mut(), inserts.get(choice)) else {
                    return;
                };
                let caret = formula.text.input.read(cx).caret();
                let place = match formula.typing(cx).word {
                    Some((range, true)) => range,
                    _ => caret..caret,
                };
                formula.insert(place, words, window, cx);
            });
            let list = self.choice(form, choices, &formula.focus[at], parts, pick, cx);
            div().flex_1().min_w_0().child(list)
        };
        let names = values.iter().map(|one| {
            let kind = steps_place::kind(one.ty, locale);
            format!("{} · {kind}", one.label).into()
        });
        let functions = HELP
            .iter()
            .map(|(_, words, help)| {
                format!("{} · {}", locale.label(*words), locale.label(*help)).into()
            })
            .collect();
        let lists = div()
            .flex()
            .flex_none()
            .gap_2()
            .children((!values.is_empty()).then(|| {
                list(
                    0,
                    "formula-values",
                    say("Insert a value", "Chèn giá trị"),
                    names.collect(),
                    values.iter().map(|one| in_brackets(&one.label)).collect(),
                )
            }))
            .child(list(
                1,
                "formula-functions",
                say("Insert a function", "Chèn hàm"),
                functions,
                HELP.iter().map(|(name, ..)| opened(name)).collect(),
            ));
        vec![
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .child(line)
                .children(offers)
                .child(help)
                .into_any_element(),
            lists.into_any_element(),
        ]
    }

    /// The words that fit what is typed, as a list under the line.
    fn formula_offers(
        &self,
        formula: &Calculation,
        range: Range<usize>,
        offers: Vec<Offer>,
        theme: Theme,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let compact = Parts::new(theme, Density::Compact);
        let before = formula.text.input.read(cx).value().to_owned();
        let before: SharedString = before.into();
        let rows = offers.into_iter().zip(&formula.offers).enumerate();
        let rows = rows.map(|(at, (offer, focus))| {
            let selector = format!("formula-offer-{at}");
            let (insert, range, before) = (offer.insert, range.clone(), before.clone());
            compact
                .button(
                    SharedString::from(selector.clone()),
                    Button::Quiet,
                    format!("{}, {}", offer.words, offer.help),
                    None,
                )
                .debug_selector(move || selector)
                .track_focus(focus)
                .w_full()
                .justify_between()
                .gap_3()
                .child(div().min_w_0().truncate().child(offer.words))
                .child(compact.caption(offer.help))
                .on_click(cx.listener(move |studio, _, window, cx| {
                    let (insert, range, before) = (&insert, range.clone(), &before);
                    studio.change_table_form(window, cx, |form, window, cx| {
                        let Some(formula) = form.formula_mut() else {
                            return;
                        };
                        // The place belongs to the line that was painted.
                        if formula.text.input.read(cx).value() == before.as_ref() {
                            formula.insert(range, insert, window, cx);
                        }
                    });
                }))
        });
        div()
            .id("formula-offers")
            .debug_selector(|| "formula-offers".into())
            .role(Role::Group)
            .aria_label(locale.label(Msg::Source("Suggestions", "Gợi ý")))
            .flex()
            .flex_col()
            .flex_none()
            .p_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .children(rows)
    }

    /// One line under the formula: what is wrong with it, or how the function
    /// around the caret is written.
    fn formula_help(
        &self,
        form: &TableForm,
        formula: &Calculation,
        typing: &Typing,
        alone: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = form.place.locale;
        let text = formula.text.input.read(cx).value();
        let place = match &formula.now {
            Err(mistake) if !text.trim().is_empty() => mistake_place(*mistake, text, locale),
            _ => None,
        };
        let with_place = |words: &str| match &place {
            Some(place) => format!("{words} {place}"),
            None => words.to_owned(),
        };
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(0));
        if let Some(problem) = problem {
            let words = match text.trim().is_empty() {
                true => locale.label(NOTHING).to_owned(),
                false => with_place(problem.words),
            };
            return problem_line("formula-problem", words, theme).into_any_element();
        }
        let inside = typing.inside.as_deref().and_then(signature);
        let words = if text.trim().is_empty() {
            locale.label(NOTHING).to_owned()
        } else if let Some(words) = inside.filter(|_| alone && formula.now.is_err()) {
            locale.label(words).to_owned()
        } else {
            match &formula.now {
                Err(mistake) => with_place(mistake_words(mistake.what, locale)),
                Ok(_) if formula.lost() => locale.label(NOT_MADE).to_owned(),
                Ok(_) => {
                    let lead = locale.label(Msg::Source("Gives:", "Cho ra:"));
                    format!("{lead} {}", steps_place::kind(formula.ty, locale))
                }
            }
        };
        let words = SharedString::from(words);
        Parts::new(theme, Density::Compact)
            .caption(words.clone())
            .id("formula-help")
            .debug_selector(|| "formula-help".into())
            .role(Role::Status)
            .aria_label(words)
            .flex_none()
            .whitespace_normal()
            .into_any_element()
    }

    /// The formula worked out for examples, beside the settings.
    pub(super) fn formula_side(
        &self,
        form: &TableForm,
        formula: &Calculation,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Comfortable);
        let note = |words: &'static str| {
            Parts::new(theme, Density::Compact)
                .caption(words)
                .flex_none()
                .whitespace_normal()
        };
        let samples: Vec<_> = formula
            .used_samples()
            .enumerate()
            .map(|(at, sample)| {
                let name = { formula.known.iter() }
                    .find(|one| one.id == sample.id)
                    .map_or(locale.label(GONE).to_owned(), |one| one.label.clone());
                let selector = format!("formula-example-{at}");
                let field = match sample.ty {
                    Scalar::Boolean => {
                        let id = sample.id.clone();
                        let answer = |yes: bool, words, key: &str| {
                            let id = id.clone();
                            self.choice_segment(
                                format!("{selector}-{key}"),
                                words,
                                sample.yes == yes,
                                &sample.focus[usize::from(!yes)],
                                move |form: &mut TableForm| {
                                    let samples = form.formula_mut().map(|one| &mut one.samples);
                                    let sample = samples
                                        .and_then(|all| all.iter_mut().find(|one| one.id == id));
                                    if let Some(sample) = sample {
                                        sample.yes = yes;
                                    }
                                },
                                cx,
                            )
                        };
                        Parts::new(theme, Density::Compact)
                            .segments(
                                SharedString::from(format!("{selector}-answers")),
                                name.clone(),
                            )
                            .child(answer(true, say("Yes", "Có"), "yes"))
                            .child(answer(false, say("No", "Không"), "no"))
                            .into_any_element()
                    }
                    _ => sample.field.input.clone().into_any_element(),
                };
                let wrong = matches!(&formula.answer, Tried::Example(id) if *id == sample.id);
                let wrong = wrong.then(|| {
                    let words = match sample.ty {
                        Scalar::Date => say(
                            "Write a date as 2026-12-31.",
                            "Hãy viết ngày như 2026-12-31.",
                        ),
                        _ => say("Write a whole number.", "Hãy nhập số nguyên."),
                    };
                    problem_line("formula-example-problem", words, theme)
                });
                let found = selector.clone();
                parts
                    .field_group(
                        SharedString::from(selector),
                        name,
                        div().flex().flex_col().gap_1().child(field).children(wrong),
                        None,
                    )
                    .debug_selector(move || found)
                    .flex_none()
            })
            .collect();
        let (words, ready) = match &formula.answer {
            Tried::Value(value) => (results::shown_text(value, locale), true),
            Tried::Failed(failure) => (failure_words(*failure, locale), false),
            Tried::None | Tried::Example(_) => (
                say(
                    "The result shows here as soon as the formula is complete.",
                    "Kết quả hiện ở đây ngay khi công thức hoàn chỉnh.",
                )
                .to_owned(),
                false,
            ),
        };
        let words = SharedString::from(words);
        let kind = ready.then(|| steps_place::kind(formula.ty, locale));
        let answer = div()
            .id("formula-answer")
            .debug_selector(|| "formula-answer".into())
            .role(Role::Status)
            .aria_label(match kind {
                Some(kind) => format!("{}: {words}, {kind}", say("Result", "Kết quả")).into(),
                None => words.clone(),
            })
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .children(kind.map(&note))
            .child(
                div()
                    .whitespace_normal()
                    .when(!ready, |line| line.text_color(rgb(theme.muted)))
                    .when(ready, |line| {
                        line.text_size(px(metrics::TITLE))
                            .line_height(px(metrics::TITLE_LINE))
                    })
                    .child(words),
            );
        let lead = (!samples.is_empty()).then(|| {
            note(say(
                "Change the examples to see what the formula gives. They are not saved.",
                "Đổi các ví dụ để xem công thức cho ra gì. Ví dụ không được lưu.",
            ))
        });
        div().flex_1().min_w_0().min_h_0().child(
            div()
                .id("formula-try")
                .debug_selector(|| "formula-try".into())
                .size_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(metrics::SPACE_14))
                .children(lead)
                .children(samples)
                .child(answer),
        )
    }

    /// The formula of the saved step, where it goes, and the way to the form.
    pub(in crate::studio) fn saved_formula_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        if !holds_formula(action) {
            return None;
        }
        let locale = self.locale;
        let (formula, result) = formula_step(node.bindings())?;
        let pin = DraftPin::current(self)?;
        let step = draft.selected.clone()?;
        let mut text = written(&formula, &known(draft, &[]), locale);
        if let Some((end, _)) = text.char_indices().nth(SHOWN) {
            text.truncate(end);
            text.push('…');
        }
        let text = SharedString::from(text);
        let mut variables = draft.document().variables().iter();
        let result = variables.find(|one| one.id == *result);
        let result = result.map_or(locale.label(GONE), |one| one.name.trim());
        let open = Rc::new(
            move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let restore = studio.edit_all_focus.clone();
                studio.reopen_formula_form(&pin, &step, restore, window, cx);
            },
        );
        let panel = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .id("saved-formula")
                    .debug_selector(|| "saved-formula".into())
                    .role(Role::Note)
                    .aria_label(text.clone())
                    .min_w_0()
                    .p_2()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .whitespace_normal()
                    .child(text),
            )
            .child(
                Parts::new(theme, Density::Compact)
                    .caption(format!(
                        "{} {result}",
                        locale.label(Msg::Source("Result:", "Kết quả:"))
                    ))
                    .whitespace_normal(),
            )
            .child(self.edit_step_button("saved-formula-edit", open, theme, cx));
        Some(panel.into_any_element())
    }
}

#[cfg(test)]
mod typing_tests {
    use super::*;
    use lensweft_editor::formula::Function;

    /// `|` is the caret.
    fn at(text: &str) -> (Typing, String) {
        let caret = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        (typing(&text, caret), text)
    }

    fn word(text: &str) -> Option<(String, bool, String)> {
        let (found, text) = at(text);
        let (range, in_name) = found.word?;
        Some((text[range].to_owned(), in_name, found.start))
    }

    #[std::prelude::v1::test]
    fn the_word_at_the_caret_is_the_one_that_is_replaced() {
        let some = |word: &str, in_name, start: &str| Some((word.into(), in_name, start.into()));
        assert_eq!(word("TR|"), some("TR", false, "TR"));
        assert_eq!(word("1 + TR|I"), some("TRI", false, "TR"));
        assert_eq!(word("[Cu|"), some("[Cu", true, "Cu"));
        assert_eq!(word("[Cu|stomer] & 1"), some("[Customer]", true, "Cu"));
        assert_eq!(word("[a]]b|] "), some("[a]]b]", true, "a]]b"));
        assert_eq!(word("Khá|ch"), some("Khách", false, "Khá"));
        for nothing in [
            "|",
            "TR|(1)",
            "\"TR|\"",
            "\"a\"\"TR|",
            "12|",
            "[a]|",
            "LEFT(|",
            "a |",
        ] {
            assert_eq!(word(nothing), None, "{nothing}");
        }
    }

    #[std::prelude::v1::test]
    fn the_function_around_the_caret_is_known() {
        let inside = |text: &str| at(text).0.inside;
        assert_eq!(inside("left(|").as_deref(), Some("LEFT"));
        assert_eq!(inside("IF(LEFT([a(], 2) = \"(\", |").as_deref(), Some("IF"));
        assert_eq!(inside("LEFT((1 + |").as_deref(), Some("LEFT"));
        assert_eq!(inside("LEFT([a], 1) & |"), None);
        assert_eq!(inside("1 + (|"), None);
    }

    #[std::prelude::v1::test]
    fn every_function_has_its_help() {
        let mut named: Vec<_> = Function::named().collect();
        let mut helped: Vec<_> = HELP.iter().map(|(name, ..)| *name).collect();
        for (name, words, _) in &HELP {
            assert!(Locale::En.label(*words).starts_with(&format!("{name}(")));
            assert!(Locale::Vi.label(*words).starts_with(&format!("{name}(")));
        }
        named.sort_unstable();
        helped.sort_unstable();
        assert_eq!(named, helped);
    }
}
