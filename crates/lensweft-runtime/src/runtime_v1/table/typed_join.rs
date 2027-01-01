//! Join version 2: the step says how the cells of each pair are compared and
//! what happens to rows without a partner or with several. A cell that is empty
//! or no such value never has a partner. It is counted for the run report.
use super::typed::{folded, position, Day, Reader};
use super::{caption, fits, like, position_of, text, Columns, Failure};
use crate::csv::{DataTable, Row};
use crate::portable_date::runtime_v1::parse_format::Pattern;
use crate::runtime_v1::{JoinMatches, KeyCells};
use lensweft_editor::workflow::{
    typed_join::{JoinCompare, RowsAlone, SeveralPartners, TypedJoin},
    typed_table::{CellCompare, ExactNumber, NumberFormat},
};
use lensweft_editor::Scalar;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

pub(super) mod compare;

type Check<'c> = &'c dyn Fn() -> Result<(), Failure>;

/// A step with the name of each column it uses.
pub(super) struct Join {
    step: TypedJoin,
    /// The left and the right column of each pair.
    pairs: Vec<[String; 2]>,
    added: Option<Vec<String>>,
}

/// What a join gives and what its report says.
pub(super) struct Joined {
    pub(super) table: DataTable,
    /// The rows of the left table without a partner.
    pub(super) unmatched: DataTable,
    /// The left and then the right column of each pair.
    pub(super) cells: Vec<KeyCells>,
    /// The rows of the right table without a partner.
    pub(super) right_alone: usize,
    pub(super) matches: JoinMatches,
}

/// One cell of a key. Equal ones belong together.
#[derive(Eq, Hash, PartialEq)]
pub(super) enum Part<'t> {
    Text(Cow<'t, str>),
    Number(ExactNumber<'t>),
    Day(Day),
}

#[derive(Clone, Copy)]
pub(super) enum Read {
    Text(JoinCompare),
    Number(NumberFormat),
    Day(Pattern),
}

/// No white space at the ends, and one space between two words.
fn plain_spaces(cell: &str) -> Cow<'_, str> {
    let trimmed = cell.trim();
    let mut after_space = false;
    let plain = trimmed.chars().all(|c| {
        let extra = c.is_whitespace() && (after_space || c != ' ');
        after_space = c == ' ';
        !extra
    });
    if plain {
        return Cow::Borrowed(trimmed);
    }
    let mut text = String::with_capacity(trimmed.len());
    for word in trimmed.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
    }
    Cow::Owned(text)
}

/// A cell as a key: equal ones belong together. It is empty when the cell has
/// no text that counts.
pub(super) fn text_part(cell: &str, ignore_case: bool, ignore_spaces: bool) -> Cow<'_, str> {
    let text = if ignore_spaces {
        plain_spaces(cell)
    } else {
        Cow::Borrowed(cell)
    };
    if ignore_case {
        Cow::Owned(folded(&text))
    } else {
        text
    }
}

fn nfc(text: Cow<'_, str>) -> Cow<'_, str> {
    if text.is_ascii() {
        text
    } else {
        Cow::Owned(text.nfc().collect())
    }
}

pub(super) fn text_key(cell: &str, rule: JoinCompare) -> Cow<'_, str> {
    let JoinCompare::Text {
        ignore_case,
        ignore_spaces,
        normalize_nfc,
        ignore_leading_zeros,
    } = rule
    else {
        unreachable!("text reader requires a text rule");
    };
    if !normalize_nfc && !ignore_leading_zeros {
        return text_part(cell, ignore_case, ignore_spaces);
    }
    let text = text_part(cell, false, ignore_spaces);
    if ignore_leading_zeros
        && text.len() > 1
        && text.starts_with('0')
        && text.bytes().all(|b| b.is_ascii_digit())
    {
        let start = text
            .bytes()
            .position(|b| b != b'0')
            .unwrap_or(text.len() - 1);
        return match text {
            Cow::Borrowed(text) => Cow::Borrowed(&text[start..]),
            Cow::Owned(mut text) => {
                text.drain(..start);
                Cow::Owned(text)
            }
        };
    }
    let text = if normalize_nfc { nfc(text) } else { text };
    if ignore_case {
        let folded = Cow::Owned(folded(&text));
        if normalize_nfc {
            nfc(folded)
        } else {
            folded
        }
    } else {
        text
    }
}

impl Read {
    pub(super) fn sides(compare: JoinCompare) -> Result<[Self; 2], Failure> {
        let day = |pattern: &str| Pattern::token(pattern).map(Self::Day);
        Ok(match compare {
            JoinCompare::Text { .. } => [Self::Text(compare); 2],
            JoinCompare::Number { left, right } => [Self::Number(left), Self::Number(right)],
            JoinCompare::Date { left, right } => [day(left.as_str())?, day(right.as_str())?],
        })
    }

