//! A value worked out from other values, written as in Excel:
//! `UPPER([Customer]) & " " & TEXT(TODAY() + 7, "dd/MM/yyyy")`.
//!
//! The list of functions is closed. A name is here only if it gives what Excel
//! gives for the same whole numbers, texts and days; one that would differ is
//! left out instead (MOD has another sign, ROUND needs decimals). Where a step
//! of the catalog does the same, `Function::work` names it, so a formula and a
//! step can never disagree. TRIM is no such step: it also takes the spaces that
//! are too many in the middle.
//!
//! A formula is saved as a tree with the IDs of its variables. The text is only
//! what a person types and reads.
use crate::{
    recipe::{DateStyle, MAX_BYTES},
    workflow::{typed_table::closed, JsonError, JsonLiteral},
    Bindings, Id, Input, Scalar,
};
use serde_json::{json, Value};

mod text;

pub use text::{Mistake, What};

/// The longest formula that can be typed.
pub const MAX_SOURCE: usize = 4096;
/// Values and functions in one formula.
pub const MAX_PARTS: usize = 256;
/// Functions inside each other. A saved formula is two levels deep for each of
/// them, and has to fit into a file inside of many loops.
pub const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Function {
    Upper,
    Lower,
    Length,
    Repeat,
    Substitute,
    Exact,
    Trim,
    Left,
    Right,
    Middle,
    Join,
    /// A day as a text, in one of the ways to write it.
    DateText(DateStyle),
    Add,
    Subtract,
    Multiply,
    Negate,
    Absolute,
    Least,
    Most,
    Quotient,
    Today,
    Days,
    Year,
    Month,
    Day,
    /// The day of a year, a month and a day, which may run over.
    MakeDate,
    Weekday,
    Equal,
    NotEqual,
    Less,
    AtMost,
    Greater,
    AtLeast,
    If,
    And,
    Or,
    Not,
}

use Function as F;

/// The step that gives the same as a function. The inputs are in the order of
/// the function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Work {
    pub action: &'static str,
    pub version: u32,
    pub inputs: &'static [&'static str],
    /// A setting that the function has fixed.
    pub setting: Option<(&'static str, &'static str)>,
    pub output: &'static str,
    /// What is done to the inputs from this one on, before the step.
    pub before: Option<(usize, Function)>,
}

const fn work(
    action: &'static str,
    inputs: &'static [&'static str],
    setting: Option<(&'static str, &'static str)>,
    output: &'static str,
) -> Option<Work> {
    Some(Work {
        action,
        version: 1,
        inputs,
        setting,
        output,
        before: None,
    })
}

impl Function {
    const ALL: [Self; 39] = [
        F::Upper,
        F::Lower,
        F::Length,
        F::Repeat,
        F::Substitute,
        F::Exact,
        F::Trim,
        F::Left,
        F::Right,
        F::Middle,
        F::Join,
        F::DateText(DateStyle::YearFirst),
        F::DateText(DateStyle::DayFirst),
        F::DateText(DateStyle::MonthFirst),
        F::Add,
        F::Subtract,
        F::Multiply,
        F::Negate,
        F::Absolute,
        F::Least,
        F::Most,
        F::Quotient,
        F::Today,
        F::Days,
        F::Year,
        F::Month,
        F::Day,
        F::MakeDate,
        F::Weekday,
        F::Equal,
        F::NotEqual,
        F::Less,
        F::AtMost,
        F::Greater,
        F::AtLeast,
        F::If,
        F::And,
        F::Or,
        F::Not,
    ];

