//! Decimal numbers of any length, worked out digit by digit and never as binary
//! fractions.
use lensweft_editor::workflow::typed_table::{ExactNumber, NumberFormat, Separator};
use std::cmp::Ordering;

/// The canonical decimal text of a comparison operand.
pub(crate) fn number_text(number: &ExactNumber<'_>) -> String {
    let exact = Decimal::read(number);
    exact.text(exact.places(), '.')
}

/// Subtract the first source from the second with no binary conversion.
pub(crate) fn difference(a: &ExactNumber<'_>, b: &ExactNumber<'_>) -> String {
    let mut sum = Sum::default();
    sum.add(a, true);
    sum.add(b, false);
    let exact = sum.total().trimmed();
    exact.text(exact.places(), '.')
}

/// A sum of numbers without a sign, one place for each digit. The places are
/// carried only at the end, so that adding costs no more than reading. There
/// are far fewer cells than would fill a place.
#[derive(Default)]
struct Places {
    /// From the decimal sign to the left.
    whole: Vec<u32>,
    /// From the decimal sign to the right.
    part: Vec<u32>,
}

impl Places {
    fn add(&mut self, whole: impl Iterator<Item = u8>, part: &[u8]) {
        fn put(places: &mut Vec<u32>, digits: impl Iterator<Item = u8>) {
            for (at, digit) in digits.enumerate() {
                if at == places.len() {
                    places.push(0);
                }
                places[at] += u32::from(digit - b'0');
            }
        }
        put(&mut self.whole, whole);
        put(&mut self.part, part.iter().copied());
    }

    /// The digits, the last ones first, with `part` places after the sign.
    fn digits(&self, part: usize) -> Vec<u8> {
        let after = (0..part).rev().map(|at| self.part.get(at).copied());
        let places = after.map(Option::unwrap_or_default);
        let mut carry = 0;
        let mut digits: Vec<u8> = places
            .chain(self.whole.iter().copied())
            .map(|place| {
                let sum = place + carry;
                carry = sum / 10;
                (sum % 10) as u8
            })
            .collect();
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
        digits
    }
}

/// A sum of numbers with any sign.
#[derive(Default)]
pub(super) struct Sum {
    plus: Places,
    minus: Places,
    cells: u64,
}

/// An exact number: digits and how many of them stand after the decimal sign.
pub(super) struct Decimal {
    negative: bool,
    /// The first digit first, without needless zeros at the start.
    digits: Vec<u8>,
    part: usize,
}

impl Sum {
    /// `take` subtracts the number.
    pub(super) fn add(&mut self, number: &ExactNumber<'_>, take: bool) {
        let side = if number.is_negative() != take {
            &mut self.minus
        } else {
            &mut self.plus
        };
        side.add(number.whole_digits_from_the_right(), number.fraction());
        self.cells += 1;
    }

    pub(super) fn total(&self) -> Decimal {
        let part = self.plus.part.len().max(self.minus.part.len());
        let (plus, minus) = (self.plus.digits(part), self.minus.digits(part));
        let places = plus.len().max(minus.len());
        let digit = |digits: &[u8], at: usize| digits.get(at).copied().unwrap_or(0);
        let order = (0..places)
            .rev()
            .map(|at| digit(&plus, at).cmp(&digit(&minus, at)))
            .find(|order| order.is_ne());
        let (more, less) = match order {
            Some(Ordering::Less) => (&minus, &plus),
            _ => (&plus, &minus),
        };
        let mut borrow = 0;
        let digits = (0..places).map(|at| {
            let take = digit(less, at) + borrow;
            let from = digit(more, at);
            borrow = u8::from(from < take);
            from + 10 * borrow - take
        });
        let mut digits: Vec<u8> = digits.collect();
        digits.reverse();
        Decimal::new(order == Some(Ordering::Less), digits, part)
    }

    /// Rounded half away from zero; none without a cell.
    pub(super) fn average(&self, decimals: usize) -> Option<Decimal> {
        if self.cells == 0 {
            return None;
        }
        let total = self.total();
        let whole = total.digits.len() - total.part;
        let count = u128::from(self.cells);
        let mut rest = 0;
        // One more place decides how the last one is rounded.
        let places = (0..whole + decimals + 1).map(|at| {
            rest = rest * 10 + u128::from(total.digits.get(at).copied().unwrap_or(0));
            let digit = rest / count;
            rest %= count;
            digit as u8
        });
        let quotient = Decimal::new(total.negative, places.collect(), decimals + 1);
        Some(quotient.rounded(decimals))
    }
}