    /// The value of a cell, and none for a cell that never has a partner.
    fn part<'t>(self, cell: &'t str, count: &mut KeyCells) -> Option<Part<'t>> {
        let part = match self {
            Self::Text(rule) => {
                let text = text_key(cell, rule);
                if text.is_empty() {
                    count.empty += 1;
                    return None;
                }
                Some(Part::Text(text))
            }
            Self::Number(format) => ExactNumber::parse(format, cell).map(Part::Number),
            Self::Day(pattern) => Reader::day(pattern, cell).map(Part::Day),
        };
        count.add(cell, part.is_some());
        part
    }
}

/// The key of one row. Every cell is read, so that the counts are of whole
/// columns.
pub(super) fn key<'t>(
    row: &'t Row,
    reads: &[(usize, Read)],
    counts: &mut [KeyCells],
) -> Option<Vec<Part<'t>>> {
    let mut key = Some(Vec::with_capacity(reads.len()));
    for (&(at, read), count) in reads.iter().zip(counts) {
        match (read.part(&row.cells[at], count), &mut key) {
            (Some(part), Some(key)) => key.push(part),
            _ => key = None,
        }
    }
    key
}

/// The rows of the right table that have one key.
struct Partners {
    first: usize,
    last: usize,
    rows: usize,
    /// The text in the added columns of the first one.
    first_text: usize,
    /// The text in the added columns of them all.
    text: usize,
    found: bool,
}

/// The rows of the right table by their key.
struct Index<'t> {
    keys: HashMap<Vec<Part<'t>>, usize>,
    groups: Vec<Partners>,
    /// For each row the next one with the same key.
    next: Vec<Option<usize>>,
}

impl<'t> Index<'t> {
    fn new(
        table: &'t DataTable,
        reads: &[(usize, Read)],
        added: &[usize],
        counts: &mut [KeyCells],
        check: Check<'_>,
    ) -> Result<Self, Failure> {
        let mut index = Self {
            keys: HashMap::new(),
            groups: Vec::new(),
            next: vec![None; table.rows.len()],
        };
        for (at, row) in table.rows.iter().enumerate() {
            check()?;
            let Some(key) = key(row, reads, counts) else {
                continue;
            };
            let text = text(added.iter().map(|&column| &row.cells[column]));
            let new = index.groups.len();
            let group = *index.keys.entry(key).or_insert(new);
            if group == new {
                index.groups.push(Partners {
                    first: at,
                    last: at,
                    rows: 1,
                    first_text: text,
                    text,
                    found: false,
                });
            } else {
                let group = &mut index.groups[group];
                index.next[group.last] = Some(at);
                group.last = at;
                group.rows += 1;
                group.text += text;
            }
        }
        Ok(index)
    }
}

impl Join {
    pub(super) fn admit(step: TypedJoin, columns: &Columns) -> Result<Self, Failure> {
        let name = |column| caption(columns, column);
        let pairs = step.pairs.iter();
        let pairs = pairs.map(|pair| Ok([name(&pair.left)?, name(&pair.right)?]));
        let pairs = pairs.collect::<Result<Vec<[String; 2]>, Failure>>()?;
        // A column is found by its name, so one name is one key column: this
        // keeps the index within the cells of the right table.
        let mut seen = HashSet::new();
        if !pairs.iter().all(|[_, right]| seen.insert(right)) {
            return Err(Failure::InvalidBinding);
        }
        let added = step.columns.as_ref();
        let added = added.map(|added| added.iter().map(name).collect::<Result<_, _>>());
        let added = added.transpose()?;
        Ok(Self { step, pairs, added })
    }

    fn sides(&self) -> impl Iterator<Item = (&[String; 2], [CellCompare; 2])> {
        let compares = self.step.pairs.iter().map(|pair| pair.compare.sides());
        self.pairs.iter().zip(compares)
    }

    /// The first column that the left or the right table does not have.
    pub(super) fn missing_column(
        &self,
        left: Option<&DataTable>,
        right: Option<&DataTable>,
    ) -> Option<&str> {
        for (side, table) in [left, right].into_iter().enumerate() {
            let Some(table) = table else { continue };
            for (names, compares) in self.sides() {
                if position(table, &names[side], compares[side]).is_err() {
                    return Some(&names[side]);
                }
            }
        }
        let mut added = self.added.iter().flatten();
        added
            .find(|name| right.is_some_and(|table| position_of(table, name, |_| true).is_err()))
            .map(String::as_str)
    }

