use super::{ColumnKind, Source};
use crate::{catalog::Locale, ui::rows::is_number};
use lensweft_runtime::{csv::Delimiter, table_file::write_record};
use std::{
    borrow::Cow,
    cmp::Ordering,
    io::{self, Write},
    ops::Range,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

pub(super) const COPY_LIMIT: usize = 256 * 1024;
const MIN_COLUMN: f32 = 72.;
const MAX_COLUMN: f32 = 960.;
const INITIAL_MAX: f32 = 300.;
pub(super) const SAMPLE: usize = 32;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Cell {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    pub anchor: Cell,
    pub active: Cell,
}

impl Selection {
    pub fn single(at: Cell) -> Self {
        Self {
            anchor: at,
            active: at,
        }
    }

    pub fn rows(self) -> Range<usize> {
        self.anchor.row.min(self.active.row)..self.anchor.row.max(self.active.row) + 1
    }

    pub fn cols(self) -> Range<usize> {
        self.anchor.col.min(self.active.col)..self.anchor.col.max(self.active.col) + 1
    }

    pub fn count(self) -> usize {
        self.rows().len().saturating_mul(self.cols().len())
    }

    pub fn contains(self, at: Cell) -> bool {
        self.rows().contains(&at.row) && self.cols().contains(&at.col)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Motion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    First,
    Last,
    PageUp,
    PageDown,
}

impl Motion {
    pub fn destination(self, from: Cell, last: Cell, page: usize) -> Cell {
        let Cell { mut row, mut col } = from;
        match self {
            Self::Left => col = col.saturating_sub(1),
            Self::Right => col = (col + 1).min(last.col),
            Self::Up => row = row.saturating_sub(1),
            Self::Down => row = (row + 1).min(last.row),
            Self::Home => col = 0,
            Self::End => col = last.col,
            Self::First => return Cell::default(),
            Self::Last => return last,
            Self::PageUp => row = row.saturating_sub(page),
            Self::PageDown => row = row.saturating_add(page).min(last.row),
        }
        Cell { row, col }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sort {
    pub col: usize,
    pub descending: bool,
}

pub(super) fn sorted_rows(source: &dyn Source, sort: Sort, stop: &AtomicBool) -> Vec<usize> {
    let numeric = source.column_kind(sort.col);
    // Borrow each key from the source without allocating a copy of its text.
    let mut rows: Vec<_> = (0..source.row_count())
        .take_while(|_| !stop.load(Relaxed))
        .map(|row| {
            let text = source.cell(row, sort.col);
            let decimal = (numeric != Some(ColumnKind::Text) && !source.cell_cut(row, sort.col))
                .then(|| parts(text))
                .flatten();
            (row, text, decimal)
        })
        .collect();
    rows.sort_unstable_by(|&(a, a_text, an), &(b, b_text, bn)| {
        let order = match (an, bn) {
            (Some(a), Some(b)) => compare_numbers(a, b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a_text.cmp(b_text),
        };
        let order = if sort.descending {
            order.reverse()
        } else {
            order
        };
        order.then_with(|| a.cmp(&b))
    });
    rows.into_iter().map(|(row, _, _)| row).collect()
}

pub(super) fn source_row(order: &[usize], row: usize) -> usize {
    order.get(row).copied().unwrap_or(row)
}

pub(super) fn matches(
    source: &dyn Source,
    order: &[usize],
    query: &str,
    stop: &AtomicBool,
) -> Vec<Cell> {
    let normalizer = icu_normalizer::ComposingNormalizer::new_nfc();
    let query = normalizer.normalize(&query.to_lowercase()).into_owned();
    if query.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let columns = source.column_count();
    for row in 0..source.row_count() {
        if stop.load(Relaxed) {
            break;
        }
        let from = source_row(order, row);
        for col in 0..columns {
            let text = source.cell(from, col);
            let matched = if text
                .bytes()
                .any(|c| c.is_ascii_uppercase() || !c.is_ascii())
            {
                normalizer.normalize(&text.to_lowercase()).contains(&query)
            } else {
                text.contains(&query)
            };
            if matched {
                found.push(Cell { row, col });
            }
        }
    }
    found
}

#[derive(Default)]
struct Clipboard(Vec<u8>);

impl Write for Clipboard {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > COPY_LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if bytes.contains(&0) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A cell as the grid draws it: the thousands of a known number are apart. The
/// value bar, the sum, Copy and CSV have the cell itself.
pub(super) fn shown(source: &dyn Source, row: usize, col: usize, locale: Locale) -> Cow<'_, str> {
    let cell = source.cell(row, col);
    if source.cell_cut(row, col) {
        format!("{cell}…").into()
    } else if source.column_kind(col) == Some(ColumnKind::Number) {
        locale.grouped(cell).into()
    } else {
        cell.into()
    }
}

/// The columns that are read from their end: a step made them as numbers, or
/// every cell looked at is one. The whole column keeps one side.
pub(super) fn right_columns(source: &dyn Source) -> Vec<bool> {
    let right = |col| match source.column_kind(col) {
        Some(kind) => kind == ColumnKind::Number,
        None => {
            let mut some = false;
            (0..source.row_count().min(SAMPLE)).all(|row| {
                let cell = source.cell(row, col);
                let number = !source.cell_cut(row, col) && is_number(cell);
                some |= number;
                number || cell.trim().is_empty()
            }) && some
        }
    };
    (0..source.column_count()).map(right).collect()
}

pub(super) fn copy(
    source: &dyn Source,
    order: &[usize],
    selection: Selection,
) -> io::Result<(String, usize)> {
    let mut out = Clipboard::default();
    let mut formulas = 0;
    if selection.count() == 1 {
        let text = source.cell(
            source_row(order, selection.active.row),
            selection.active.col,
        );
        out.write_all(text.as_bytes())?;
        formulas = write_record([text], Delimiter::Tab, &mut io::sink(), &|| Ok(()))?;
    } else {
        for row in selection.rows() {
            let row = source_row(order, row);
            let fields = selection.cols().map(|col| source.cell(row, col));
            formulas += write_record(fields, Delimiter::Tab, &mut out, &|| Ok(()))?;
        }
    }
    Ok((String::from_utf8(out.0).expect("UTF-8 cells"), formulas))
}

type Number<'a> = (bool, &'a str, &'a str);

/// Number-like identifiers with leading zeroes and ambiguous separators are
/// text.
fn parts(text: &str) -> Option<Number<'_>> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, frac) = match digits.split_once('.') {
        Some((whole, frac)) if !frac.is_empty() => (whole, frac),
        Some(_) => return None,
        None => (digits, ""),
    };
    let fraction = frac.trim_end_matches('0');
    let negative = text.starts_with('-') && (whole != "0" || !fraction.is_empty());
    (!whole.is_empty()
        && (whole.len() == 1 || !whole.starts_with('0'))
        && whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit()))
    .then_some((negative, whole, fraction))
}

fn compare_numbers(a: Number<'_>, b: Number<'_>) -> Ordering {
    let (a_negative, a_whole, a_fraction) = a;
    let (b_negative, b_whole, b_fraction) = b;
    b_negative.cmp(&a_negative).then_with(|| {
        let magnitude = a_whole
            .len()
            .cmp(&b_whole.len())
            .then_with(|| a_whole.cmp(b_whole))
            .then_with(|| a_fraction.cmp(b_fraction));
        if a_negative {
            magnitude.reverse()
        } else {
            magnitude
        }
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Decimal {
    units: i128,
    scale: u32,
}

impl Decimal {
    fn parse(text: &str) -> Option<Self> {
        let (negative, whole, frac) = parts(text)?;
        let scale = u32::try_from(frac.len()).ok()?;
        10_i128.checked_pow(scale)?;
        let units = whole.bytes().chain(frac.bytes()).try_fold(0_i128, |n, b| {
            let digit = i128::from(b - b'0');
            n.checked_mul(10)?
                .checked_add(if negative { -digit } else { digit })
        })?;
        Some(Self { units, scale })
    }

    fn checked_add(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);
        let left = self.units.checked_mul(10_i128.pow(scale - self.scale))?;
        let right = other.units.checked_mul(10_i128.pow(scale - other.scale))?;
        let mut units = left.checked_add(right)?;
        let mut scale = scale;
        while scale > 0 && units % 10 == 0 {
            units /= 10;
            scale -= 1;
        }
        Some(Self { units, scale })
    }

    fn text(self) -> String {
        let digits = self.units.unsigned_abs().to_string();
        let scale = self.scale as usize;
        let sign = if self.units < 0 { "-" } else { "" };
        if scale == 0 {
            return format!("{sign}{digits}");
        }
        let (whole, frac) = digits.split_at(digits.len().saturating_sub(scale));
        let whole = if whole.is_empty() { "0" } else { whole };
        format!("{sign}{whole}.{frac:0>scale$}")
    }
}

pub(super) fn sum(
    source: &dyn Source,
    order: &[usize],
    selection: Selection,
    stop: &AtomicBool,
) -> Option<String> {
    let mut total = Decimal::default();
    for col in selection.cols() {
        if source.column_kind(col) == Some(ColumnKind::Text) {
            return None;
        }
        for row in selection.rows() {
            if stop.load(Relaxed) {
                return None;
            }
            let row = source_row(order, row);
            if source.cell_cut(row, col) {
                return None;
            }
            let text = source.cell(row, col);
            total = total.checked_add(Decimal::parse(text)?)?;
        }
    }
    Some(total.text())
}

/// Bound sizing work at open, independently of the retained row count.
pub(super) fn initial_widths(source: &dyn Source) -> Vec<f32> {
    (0..source.column_count())
        .map(|col| fit_width(source, col, SAMPLE, INITIAL_MAX))
        .collect()
}

pub(super) fn fit_width(source: &dyn Source, col: usize, rows: usize, max: f32) -> f32 {
    fn estimate(text: &str, max: f32) -> f32 {
        let mut width: f32 = 0.;
        for ch in text.chars() {
            // Allow for proportional text, Vietnamese diacritics, combining
            // marks and wide scripts without scanning unbounded cell text.
            width += match ch {
                '\u{0300}'..='\u{036f}' => 0.,
                'i' | 'l' | 'I' | '\'' | '.' => 4.,
                'm' | 'w' | 'M' | 'W' => 10.,
                '\u{2e80}'..='\u{9fff}' | '\u{1f300}'..='\u{1faff}' => 14.,
                _ => 7.5,
            };
            if width >= max {
                break;
            }
        }
        width
    }
    let head = estimate(source.column_name(col), max) + 66.;
    // Room for the signs between the thousands.
    let signs = |text: &str| match source.column_kind(col) {
        Some(ColumnKind::Number) => (text.len() / 3) as f32 * 4.,
        _ => 0.,
    };
    (0..source.row_count().min(rows))
        .map(|row| source.cell(row, col))
        .map(|cell| estimate(cell, max) + signs(cell) + 20.)
        .try_fold(head, |width, cell| {
            (width < max && cell < max).then_some(width.max(cell))
        })
        .unwrap_or(max)
        .clamp(MIN_COLUMN, max)
}

/// Prefix sums keep each viewport lookup logarithmic in the column count.
pub(super) struct Columns {
    edges: Vec<f32>,
}

impl Columns {
    pub fn new(widths: Vec<f32>) -> Self {
        let mut edges = Vec::with_capacity(widths.len() + 1);
        edges.push(0.);
        for width in widths {
            edges.push(edges.last().copied().unwrap_or(0.) + width);
        }
        Self { edges }
    }

    pub fn left(&self, col: usize) -> f32 {
        self.edges[col]
    }

    pub fn width(&self, col: usize) -> f32 {
        self.edges[col + 1] - self.edges[col]
    }

    pub fn total(&self) -> f32 {
        *self.edges.last().expect("first edge")
    }

    pub fn at(&self, x: f32) -> usize {
        self.edges
            .partition_point(|edge| *edge <= x)
            .saturating_sub(1)
    }

    pub fn visible(&self, left: f32, right: f32) -> Range<usize> {
        let start = self.at(left);
        let end = self
            .edges
            .partition_point(|edge| *edge < right)
            .min(self.edges.len() - 1);
        start..end.max(start)
    }

    pub fn resize(&mut self, col: usize, width: f32) {
        let change = width.clamp(MIN_COLUMN, MAX_COLUMN) - self.width(col);
        for edge in &mut self.edges[col + 1..] {
            *edge += change;
        }
    }
}
