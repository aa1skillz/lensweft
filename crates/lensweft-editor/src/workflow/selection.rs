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

/// Bounded pure host projections. Each entry is a path, including the root.
pub const MAX_PROJECTION_FIELDS: usize = 16;
pub const MAX_PROJECTION_SEGMENTS: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    FieldCount,
    PathDepth,
    AggregateSize,
}

/// No keys, values or caller errors are included in diagnostics.
#[derive(Eq, PartialEq)]
pub enum BatchError<E> {
    Plan(PlanError),
    Interrupted(E),
}

impl<E> fmt::Debug for BatchError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(reason) => f.debug_tuple("Plan").field(reason).finish(),
            Self::Interrupted(_) => f.write_str("Interrupted"),
        }
    }
}

/// Outcome for one configured field, in input order. Actual JSON null
/// is a present value; the failure ordinals are zero-based path segments.
/// No Debug implementation that could expose a selected subtree.
pub enum Field<'a> {
    Present(&'a Value),
    Missing(usize),
    WrongContainer(usize),
}

fn plan(paths: &[&[Segment<'_>]]) -> Result<(), PlanError> {
    if paths.is_empty() || paths.len() > MAX_PROJECTION_FIELDS {
        return Err(PlanError::FieldCount);
    }
    let mut segments = MAX_PROJECTION_SEGMENTS;
    let mut names = JsonValue::MAX_BYTES;
    for path in paths {
        if path.len() > MAX_JSON_DEPTH {
            return Err(PlanError::PathDepth);
        }
        segments = segments
            .checked_sub(path.len())
            .ok_or(PlanError::AggregateSize)?;
        for segment in *path {
            if let Segment::Member(name) = segment {
                names = names
                    .checked_sub(name.len())
                    .ok_or(PlanError::AggregateSize)?;
            }
        }
    }
    Ok(())
}

impl JsonValue {
    /// Select a whole batch against one immutable value. Validate aggregate
    /// budgets before any lookup. Preserve one result per path, without
    /// cloning subtrees. Discard all outcomes on a late veto.
    ///
    /// No path-string decoder, grant or release authority is implied.
    pub fn select_many<E>(
        &self,
        paths: &[&[Segment<'_>]],
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<Vec<Field<'_>>, BatchError<E>> {
        check().map_err(BatchError::Interrupted)?;
        let valid = plan(paths);
        check().map_err(BatchError::Interrupted)?;
        valid.map_err(BatchError::Plan)?;

        let mut fields = Vec::with_capacity(paths.len());
        for path in paths {
            fields.push(match self.select(path, &mut check) {
                Ok(value) => Field::Present(value),
                Err(Error::Missing(index)) => Field::Missing(index),
                Err(Error::WrongContainer(index)) => Field::WrongContainer(index),
                Err(Error::TooDeep) => return Err(BatchError::Plan(PlanError::PathDepth)),
                Err(Error::TooLarge) => return Err(BatchError::Plan(PlanError::AggregateSize)),
                Err(Error::Interrupted(reason)) => return Err(BatchError::Interrupted(reason)),
            });
        }
        check().map_err(BatchError::Interrupted)?;
        Ok(fields)
    }
}