impl Decimal {
    fn new(negative: bool, mut digits: Vec<u8>, part: usize) -> Self {
        // At least one digit stands before the decimal sign.
        if digits.len() <= part {
            digits.splice(0..0, std::iter::repeat_n(0, part + 1 - digits.len()));
        }
        let most = digits.len() - part - 1;
        let zeros = digits.iter().take(most).take_while(|digit| **digit == 0);
        let zeros = zeros.count();
        digits.drain(..zeros);
        Self {
            negative: negative && digits.iter().any(|digit| *digit != 0),
            digits,
            part,
        }
    }

    pub(super) fn read(number: &ExactNumber<'_>) -> Self {
        let mut digits: Vec<u8> = number.whole_digits_from_the_right().collect();
        digits.reverse();
        digits.extend(number.fraction());
        digits.iter_mut().for_each(|digit| *digit -= b'0');
        Self::new(number.is_negative(), digits, number.fraction().len())
    }

    pub(super) fn is_zero(&self) -> bool {
        self.digits.iter().all(|digit| *digit == 0)
    }

    /// How many places stand after the decimal sign.
    pub(super) fn places(&self) -> usize {
        self.part
    }

    /// The work grows with the product of both lengths.
    pub(super) fn times(&self, other: &Self) -> Self {
        let mut places = vec![0_u32; self.digits.len() + other.digits.len()];
        for (at, a) in self.digits.iter().rev().enumerate() {
            for (after, b) in other.digits.iter().rev().enumerate() {
                places[at + after] += u32::from(a * b);
            }
        }
        let mut carry = 0;
        let digits = places.into_iter().map(|place| {
            let sum = place + carry;
            carry = sum / 10;
            (sum % 10) as u8
        });
        let mut digits: Vec<u8> = digits.collect();
        digits.reverse();
        let negative = self.negative != other.negative;
        Self::new(negative, digits, self.part + other.part)
    }

    /// Rounded half away from zero; none for a division by zero. The work
    /// grows with the product of both lengths.
    pub(super) fn divided_by(&self, other: &Self, decimals: usize) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        // Both as whole numbers, with one more place in the result.
        let zeros = |count| std::iter::repeat_n(0_u8, count);
        let from = self.digits.iter().copied();
        let from = from.chain(zeros(other.part + decimals + 1));
        let by: Vec<u8> = other
            .digits
            .iter()
            .copied()
            .chain(zeros(self.part))
            .collect();
        let by = &by[by.iter().take_while(|digit| **digit == 0).count()..];
        // Without zeros at the start, so that a longer one is greater.
        let mut rest: Vec<u8> = Vec::with_capacity(by.len() + 1);
        let digits = from.map(|digit| {
            if !rest.is_empty() || digit != 0 {
                rest.push(digit);
            }
            let mut times = 0;
            while (rest.len(), &rest[..]) >= (by.len(), by) {
                let mut borrow = 0;
                let taken = by.iter().rev().chain(std::iter::repeat(&0));
                for (place, take) in rest.iter_mut().rev().zip(taken) {
                    let take = take + borrow;
                    borrow = u8::from(*place < take);
                    *place = *place + 10 * borrow - take;
                }
                let zeros = rest.iter().take_while(|digit| **digit == 0).count();
                rest.drain(..zeros);
                times += 1;
            }
            times
        });
        let digits: Vec<u8> = digits.collect();
        let negative = self.negative != other.negative;
        Some(Self::new(negative, digits, decimals + 1).rounded(decimals))
    }

    /// Half away from zero. A number with fewer places stays as it is.
    pub(super) fn rounded(mut self, decimals: usize) -> Self {
        if self.part <= decimals {
            return self;
        }
        let kept = self.digits.len() - self.part + decimals;
        let up = self.digits[kept] >= 5;
        self.digits.truncate(kept);
        if up {
            let nines = self.digits.iter().rev().take_while(|digit| **digit == 9);
            let nines = nines.count();
            self.digits[kept - nines..].fill(0);
            match (kept - nines).checked_sub(1) {
                Some(at) => self.digits[at] += 1,
                None => self.digits.insert(0, 1),
            }
        }
        Self::new(self.negative, self.digits, decimals)
    }

    /// Without zeros at the end of the places after the decimal sign.
    pub(super) fn trimmed(mut self) -> Self {
        let zeros = self.digits.iter().rev().take(self.part);
        let zeros = zeros.take_while(|digit| **digit == 0).count();
        self.digits.truncate(self.digits.len() - zeros);
        self.part -= zeros;
        self
    }

    /// The length of the text with `part` places after the decimal sign, which
    /// are not fewer than there are.
    pub(super) fn length(&self, part: usize) -> usize {
        let whole = self.digits.len() - self.part;
        usize::from(self.negative) + whole + if part > 0 { 1 + part } else { 0 }
    }

    pub(super) fn text(&self, part: usize, sign: char) -> String {
        let mut text = String::with_capacity(self.length(part));
        if self.negative {
            text.push('-');
        }
        let (whole, rest) = self.digits.split_at(self.digits.len() - self.part);
        let digits = |digits: &[u8], text: &mut String| {
            text.extend(digits.iter().map(|digit| char::from(b'0' + digit)));
        };
        digits(whole, &mut text);
        if part > 0 {
            text.push(sign);
            digits(rest, &mut text);
            text.extend(std::iter::repeat_n('0', part - self.part));
        }
        text
    }
}

