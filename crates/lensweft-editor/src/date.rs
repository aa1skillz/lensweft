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
