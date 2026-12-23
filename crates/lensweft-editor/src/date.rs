//! Strict R3 Date value. Calendar validation reused from 890502cd (no clock or timezone).
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    pub const WIRE_LEN: usize = 10;

    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        let value = Self { year, month, day };
        (1..=value.last_day()).contains(&day).then_some(value)
    }

    /// R3 Date is the exact full date (YYYY-MM-DD); no partial or zoned values.
    pub fn from_wire(value: &str) -> Option<Self> {
        let [a, b, c, d, b'-', e, f, b'-', g, h] = *value.as_bytes() else {
            return None;
        };
        let digits = [a, b, c, d, e, f, g, h];
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let [a, b, c, d, e, f, g, h] = digits.map(|x| x - b'0');
        let year = u16::from(a) * 1000 + u16::from(b) * 100 + u16::from(c) * 10 + u16::from(d);
        Self::new(year, e * 10 + f, g * 10 + h)
    }

    pub fn components(self) -> (u16, u8, u8) {
        (self.year, self.month, self.day)
    }

    pub fn first_of_month(self) -> Self {
        Self { day: 1, ..self }
    }

    pub fn last_of_month(self) -> Self {
        Self {
            day: self.last_day(),
            ..self
        }
    }

    /// Add signed calendar days within the existing proleptic Gregorian Date domain.
    pub fn checked_add_days(self, amount: i64) -> Option<Self> {
        let target = self.ordinal().checked_add(amount)?;
        if !(0..Self::days_before_year(10_000)).contains(&target) {
            return None;
        }

        // Search for the last year's first day at or before the target. A
        // bounded search avoids iterating over the caller's signed offset.
        let (mut year, mut next) = (1, 10_000);
        while next - year > 1 {
            let mid = year + (next - year) / 2;
            if Self::days_before_year(mid) <= target {
                year = mid;
            } else {
                next = mid;
            }
        }
        let mut offset = target - Self::days_before_year(year);
        for month in 1..=12 {
            let first = Self {
                year,
                month,
                day: 1,
            };
            let days = i64::from(first.last_day());
            if offset < days {
                return Self::new(year, month, u8::try_from(offset + 1).ok()?);
            }
            offset -= days;
        }
        None
    }

    /// Signed civil calendar days from the other date to this one.
    pub fn checked_days_since(self, other: Self) -> Option<i64> {
        self.ordinal().checked_sub(other.ordinal())
    }

    /// ISO Monday = 1 through Sunday = 7 in the proleptic Gregorian calendar.
    pub fn iso_weekday(self) -> i64 {
        // 0001-01-01 was Monday, the zero ordinal of the existing Date domain.
        self.ordinal().rem_euclid(7) + 1
    }

    fn ordinal(self) -> i64 {
        let month_len = |month| Self { month, ..self }.last_day();
        let preceding_months: i64 = (1..self.month).map(|m| i64::from(month_len(m))).sum();
        Self::days_before_year(self.year) + preceding_months + i64::from(self.day - 1)
    }

    fn days_before_year(year: u16) -> i64 {
        let past = i64::from(year - 1);
        past * 365 + past / 4 - past / 100 + past / 400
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

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}
