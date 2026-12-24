//! A formula as a person types and reads it.
use super::{Formula, Function, Part, MAX_DEPTH, MAX_SOURCE};
use crate::{recipe::DateStyle, Id, Scalar};

/// What stops a formula, and the byte in the text where it is seen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mistake {
    pub at: usize,
    pub what: What,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum What {
    /// The formula ends where a value should follow.
    Missing,
    /// A sign or a word that cannot stand here.
    Unexpected,
    /// A text without its last quote, a name without its `]`, or a bracket
    /// that is not closed.
    Unclosed,
    UnknownFunction,
    UnknownVariable,
    /// A number with decimals or with too many digits.
    Number,
    /// The function does not take these values, or not so many.
    Inputs(Function),
    /// The second value of TEXT is none of the ways to write a day.
    DayPattern,
    TooLong,
}

/// The ways to write a day, as TEXT takes them.
const PATTERNS: [(&str, DateStyle); 3] = [
    ("yyyy-MM-dd", DateStyle::YearFirst),
    ("dd/MM/yyyy", DateStyle::DayFirst),
    ("MM/dd/yyyy", DateStyle::MonthFirst),
];

/// Longer signs first.
const SIGNS: [(&str, Function); 10] = [
    ("<>", Function::NotEqual),
    ("<=", Function::AtMost),
    (">=", Function::AtLeast),
    ("=", Function::Equal),
    ("<", Function::Less),
    (">", Function::Greater),
    ("&", Function::Join),
    ("+", Function::Add),
    ("-", Function::Subtract),
    ("*", Function::Multiply),
];

type Lookup<'a> = &'a dyn Fn(&str) -> Option<(Id, Scalar)>;

