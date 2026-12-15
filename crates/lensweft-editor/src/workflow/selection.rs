//! Typed, read-only access to an already authorized JSON value. There is no
//! path-string grammar here. Member names are data, not workflow instructions.
use super::{JsonValue, MAX_JSON_DEPTH};
use serde_json::Value;
use std::fmt;

#[derive(Clone, Copy)]
pub enum Segment<'a> {
    /// Exact object key, including punctuation, whitespace or an empty name.
    Member(&'a str),
    /// Zero-based array position. Never coerced to an object key.
    Index(usize),
}

/// Failure positions are zero-based path segments, not user-supplied keys.
#[derive(Eq, PartialEq)]
pub enum Error<E> {
    TooDeep,
    TooLarge,
    Missing(usize),
    WrongContainer(usize),
    Interrupted(E),
}

// A caller's refusal may contain sensitive data. Never format it here.
impl<E> fmt::Debug for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooDeep => f.write_str("TooDeep"),
            Self::TooLarge => f.write_str("TooLarge"),
            Self::Missing(i) => f.debug_tuple("Missing").field(i).finish(),
            Self::WrongContainer(i) => f.debug_tuple("WrongContainer").field(i).finish(),
            Self::Interrupted(_) => f.write_str("Interrupted"),
        }
    }
}

fn bounds<E>(path: &[Segment<'_>]) -> Result<(), Error<E>> {
    if path.len() > MAX_JSON_DEPTH {
        return Err(Error::TooDeep);
    }
    let mut remaining = JsonValue::MAX_BYTES;
    for segment in path {
        if let Segment::Member(name) = segment {
            remaining = remaining.checked_sub(name.len()).ok_or(Error::TooLarge)?;
        }
    }
    Ok(())
}

impl JsonValue {
    /// Borrow a subtree without copying, re-parsing, stringifying or converting
    /// numbers. An empty path selects the root. A present null is a success;
    /// an absent member or out-of-range index is not.
    ///
    /// The entire path is bounded by MAX_JSON_DEPTH and MAX_BYTES of UTF-8
    /// member names. The caller must already have access and supply its live
    /// permission, original deadline and Stop/cancel checks. A final veto
    /// withholds even a missing/type diagnostic. A borrow does not confer
    /// permission to display or publish; recheck at those boundaries.
    pub fn select<E>(
        &self,
        path: &[Segment<'_>],
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<&Value, Error<E>> {
        let mut poll = || check().map_err(Error::Interrupted);
        poll()?;
        let valid = bounds(path);
        poll()?;
        valid?;

        let mut current = self.as_value();
        for (i, segment) in path.iter().enumerate() {
            let next = match (current, segment) {
                (Value::Object(object), Segment::Member(key)) => {
                    object.get(*key).ok_or(Error::Missing(i))
                }
                (Value::Array(array), Segment::Index(index)) => {
                    array.get(*index).ok_or(Error::Missing(i))
                }
                _ => Err(Error::WrongContainer(i)),
            };
            poll()?;
            current = next?;
        }
        Ok(current)
    }
}