    pub(super) fn evaluate(
        &self,
        left: &DataTable,
        right: &DataTable,
        check: Check<'_>,
    ) -> Result<Joined, Failure> {
        let mut reads = [Vec::new(), Vec::new()];
        let mut counts = [Vec::new(), Vec::new()];
        for ((names, compares), pair) in self.sides().zip(&self.step.pairs) {
            let read = Read::sides(pair.compare)?;
            for (side, table) in [left, right].into_iter().enumerate() {
                let at = position(table, &names[side], compares[side])?;
                reads[side].push((at, read[side]));
                counts[side].push(KeyCells {
                    column: names[side].clone(),
                    compare: compares[side],
                    empty: 0,
                    unfit: 0,
                });
            }
        }
        let [left_reads, right_reads] = reads;
        let [mut left_counts, mut right_counts] = counts;
        let added = match &self.added {
            Some(names) => names
                .iter()
                .map(|name| position_of(right, name, |_| true))
                .collect::<Result<Vec<_>, _>>()?,
            None => (0..right.columns.len())
                .filter(|column| !right_reads.iter().any(|(key, _)| key == column))
                .collect(),
        };
        let columns: Vec<_> = left
            .columns
            .iter()
            .chain(added.iter().map(|&column| &right.columns[column]))
            .cloned()
            .collect();
        if columns.iter().collect::<HashSet<_>>().len() != columns.len() {
            return Err(Failure::ColumnCollision);
        }
        let keep = self.step.alone == RowsAlone::Keep;

        // Find all partners first, so that the size is known before a row is
        // copied. A key counts once here, however many rows have it.
        let mut index = Index::new(right, &right_reads, &added, &mut right_counts, check)?;
        let mut partners = Vec::with_capacity(left.rows.len());
        let (mut rows, mut size) = (0_usize, text(&columns));
        for row in &left.rows {
            check()?;
            let key = key(row, &left_reads, &mut left_counts);
            let group = key.and_then(|key| index.keys.get(&key).copied());
            let (copies, added_text) = match group {
                None => (usize::from(keep), 0),
                Some(group) => {
                    let group = &mut index.groups[group];
                    group.found = true;
                    match self.step.several {
                        SeveralPartners::Refuse if group.rows > 1 => {
                            return Err(Failure::DuplicateKey)
                        }
                        SeveralPartners::Every => (group.rows, group.text),
                        _ => (1, group.first_text),
                    }
                }
            };
            rows += copies;
            size += copies * text(&*row.cells) + added_text;
            partners.push(group);
        }
        fits(columns.len(), rows, size)?;

        let mut joined = Vec::with_capacity(rows);
        let mut unmatched = Vec::new();
        let mut multiple = 0;
        let mut first = [None; 4];
        let mut examples = first.iter_mut();
        for (position, (row, group)) in left.rows.iter().zip(partners).enumerate() {
            check()?;
            let mut push = |partner: Option<usize>| {
                let added = added.iter().map(|&column| match partner {
                    Some(partner) => right.rows[partner].cells[column].clone(),
                    None => String::new(),
                });
                joined.push(Row {
                    line: row.line,
                    cells: row.cells.iter().cloned().chain(added).collect(),
                });
            };
            let Some(group) = group else {
                if keep {
                    push(None);
                }
                unmatched.push(row.clone());
                continue;
            };
            let group = &index.groups[group];
            multiple += usize::from(group.rows > 1);
            if let Some(slot) = examples.next() {
                *slot = Some([position, group.first]);
            }
            let mut partner = Some(group.first);
            while let Some(at) = partner {
                check()?;
                push(partner);
                partner = match self.step.several {
                    SeveralPartners::Every => index.next[at],
                    _ => None,
                };
            }
        }
        let found = index.groups.iter().filter(|group| group.found);
        let right_alone = right.rows.len() - found.map(|group| group.rows).sum::<usize>();
        // An empty cell is only a text.
        let kind = |&column: &usize| {
            if keep {
                Scalar::Text
            } else {
                right.kinds[column]
            }
        };
        let kinds = left.kinds.iter().copied().chain(added.iter().map(kind));
        let pairs = left_counts.into_iter().zip(right_counts);
        Ok(Joined {
            table: DataTable {
                columns,
                kinds: kinds.collect(),
                rows: joined,
            },
            unmatched: like(left, unmatched),
            cells: pairs.flat_map(|(left, right)| [left, right]).collect(),
            right_alone,
            matches: JoinMatches { multiple, first },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::plain_spaces;

    #[test]
    fn extra_spaces_do_not_count() {
        for (cell, plain) in [
            ("", ""),
            (" \t ", ""),
            ("Mai Anh", "Mai Anh"),
            ("  Mai Anh\u{a0}", "Mai Anh"),
            ("Mai  Anh", "Mai Anh"),
            ("Mai\u{a0}Anh", "Mai Anh"),
            ("Mai \n Anh  B", "Mai Anh B"),
            ("MaiAnh", "MaiAnh"),
        ] {
            assert_eq!(plain_spaces(cell), plain, "{cell:?}");
        }
    }
}