    /// The functions with a name to type, for help and completion.
    pub fn named() -> impl Iterator<Item = &'static str> {
        let all = Self::ALL.iter();
        all.filter_map(|one| match one {
            F::DateText(style) if *style != DateStyle::YearFirst => None,
            one if one.symbol().is_some() => None,
            one => Some(one.name()),
        })
    }

    /// As it is typed, and as it is saved except for `DateText`.
    pub fn name(self) -> &'static str {
        match self {
            F::Upper => "UPPER",
            F::Lower => "LOWER",
            F::Length => "LEN",
            F::Repeat => "REPT",
            F::Substitute => "SUBSTITUTE",
            F::Exact => "EXACT",
            F::Trim => "TRIM",
            F::Left => "LEFT",
            F::Right => "RIGHT",
            F::Middle => "MID",
            F::Join => "&",
            F::DateText(_) => "TEXT",
            F::Add => "+",
            F::Subtract => "-",
            F::Multiply => "*",
            F::Negate => "negate",
            F::Absolute => "ABS",
            F::Least => "MIN",
            F::Most => "MAX",
            F::Quotient => "QUOTIENT",
            F::Today => "TODAY",
            F::Days => "DAYS",
            F::Year => "YEAR",
            F::Month => "MONTH",
            F::Day => "DAY",
            F::MakeDate => "DATE",
            F::Weekday => "WEEKDAY",
            F::Equal => "=",
            F::NotEqual => "<>",
            F::Less => "<",
            F::AtMost => "<=",
            F::Greater => ">",
            F::AtLeast => ">=",
            F::If => "IF",
            F::And => "AND",
            F::Or => "OR",
            F::Not => "NOT",
        }
    }

    /// The sign between two values, or before one.
    fn symbol(self) -> Option<&'static str> {
        match self {
            F::Negate => Some("-"),
            _ => (!self.name().starts_with(|c: char| c.is_ascii_uppercase())).then(|| self.name()),
        }
    }

    /// How tightly a sign holds its values. The looser one needs brackets.
    fn strength(self) -> u8 {
        match self {
            F::Equal | F::NotEqual | F::Less | F::AtMost | F::Greater | F::AtLeast => 1,
            F::Join => 2,
            F::Add | F::Subtract => 3,
            F::Multiply => 4,
            F::Negate => 5,
            _ => 6,
        }
    }

    /// The type of the result for inputs of these types. The same check stands
    /// behind typing, opening a file and running.
    pub fn gives(self, inputs: &[Scalar]) -> Option<Scalar> {
        use Scalar::{Boolean, Date, Integer, Text};

        let known = |ty: &Scalar| matches!(ty, Boolean | Date | Integer | Text);
        if !inputs.iter().all(known) {
            return None;
        }
        Some(match (self, inputs) {
            (F::Upper | F::Lower, [Text]) => Text,
            (F::Length, [Text]) => Integer,
            (F::Repeat, [Text, Integer]) => Text,
            (F::Substitute, [Text, Text, Text]) => Text,
            (F::Exact, [Text, Text]) => Boolean,
            (F::Trim | F::Left | F::Right, [Text]) => Text,
            (F::Left | F::Right, [Text, Integer]) => Text,
            (F::Middle, [Text, Integer, Integer]) => Text,
            // A day has no usual way to be written, so TEXT has to say it.
            (F::Join, [_, _, ..]) if inputs.iter().all(|ty| matches!(ty, Text | Integer)) => Text,
            (F::DateText(_), [Date]) => Text,
            (F::Add | F::Subtract, [Date, Integer]) => Date,
            (F::Subtract | F::Days, [Date, Date]) => Integer,
            (F::Add | F::Subtract | F::Multiply | F::Quotient, [Integer, Integer]) => Integer,
            (F::Negate | F::Absolute, [Integer]) => Integer,
            (F::Least | F::Most, [_, ..]) if inputs.iter().all(|ty| *ty == Integer) => Integer,
            (F::Today, []) => Date,
            (F::Year | F::Month | F::Day | F::Weekday, [Date]) => Integer,
            (F::Weekday, [Date, Integer]) => Integer,
            (F::MakeDate, [Integer, Integer, Integer]) => Date,
            (F::Equal | F::NotEqual, [Text, Text]) => Boolean,
            (
                F::Equal | F::NotEqual | F::Less | F::AtMost | F::Greater | F::AtLeast,
                [Integer, Integer] | [Date, Date],
            ) => Boolean,
            (F::If, [Boolean, yes, no]) if yes == no => *yes,
            (F::And | F::Or, [_, ..]) if inputs.iter().all(|ty| *ty == Boolean) => Boolean,
            (F::Not, [Boolean]) => Boolean,
            _ => return None,
        })
    }

    /// The step that does the work for inputs of these types. `Least` and `Most`
    /// go through theirs two at a time. None for what no step does, or not
    /// just as Excel does.
    pub fn work(self, inputs: &[Scalar]) -> Option<Work> {
        const PAIR: &[&str] = &["left", "right"];

        let dates = inputs.first() == Some(&Scalar::Date);
        let number = |id| work(id, PAIR, None, "result");
        let compare = |operator| {
            let id = match inputs.first() {
                Some(Scalar::Date) => "date.compare",
                Some(Scalar::Text) => "text.compare",
                _ => "number.compare",
            };
            // The signs of Excel do not care about capital letters, EXACT does.
            let folds = id == "text.compare" && self != F::Exact;
            Some(Work {
                before: folds.then_some((0, F::Lower)),
                ..work(id, PAIR, Some(("operator", operator)), "result")?
            })
        };
        let part = |output| work("date.components", &["value"], None, output);
        let days = Some(("unit", "day"));
        let other_day = work("date.add", &["value", "amount"], days, "date");
        match self {
            F::Upper => work("text.case", &["text"], Some(("mode", "upper")), "text"),
            F::Lower => work("text.case", &["text"], Some(("mode", "lower")), "text"),
            F::Length => {
                let unit = Some(("unit", "unicode_scalar"));
                work("text.length", &["text"], unit, "length")
            }
            F::Repeat => work("text.repeat", &["text", "count"], None, "text"),
            F::Substitute => work("text.replace", &["text", "from", "to"], None, "text"),
            F::Add if dates => other_day,
            F::Subtract if inputs == [Scalar::Date, Scalar::Integer] => Some(Work {
                before: Some((1, F::Negate)),
                ..other_day?
            }),
            F::Days => work("date.difference", PAIR, None, "days"),
            F::Subtract if dates => F::Days.work(inputs),
            F::Add => number("number.add"),
            F::Subtract => number("number.subtract"),
            F::Multiply => number("number.multiply"),
            F::Quotient => number("number.divide"),
            F::Least => number("number.min"),
            F::Most => number("number.max"),
            F::Negate => work("number.negate", &["value"], None, "result"),
            F::Absolute => work("number.abs", &["value"], None, "result"),
            F::Today => Some(Work {
                version: lensweft_catalog::DATE_TODAY_VERSION,
                ..work(lensweft_catalog::DATE_NOW_ID, &[], None, "date")?
            }),
            F::Year => part("year"),
            F::Month => part("month"),
            F::Day => part("day"),
            F::Exact | F::Equal => compare("eq"),
            F::NotEqual => compare("ne"),
            F::Less => compare("lt"),
            F::AtMost => compare("le"),
            F::Greater => compare("gt"),
            F::AtLeast => compare("ge"),
            F::Trim | F::Left | F::Right | F::Middle | F::MakeDate | F::Weekday => None,
            F::Join | F::DateText(_) | F::If | F::And | F::Or | F::Not => None,
        }
    }

    /// Whether the result can be a number or a day that there is not.
    pub fn calculates(self) -> bool {
        matches!(
            self,
            F::Add | F::Subtract | F::Multiply | F::Quotient | F::Negate | F::Absolute | F::Days
        )
    }

    fn tag(self) -> &'static str {
        match self {
            F::DateText(DateStyle::YearFirst) => "TEXT year_first",
            F::DateText(DateStyle::DayFirst) => "TEXT day_first",
            F::DateText(DateStyle::MonthFirst) => "TEXT month_first",
            _ => self.name(),
        }
    }
}