pub(super) fn sign(format: NumberFormat) -> char {
    match format.decimal() {
        Separator::Dot => '.',
        Separator::Comma => ',',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> Decimal {
        Decimal::read(&ExactNumber::parse(NumberFormat::PLAIN, text).unwrap())
    }

    fn shown(number: &Decimal) -> String {
        number.text(number.places(), '.')
    }

    #[test]
    fn examples_worked_out_by_hand() {
        let times = |a, b| shown(&number(a).times(&number(b)).trimmed());
        assert_eq!(times("3", "19.99"), "59.97");
        assert_eq!(times("-0.1", "0.1"), "-0.01");
        assert_eq!(times("-5", "0"), "0");
        assert_eq!(times("19.99", "100"), "1999");
        let by = |a, b, n| number(a).divided_by(&number(b), n).map(|n| shown(&n));
        assert_eq!(by("1", "3", 4).unwrap(), "0.3333");
        assert_eq!(by("-2", "3", 2).unwrap(), "-0.67");
        assert_eq!(by("1", "0.004", 0).unwrap(), "250");
        assert_eq!(by("0.05", "10", 2).unwrap(), "0.01");
        assert_eq!(by("0", "7", 2).unwrap(), "0.00");
        assert_eq!(by("7", "0", 2), None);
        let round = |a, n| shown(&number(a).rounded(n));
        assert_eq!(round("9.995", 2), "10.00");
        assert_eq!(round("-0.4", 0), "0");
        assert_eq!(round("99.5", 0), "100");
        assert_eq!(round("1.2", 4), "1.2");
    }

    /// Against whole numbers of a computer, which hold all of these exactly.
    #[test]
    fn products_and_quotients_agree_with_whole_numbers() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |digits: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            i128::from(seed >> 8) % 10_i128.pow(digits)
        };
        let write = |value: i128, places: usize| {
            let sign = if value < 0 { "-" } else { "" };
            let digits = format!("{:0width$}", value.abs(), width = places + 1);
            let (whole, part) = digits.split_at(digits.len() - places);
            let dot = if places > 0 { "." } else { "" };
            format!("{sign}{whole}{dot}{part}")
        };
        for round in 0..3000 {
            let digits = 1 + round % 9;
            let (mut a, mut b) = (next(digits), next(1 + (round / 9) % 9));
            if round % 2 == 0 {
                a = -a;
            }
            if round % 3 == 0 {
                b = -b;
            }
            let (pa, pb) = (round as usize % 4, round as usize / 4 % 4);
            let (x, y) = (number(&write(a, pa)), number(&write(b, pb)));
            let product = Decimal::new(
                a * b < 0,
                {
                    let text = (a * b).abs().to_string();
                    text.bytes().map(|digit| digit - b'0').collect()
                },
                pa + pb,
            );
            assert_eq!(shown(&x.times(&y).trimmed()), shown(&product.trimmed()));
            let decimals = round as usize % 5;
            let quotient = x.divided_by(&y, decimals).map(|n| shown(&n));
            let expected = (b != 0).then(|| {
                let from = a.abs() * 10_i128.pow((pb + decimals) as u32);
                let by = b.abs() * 10_i128.pow(pa as u32);
                let value = (2 * from + by) / (2 * by);
                write(if (a < 0) != (b < 0) { -value } else { value }, decimals)
            });
            assert_eq!(quotient, expected, "{a} {pa} {b} {pb} {decimals}");
        }
    }
}
