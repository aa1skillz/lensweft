//! In-memory calendar core for date.boundary@1. No workflow dispatch, clock
//! lookup, timezone conversion, implicit string parsing or variable writes.
//! The registry specifies Text for "which", but no wire vocabulary. A caller
//! must already have an explicit typed choice; this module defines no spelling.

use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_wait::{Deadline, WaitControl, WaitError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidDate,
    Unsupported,
    Wait(WaitError),
}

/// A proleptic Gregorian date. This bounded core admits years 1 through 9999;
/// it does not prescribe how dates will be serialized in a workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, Error> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return Err(Error::InvalidDate);
        }
        let value = Self { year, month, day };
        if !(1..=value.last_day()).contains(&day) {
            return Err(Error::InvalidDate);
        }
        Ok(value)
    }

    pub fn components(self) -> (u16, u8, u8) {
        (self.year, self.month, self.day)
    }

    fn last_day(self) -> u8 {
        match self.month {
            2 => {
                let leap = self.year.is_multiple_of(4)
                    && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
                28 + u8::from(leap)
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthBoundary {
    Start,
    End,
}

/// Compute a date only for the exact effect-free v1 schema. The caller owns
/// the original deadline and cancellation control. No result is published.
pub fn month_boundary(
    action_id: &str,
    version: u32,
    value: Date,
    which: MonthBoundary,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Date, Error> {
    let check = || {
        control.check().map_err(Error::Wait)?;
        if deadline.remaining().is_zero() {
            return Err(Error::Wait(WaitError::TimedOut));
        }
        Ok(())
    };
    check()?;
    if (action_id, version) != ("date.boundary", 1) {
        return Err(Error::Unsupported);
    }
    let entry = resolve(action_id, Some(version)).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    let expected = [
        (Role::Input, "value", FieldType::Date),
        (Role::Input, "which", FieldType::Text),
        (Role::Output, "date", FieldType::Date),
    ];
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != expected.len()
        || !expected.iter().all(|(role, key, ty)| {
            action.fields.iter().any(|f| {
                f.role == *role
                    && f.key == *key
                    && f.ty == *ty
                    && f.required
                    && f.choices == Choices::Unspecified
            })
        })
    {
        return Err(Error::Unsupported);
    }
    let day = match which {
        MonthBoundary::Start => 1,
        MonthBoundary::End => value.last_day(),
    };
    check()?;
    Ok(Date { day, ..value })
}