struct Reader<'a> {
    text: &'a str,
    at: usize,
    lookup: Lookup<'a>,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn skip_spaces(&mut self) {
        self.at = self.text.len() - self.rest().trim_start().len();
    }

    fn take(&mut self, sign: &str) -> bool {
        self.skip_spaces();
        let found = self.rest().starts_with(sign);
        if found {
            self.at += sign.len();
        }
        found
    }

    fn fail<T>(&self, what: What) -> Result<T, Mistake> {
        Err(Mistake { at: self.at, what })
    }

    /// Up to `end`, which stands for itself when it is there twice.
    fn quoted(&mut self, end: char) -> Result<String, Mistake> {
        let start = self.at;
        self.at += 1;
        let mut found = String::new();
        loop {
            let rest = self.rest();
            let Some(stop) = rest.find(end) else {
                self.at = start;
                return self.fail(What::Unclosed);
            };
            found.push_str(&rest[..stop]);
            self.at += stop + end.len_utf8();
            if !self.rest().starts_with(end) {
                return Ok(found);
            }
            found.push(end);
            self.at += end.len_utf8();
        }
    }

    fn call(&self, at: usize, function: Function, inputs: Vec<Part>) -> Result<Part, Mistake> {
        let types = inputs.iter().map(Part::ty).collect::<Option<Vec<_>>>();
        match types.and_then(|types| function.gives(&types)) {
            Some(_) => Ok(Part::Call(function, inputs)),
            None => Err(Mistake {
                at,
                what: What::Inputs(function),
            }),
        }
    }

    /// A value and every sign after it that holds tighter than `above`.
    fn part(&mut self, above: u8, depth: usize) -> Result<Part, Mistake> {
        let Some(depth) = depth.checked_sub(1) else {
            return self.fail(What::TooLong);
        };
        let mut left = self.value(depth)?;
        loop {
            self.skip_spaces();
            let at = self.at;
            let mut signs = SIGNS.into_iter();
            let Some((sign, function)) = signs.find(|(sign, _)| self.rest().starts_with(sign))
            else {
                return Ok(left);
            };
            if function.strength() <= above {
                return Ok(left);
            }
            self.at += sign.len();
            let right = self.part(function.strength(), depth)?;
            left = match left {
                // A long text of many values is one row of them.
                Part::Call(Function::Join, mut inputs) if function == Function::Join => {
                    inputs.push(right);
                    self.call(at, function, inputs)?
                }
                left => self.call(at, function, vec![left, right])?,
            };
            // Before a long row of signs is too deep to walk through.
            if left.depth() > MAX_DEPTH {
                return Err(Mistake {
                    at,
                    what: What::TooLong,
                });
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Part, Mistake> {
        self.skip_spaces();
        let at = self.at;
        let Some(first) = self.rest().chars().next() else {
            return self.fail(What::Missing);
        };
        match first {
            '"' => Ok(Part::Text(self.quoted('"')?)),
            '[' => {
                let name = self.quoted(']')?;
                match (self.lookup)(name.trim()) {
                    Some((id, ty)) => Ok(Part::Variable(id, ty)),
                    None => Err(Mistake {
                        at,
                        what: What::UnknownVariable,
                    }),
                }
            }
            '(' => {
                self.at += 1;
                let inside = self.part(0, depth)?;
                if self.take(")") {
                    return Ok(inside);
                }
                self.unclosed(at)
            }
            '-' => {
                self.at += 1;
                self.skip_spaces();
                // The smallest number has no positive one to put a sign before.
                if self.rest().starts_with(|c: char| c.is_ascii_digit()) {
                    return self.number(at);
                }
                let inside = self.part(Function::Negate.strength(), depth)?;
                self.call(at, Function::Negate, vec![inside])
            }
            '0'..='9' => self.number(at),
            _ if first.is_alphabetic() => self.word(at, depth),
            _ => self.fail(What::Unexpected),
        }
    }

    /// Something else stands where the bracket at `opened` should be closed.
    fn unclosed<T>(&mut self, opened: usize) -> Result<T, Mistake> {
        self.skip_spaces();
        if self.rest().is_empty() {
            self.at = opened;
            return self.fail(What::Unclosed);
        }
        self.fail(What::Unexpected)
    }

    fn number(&mut self, at: usize) -> Result<Part, Mistake> {
        let rest = self.rest();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        self.at += digits;
        let decimals = self.rest().starts_with(['.', '%']);
        let minus = self.text[at..].starts_with('-');
        let sign = if minus { "-" } else { "" };
        match format!("{sign}{}", &rest[..digits]).parse() {
            Ok(number) if !decimals => Ok(Part::Integer(number)),
            _ => Err(Mistake {
                at,
                what: What::Number,
            }),
        }
    }

    fn word(&mut self, at: usize, depth: usize) -> Result<Part, Mistake> {
        let rest = self.rest();
        let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '.');
        let end = end.unwrap_or(rest.len());
        let word = rest[..end].to_uppercase();
        self.at += end;
        if !self.take("(") {
            return match word.as_str() {
                "TRUE" => Ok(Part::Boolean(true)),
                "FALSE" => Ok(Part::Boolean(false)),
                _ => {
                    self.at = at;
                    self.fail(What::Unexpected)
                }
            };
        }
        let mut functions = Function::ALL.into_iter();
        let named = functions.find(|one| one.symbol().is_none() && one.name() == word);
        let Some(function) = named else {
            self.at = at;
            return self.fail(What::UnknownFunction);
        };
        let mut inputs = Vec::new();
        let mut last = at;
        if !self.take(")") {
            loop {
                self.skip_spaces();
                last = self.at;
                inputs.push(self.part(0, depth)?);
                if self.take(")") {
                    break;
                }
                // Excel takes the semicolon where numbers have a comma.
                if !self.take(",") && !self.take(";") {
                    return self.unclosed(at);
                }
            }
        }
        if let Function::DateText(_) = function {
            return self.date_text(at, last, inputs);
        }
        self.call(at, function, inputs)
    }

    /// TEXT of a day. `last` is the place of its pattern.
    fn date_text(&self, at: usize, last: usize, inputs: Vec<Part>) -> Result<Part, Mistake> {
        let wrong = |at, what| Err(Mistake { at, what });
        let Ok::<[Part; 2], _>([day, pattern]) = inputs.try_into() else {
            return wrong(at, What::Inputs(Function::DateText(DateStyle::YearFirst)));
        };
        let Part::Text(pattern) = pattern else {
            return wrong(last, What::DayPattern);
        };
        let mut known = PATTERNS.into_iter();
        match known.find(|(text, _)| text.eq_ignore_ascii_case(&pattern)) {
            Some((_, style)) => self.call(at, Function::DateText(style), vec![day]),
            None => wrong(last, What::DayPattern),
        }
    }
}

impl Formula {
    /// Read what a person typed, with or without the first `=`. `lookup` finds
    /// the variable with a name between `[` and `]`.
    pub fn read(text: &str, lookup: Lookup<'_>) -> Result<Self, Mistake> {
        let what = What::TooLong;
        if text.len() > MAX_SOURCE {
            let at = text.floor_char_boundary(MAX_SOURCE);
            return Err(Mistake { at, what });
        }
        let mut reader = Reader {
            text,
            at: 0,
            lookup,
        };
        reader.take("=");
        let root = reader.part(0, MAX_DEPTH)?;
        reader.skip_spaces();
        if !reader.rest().is_empty() {
            return reader.fail(What::Unexpected);
        }
        Self::new(root).ok_or(Mistake { at: 0, what })
    }

    /// The formula to read and to change. `name` gives the name of a variable,
    /// or what stands in the place of one that is gone. With long names the text
    /// can be longer than `read` takes.
    pub fn write(&self, name: &dyn Fn(&Id) -> String) -> String {
        let mut text = String::new();
        write(self.root(), 0, name, &mut text);
        text
    }
}

fn quote(text: &str, end: char, into: &mut String) {
    for one in text.chars() {
        into.push(one);
        if one == end {
            into.push(end);
        }
    }
    into.push(end);
}

fn write(part: &Part, above: u8, name: &dyn Fn(&Id) -> String, into: &mut String) {
    let (function, inputs) = match part {
        Part::Text(text) => {
            into.push('"');
            return quote(text, '"', into);
        }
        Part::Integer(number) => return into.push_str(&number.to_string()),
        Part::Boolean(true) => return into.push_str("TRUE"),
        Part::Boolean(false) => return into.push_str("FALSE"),
        Part::Variable(id, _) => {
            into.push('[');
            return quote(&name(id), ']', into);
        }
        Part::Call(function, inputs) => (*function, inputs.as_slice()),
    };
    let own = function.strength();
    match (function.symbol(), inputs) {
        (Some(sign), [one]) => {
            into.push_str(sign);
            // A sign before a typed number would be read as part of it.
            let brackets = matches!(one, Part::Integer(0..));
            if brackets {
                into.push('(');
            }
            write(one, own, name, into);
            if brackets {
                into.push(')');
            }
        }
        (Some(sign), [left, others @ ..]) => {
            let brackets = own <= above;
            if brackets {
                into.push('(');
            }
            // Signs of one strength go from left to right.
            write(left, own - 1, name, into);
            for right in others {
                into.push_str(&format!(" {sign} "));
                write(right, own, name, into);
            }
            if brackets {
                into.push(')');
            }
        }
        _ => {
            into.push_str(function.name());
            into.push('(');
            for (at, input) in inputs.iter().enumerate() {
                if at > 0 {
                    into.push_str(", ");
                }
                write(input, 0, name, into);
            }
            if let Function::DateText(style) = function {
                let mut known = PATTERNS.into_iter();
                let pattern = known.find(|(_, one)| *one == style);
                into.push_str(&format!(", \"{}\"", pattern.map_or("", |(text, _)| text)));
            }
            into.push(')');
        }
    }
}
