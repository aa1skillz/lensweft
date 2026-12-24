//! A text put together from typed text and variables, as one setting of a step.
//! A field of a recipe with the type JSON holds one. The work of the recipe
//! gets the finished text.
use super::{Problem, MAX_BYTES};
use crate::{
    workflow::{typed_table::closed, JsonError, JsonLiteral},
    Date, Id, Scalar,
};
use serde_json::{json, Value};

pub const MAX_PIECES: usize = 64;

/// How a date is written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DateStyle {
    /// 2026-12-24
    YearFirst,
    /// 24/12/2026
    DayFirst,
    /// 12/24/2026
    MonthFirst,
}

impl DateStyle {
    pub const ALL: [Self; 3] = [Self::YearFirst, Self::DayFirst, Self::MonthFirst];

    fn tag(self) -> &'static str {
        match self {
            Self::YearFirst => "year_first",
            Self::DayFirst => "day_first",
            Self::MonthFirst => "month_first",
        }
    }

    pub fn write(self, date: Date) -> String {
        let (year, month, day) = date.components();
        match self {
            Self::YearFirst => format!("{year:04}-{month:02}-{day:02}"),
            Self::DayFirst => format!("{day:02}/{month:02}/{year:04}"),
            Self::MonthFirst => format!("{month:02}/{day:02}/{year:04}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Piece {
    Typed(String),
    Text(Id),
    /// A whole number, written with its digits and a minus sign only.
    Number(Id),
    Date(Id, DateStyle),
}

impl Piece {
    /// The variable of this piece and the type it must have.
    pub fn variable(&self) -> Option<(&Id, Scalar)> {
        match self {
            Self::Typed(_) => None,
            Self::Text(id) => Some((id, Scalar::Text)),
            Self::Number(id) => Some((id, Scalar::Integer)),
            Self::Date(id, _) => Some((id, Scalar::Date)),
        }
    }

    fn variable_mut(&mut self) -> Option<&mut Id> {
        match self {
            Self::Typed(_) => None,
            Self::Text(id) | Self::Number(id) | Self::Date(id, _) => Some(id),
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::Typed(text) => json!({"kind": "typed", "text": text}),
            Self::Text(id) => json!({"kind": "text", "id": id.as_str()}),
            Self::Number(id) => json!({"kind": "number", "id": id.as_str()}),
            Self::Date(id, style) => {
                json!({"kind": "date", "id": id.as_str(), "style": style.tag()})
            }
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        let id = |fields: &[&str]| Id::new(closed(value, fields)?["id"].as_str()?).ok();
        Some(match value.get("kind")?.as_str()? {
            "typed" => Self::Typed(closed(value, &["kind", "text"])?["text"].as_str()?.into()),
            "text" => Self::Text(id(&["kind", "id"])?),
            "number" => Self::Number(id(&["kind", "id"])?),
            "date" => {
                let id = id(&["kind", "id", "style"])?;
                let mut styles = DateStyle::ALL.into_iter();
                Self::Date(id, styles.find(|style| value["style"] == style.tag())?)
            }
            _ => return None,
        })
    }
}

/// One to `MAX_PIECES` pieces, each with something in it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pieces(Vec<Piece>);

impl Pieces {
    pub fn new(pieces: Vec<Piece>) -> Result<Self, Problem> {
        if pieces.is_empty() || pieces.contains(&Piece::Typed(String::new())) {
            return Err(Problem::Invalid);
        }
        let typed = pieces.iter().map(|piece| match piece {
            Piece::Typed(text) => text.len(),
            _ => 0,
        });
        if pieces.len() > MAX_PIECES || typed.sum::<usize>() > MAX_BYTES {
            return Err(Problem::Limit);
        }
        Ok(Self(pieces))
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.0
    }

    /// The setting as a step saves it.
    pub fn setting(&self) -> Result<JsonLiteral, JsonError> {
        let pieces: Vec<_> = self.0.iter().map(Piece::json).collect();
        JsonLiteral::from_projected(json!({ "pieces": pieces }))
    }

    pub fn from_setting(setting: &JsonLiteral) -> Option<Self> {
        let pieces = closed(setting.as_value(), &["pieces"])?["pieces"].as_array()?;
        let pieces = pieces.iter().map(Piece::from_json).collect::<Option<_>>()?;
        Self::new(pieces).ok()
    }

    pub fn variables(&self) -> impl Iterator<Item = (&Id, Scalar)> {
        self.0.iter().filter_map(Piece::variable)
    }

    pub(super) fn rebind(&mut self, change: impl Fn(&mut Id)) {
        let variables = self.0.iter_mut().filter_map(Piece::variable_mut);
        variables.for_each(change);
    }

    /// The finished text. `write` adds the value of a piece with a variable.
    /// It stops at the piece that makes the text too long.
    pub fn compose<E: From<Problem>>(
        &self,
        mut write: impl FnMut(&Piece, &mut String) -> Result<(), E>,
    ) -> Result<String, E> {
        let mut text = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Typed(typed) => text.push_str(typed),
                _ => write(piece, &mut text)?,
            }
            if text.len() > MAX_BYTES {
                return Err(Problem::Limit.into());
            }
        }
        Ok(text)
    }

    /// The text when no piece needs a variable.
    pub(super) fn typed(&self) -> Option<String> {
        self.compose(|_, _| Err(Problem::Invalid)).ok()
    }
}