/// One part of a formula, with the parts it is made of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Part {
    Text(String),
    Integer(i64),
    Boolean(bool),
    Variable(Id, Scalar),
    Call(Function, Vec<Part>),
}

impl Part {
    /// None when a function in it gets something that it does not take.
    pub fn ty(&self) -> Option<Scalar> {
        Some(match self {
            Self::Text(_) => Scalar::Text,
            Self::Integer(_) => Scalar::Integer,
            Self::Boolean(_) => Scalar::Boolean,
            Self::Variable(_, ty) => *ty,
            Self::Call(function, inputs) => {
                let types = inputs.iter().map(Self::ty).collect::<Option<Vec<_>>>()?;
                return function.gives(&types);
            }
        })
    }

    fn json(&self) -> Value {
        match self {
            Self::Text(text) => json!({"kind": "text", "text": text}),
            Self::Integer(number) => json!({"kind": "integer", "integer": number}),
            Self::Boolean(value) => json!({"kind": "boolean", "boolean": value}),
            Self::Variable(id, ty) => {
                json!({"kind": "variable", "id": id.as_str(), "type": type_tag(*ty)})
            }
            Self::Call(function, inputs) => {
                let inputs: Vec<_> = inputs.iter().map(Self::json).collect();
                json!({"kind": "call", "function": function.tag(), "inputs": inputs})
            }
        }
    }

    fn from_json(value: &Value, depth: usize) -> Option<Self> {
        let depth = depth.checked_sub(1)?;
        let one = |field| Some(&closed(value, &["kind", field])?[field]);
        Some(match value.get("kind")?.as_str()? {
            "text" => Self::Text(one("text")?.as_str()?.to_owned()),
            "integer" => Self::Integer(one("integer")?.as_i64()?),
            "boolean" => Self::Boolean(one("boolean")?.as_bool()?),
            "variable" => {
                let fields = closed(value, &["kind", "id", "type"])?;
                let mut types = VARIABLE_TYPES.into_iter();
                let ty = types.find(|ty| fields["type"] == type_tag(*ty))?;
                Self::Variable(Id::new(fields["id"].as_str()?).ok()?, ty)
            }
            "call" => {
                let fields = closed(value, &["kind", "function", "inputs"])?;
                let mut functions = Function::ALL.into_iter();
                let function = functions.find(|one| fields["function"] == one.tag())?;
                let inputs = fields["inputs"].as_array()?.iter();
                let inputs = inputs.map(|input| Self::from_json(input, depth));
                Self::Call(function, inputs.collect::<Option<_>>()?)
            }
            _ => return None,
        })
    }

    fn visit<'a>(&'a self, each: &mut impl FnMut(&'a Self)) {
        each(self);
        if let Self::Call(_, inputs) = self {
            inputs.iter().for_each(|input| input.visit(each));
        }
    }

    fn rebind(&mut self, change: &impl Fn(&mut Id)) {
        match self {
            Self::Variable(id, _) => change(id),
            Self::Call(_, inputs) => inputs.iter_mut().for_each(|input| input.rebind(change)),
            _ => {}
        }
    }

    fn depth(&self) -> usize {
        match self {
            Self::Call(_, inputs) => 1 + inputs.iter().map(Self::depth).max().unwrap_or(0),
            _ => 1,
        }
    }
}

/// What a formula takes and gives.
pub const VARIABLE_TYPES: [Scalar; 4] =
    [Scalar::Text, Scalar::Integer, Scalar::Boolean, Scalar::Date];

fn type_tag(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Integer => "Integer",
        Scalar::Boolean => "Boolean",
        Scalar::Date => "Date",
        _ => "Text",
    }
}

/// A formula in which every function gets what it takes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Formula {
    root: Part,
    ty: Scalar,
}

impl Formula {
    pub fn new(root: Part) -> Option<Self> {
        let (mut parts, mut typed) = (0, 0);
        root.visit(&mut |part| {
            parts += 1;
            if let Part::Text(text) = part {
                typed += text.len();
            }
        });
        if parts > MAX_PARTS || typed > MAX_BYTES || root.depth() > MAX_DEPTH {
            return None;
        }
        let ty = root.ty()?;
        Some(Self { root, ty })
    }

    /// What it gives.
    pub fn ty(&self) -> Scalar {
        self.ty
    }

    pub fn root(&self) -> &Part {
        &self.root
    }

    /// Each variable that it reads, as often as it is there.
    pub fn variables(&self) -> Vec<(&Id, Scalar)> {
        let mut found = Vec::new();
        self.root.visit(&mut |part| {
            if let Part::Variable(id, ty) = part {
                found.push((id, *ty));
            }
        });
        found
    }

    /// Whether the value depends on the day.
    pub fn reads_today(&self) -> bool {
        let mut found = false;
        self.root
            .visit(&mut |part| found |= matches!(part, Part::Call(F::Today, _)));
        found
    }

    pub fn rebind(&mut self, change: impl Fn(&mut Id)) {
        self.root.rebind(&change);
    }

    /// The formula as a step saves it.
    pub fn setting(&self) -> Result<JsonLiteral, JsonError> {
        JsonLiteral::from_projected(json!({"formula": self.root.json()}))
    }

    pub fn from_setting(setting: &JsonLiteral) -> Option<Self> {
        let root = &closed(setting.as_value(), &["formula"])?["formula"];
        Self::new(Part::from_json(root, MAX_DEPTH)?)
    }
}

/// The step that gives a variable the value of a formula.
pub const FORMULA_STEP: (&str, u32) = (
    lensweft_catalog::SET_VARIABLE_ID,
    lensweft_catalog::SET_VARIABLE_FORMULA_VERSION,
);

/// The formula of such a step, and the variable that gets its value. The two
/// keys are those of the catalog entry.
pub fn formula_step(bindings: &Bindings) -> Option<(Formula, &Id)> {
    let (inputs, outputs) = (&bindings.inputs, &bindings.outputs);
    let (Some(Input::Json(setting)), 1) = (inputs.get("formula"), inputs.len()) else {
        return None;
    };
    let formula = Formula::from_setting(setting)?;
    let destination = outputs.get("value").filter(|_| outputs.len() == 1)?;
    let mut sources = formula.variables().into_iter();
    let own = sources.any(|(source, _)| source == destination);
    (!own).then_some((formula, destination))
}

#[cfg(test)]
mod tests;
