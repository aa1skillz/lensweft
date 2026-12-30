//! Read-only suggestions for Compare. Positions and row examples are zero-based
//! and refer only to the supplied snapshots. Never persist them as identities.
use super::{
    typed::Reader,
    typed_join::{self, text_key, text_part},
    DataTable,
};
use crate::runtime_v1::KeyCells;
use lensweft_editor::workflow::{
    typed_join::{JoinCompare, MAX_JOIN_PAIRS},
    typed_table::{CellCompare, DatePattern, ExactNumber, NumberFormat, Separator, DATE_PATTERNS},
};
use lensweft_editor::Scalar;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    hash::Hash,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
mod tests;

const WIDTH: usize = 16;
const ROWS: usize = 40_000;
const SHORTLIST: usize = 8;
const SAMPLE: usize = 256;
const EXACT: JoinCompare = JoinCompare::Text {
    ignore_case: false,
    ignore_spaces: false,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

/// Left and right column positions.
pub type Pair = [usize; 2];

#[derive(Debug, PartialEq, Eq)]
pub struct Suggestions {
    pub rows_checked: [usize; 2],
    pub columns_checked: [usize; 2],
    pub keys: Vec<Candidate>,
    /// Independent changes to the first candidate. Gains can overlap.
    pub hints: Vec<Hint>,
    /// Disjoint non-key pairs and the suggested v3 comparisons. Types are
    /// inferred from at most 256 evenly spaced rows per side.
    pub values: Vec<(Pair, JoinCompare)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate {
    pub columns: Vec<Pair>,
    /// One-to-one exact text matches. Compare refuses any duplicate key.
    pub matched: usize,
    /// Rows with no opposite key, including incomplete keys.
    pub only: [usize; 2],
    /// Number of distinct nonempty keys occurring more than once per side.
    pub duplicates: [usize; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Case,
    Spaces,
    Unicode,
    LeadingZeros,
    Number,
    Date,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Hint {
    pub columns: Pair,
    pub reason: Reason,
    /// Number also ignores leading zeros and can merge other spellings.
    pub compare: Option<JoinCompare>,
    /// New unique pairs. Subtract lost for the net change.
    pub added: usize,
    /// Previously unique pairs absent under this rule.
    pub lost: usize,
    pub duplicates: [usize; 2],
    /// Up to three newly paired rows, in source order.
    pub examples: Vec<[usize; 2]>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cancelled;

struct Search<'a> {
    tables: [&'a DataTable; 2],
    rows: [usize; 2],
    widths: [usize; 2],
    cancel: &'a AtomicBool,
    deadline: Option<Instant>,
}

impl<'a> Search<'a> {
    fn check(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed)
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    fn cell(&self, side: usize, row: usize, col: usize) -> &'a str {
        &self.tables[side].rows[row].cells[col]
    }

    fn samples(&self, side: usize) -> impl Iterator<Item = usize> {
        let n = self.rows[side];
        let count = n.min(SAMPLE);
        (0..count).map(move |i| i * n / count)
    }

    fn name(&self, [l, r]: Pair) -> bool {
        let clean = |s: &str| {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        let left = clean(&self.tables[0].columns[l]);
        !left.is_empty() && left == clean(&self.tables[1].columns[r])
    }

    // A secondary signal when raw strings never meet, e.g. renamed
    // columns containing "001" and "1". Never used for reported counts.
    fn sketch(&self, side: usize, col: usize) -> Result<HashSet<Sample<'a>>, Cancelled> {
        let mut set = HashSet::new();
        for i in self.samples(side) {
            self.check()?;
            let t = self.cell(side, i, col);
            if t.is_empty() {
                continue;
            }
            if let Some(n) = numbers().into_iter().find_map(|f| ExactNumber::parse(f, t)) {
                set.insert(Sample::Number(n));
            } else if let Some(day) = dates().into_iter().find_map(|d| {
                let Reader::Date(pattern) = Reader::new(CellCompare::Date(d)).ok()? else {
                    return None;
                };
                Reader::day(pattern, t)
            }) {
                set.insert(Sample::Date(day));
            } else {
                let text = text_part(t, true, true);
                if !text.is_empty() {
                    set.insert(Sample::Text(text.nfc().collect()));
                }
            }
        }
        Ok(set)
    }

    // Probe the whole right side with evenly spaced left values, so shuffling
    // rows does not hide a key. A hit counts once per distinct value and pair.
    fn shortlist(&self) -> Result<Vec<(Pair, usize, bool)>, Cancelled> {
        let mut probes = HashMap::new();
        let mut present = [[false; WIDTH]; 2];
        for (side, nonempty) in present.iter_mut().enumerate() {
            for i in 0..self.rows[side] {
                self.check()?;
                for (j, cell) in self.tables[side].rows[i]
                    .cells
                    .iter()
                    .take(self.widths[side])
                    .enumerate()
                {
                    nonempty[j] |= !cell.is_empty();
                }
            }
        }
        for i in self.samples(0) {
            for j in 0..self.widths[0] {
                let s = self.cell(0, i, j);
                if !s.is_empty() {
                    let entry = probes.entry(s).or_insert((0u16, 0u16));
                    entry.0 |= 1 << j;
                }
            }
        }
        let mut hits = [[0; WIDTH]; WIDTH];
        for i in 0..self.rows[1] {
            self.check()?;
            for (j, cell) in self.tables[1].rows[i]
                .cells
                .iter()
                .take(self.widths[1])
                .enumerate()
            {
                if let Some((mask, seen)) = probes.get_mut(cell.as_str()) {
                    if *seen & (1 << j) != 0 {
                        continue;
                    }
                    *seen |= 1 << j;
                    let mut bits = *mask;
                    while bits != 0 {
                        hits[bits.trailing_zeros() as usize][j] += 1;
                        bits &= bits - 1;
                    }
                }
            }
        }
        let sketches = |side: usize| {
            (0..self.widths[side])
                .map(|c| self.sketch(side, c))
                .collect::<Result<Vec<_>, Cancelled>>()
        };
        let (left, right) = (sketches(0)?, sketches(1)?);
        let mut pairs = Vec::new();
        for (l, row) in hits.iter().enumerate() {
            self.check()?;
            for (r, &score) in row.iter().enumerate() {
                if present[0][l] && present[1][r] {
                    let evidence = if score > 0 {
                        score + SAMPLE
                    } else {
                        left[l].intersection(&right[r]).count()
                    };
                    pairs.push(([l, r], evidence, self.name([l, r])));
                }
            }
        }
        pairs.sort_by_key(|&(_, score, name)| Reverse((score, name)));
        Ok(pairs)
    }

    // One group per key, never a cross product. Keep the first positions
    // for examples only when both sides are unique.
    fn count<K: Eq + Hash>(
        &self,
        mut key: impl FnMut(usize, usize) -> Option<K>,
    ) -> Result<Counts, Cancelled> {
        let mut groups = HashMap::with_capacity(self.rows[0].max(self.rows[1]));
        let mut out = Counts {
            only: self.rows,
            ..Counts::default()
        };
        for side in 0..2 {
            for i in 0..self.rows[side] {
                self.check()?;
                let Some(k) = key(side, i) else { continue };
                let (counts, positions) = groups.entry(k).or_insert(([0u32; 2], [0u32; 2]));
                counts[side] += 1;
                if counts[side] == 2 {
                    out.duplicates[side] += 1;
                }
                positions[side] = i as u32;
            }
        }
        for (counts, positions) in groups.into_values() {
            self.check()?;
            if !counts.contains(&0) {
                for (n, count) in out.only.iter_mut().zip(counts) {
                    *n -= count as usize;
                }
                if counts == [1, 1] {
                    out.matches.push(positions.map(|i| i as usize));
                }
            }
        }
        Ok(out)
    }

    fn exact(&self, columns: &[Pair]) -> Result<Counts, Cancelled> {
        self.count(|s, i| {
            let first = self.cell(s, i, columns[0][s]);
            let second = columns.get(1).map(|p| self.cell(s, i, p[s]));
            (!first.is_empty() && second != Some("")).then_some((first, second))
        })
    }

    fn keys(&self, pairs: &[(Pair, usize, bool)]) -> Result<Vec<Candidate>, Cancelled> {
        let mut keys = Vec::new();
        for &(pair, _, _) in pairs {
            if pair
                .iter()
                .enumerate()
                .any(|(s, &c)| self.tables[s].kinds[c] != Scalar::Text)
            {
                continue;
            }
            keys.push(self.exact(&[pair])?.candidate(vec![pair]));
            if keys.len() == SHORTLIST {
                break;
            }
        }
        // Adding a column cannot repair missing partners. Try a small
        // number of disjoint combinations only where duplicates exist.
        let mut budget = 4;
        let singles = keys.len();
        for i in 0..singles {
            for j in i + 1..singles {
                let (a, b) = (&keys[i], &keys[j]);
                let (x, y) = (a.columns[0], b.columns[0]);
                if budget == 0
                    || x[0] == y[0]
                    || x[1] == y[1]
                    || a.duplicates == [0, 0]
                    || b.duplicates == [0, 0]
                {
                    continue;
                }
                budget -= 1;
                let mut cols = vec![x, y];
                cols.sort();
                let counts = self.exact(&cols)?;
                if !counts.matches.is_empty() {
                    keys.push(counts.candidate(cols));
                }
            }
        }
        keys.sort_by_cached_key(|k| {
            Reverse((
                k.matched > 0,
                k.duplicates == [0, 0],
                k.matched,
                Reverse(k.columns.len()),
                // Stable sort preserves the shortlist's value evidence
                // before the name tie-breaker for single columns.
                k.columns.len() > 1 && k.columns.iter().all(|&p| self.name(p)),
            ))
        });
        keys.truncate(SHORTLIST);
        Ok(keys)
    }
}

#[derive(Eq, Hash, PartialEq)]
enum Sample<'a> {
    Text(String),
    Number(ExactNumber<'a>),
    Date(super::typed::Day),
}

#[derive(Default)]
struct Counts {
    only: [usize; 2],
    duplicates: [usize; 2],
    matches: Vec<[usize; 2]>,
}

impl Counts {
    fn candidate(self, columns: Vec<Pair>) -> Candidate {
        Candidate {
            columns,
            matched: self.matches.len(),
            only: self.only,
            duplicates: self.duplicates,
        }
    }
}

fn numbers() -> [NumberFormat; 2] {
    use Separator::{Comma, Dot};
    [
        NumberFormat::new(Dot, Some(Comma)).unwrap(),
        NumberFormat::new(Comma, Some(Dot)).unwrap(),
    ]
}

fn dates() -> [DatePattern; 3] {
    DATE_PATTERNS.map(|s| DatePattern::new(s).unwrap())
}

impl<'a> Search<'a> {
    fn values(&self, pairs: &[(Pair, usize, bool)], key: &[Pair]) -> Vec<(Pair, JoinCompare)> {
        let mut used = key.to_vec();
        let mut values = Vec::new();
        for &(p, score, name) in pairs {
            if (!name && score == 0) || used.iter().any(|k| k[0] == p[0] || k[1] == p[1]) {
                continue;
            }
            let fits = |side: usize, read: Reader| {
                let mut any = false;
                for i in self.samples(side) {
                    let cell = self.cell(side, i, p[side]);
                    if !cell.is_empty() {
                        any = true;
                        if !read.fits(cell) {
                            return false;
                        }
                    }
                }
                any
            };
            let number = |s| numbers().into_iter().find(|&f| fits(s, Reader::Number(f)));
            let date = |s| {
                dates()
                    .into_iter()
                    .find(|&d| fits(s, Reader::new(CellCompare::Date(d)).unwrap()))
            };
            let compare = if let (Some(left), Some(right)) = (number(0), number(1)) {
                JoinCompare::Number { left, right }
            } else if let (Some(left), Some(right)) = (date(0), date(1)) {
                JoinCompare::Date { left, right }
            } else {
                EXACT
            };
            used.push(p);
            values.push((p, compare));
        }
        values
    }

    fn hints(&self, key: &Candidate) -> Result<Vec<Hint>, Cancelled> {
        if key.matched == self.rows[0].min(self.rows[1]) {
            return Ok(Vec::new());
        }
        let mut hints: Vec<Hint> = Vec::new();
        for &p in &key.columns {
            let other = key.columns.iter().find(|&&pair| pair != p);
            let rest = |s: usize, i| match other {
                None => Some(""),
                Some(pair) => {
                    let t = self.cell(s, i, pair[s]);
                    (!t.is_empty()).then_some(t)
                }
            };
            let mut record = |reason, compare, counts: Counts| {
                let mut added = counts.matches;
                let total = added.len();
                added.retain(|&[a, b]| self.cell(0, a, p[0]) != self.cell(1, b, p[1]));
                if added.is_empty() {
                    return;
                }
                let lost = key.matched.saturating_sub(total - added.len());
                if lost != 0 && matches!(reason, Reason::Unicode | Reason::LeadingZeros) {
                    return;
                }
                let gain = added.len();
                if gain > 3 {
                    added.select_nth_unstable(3);
                    added.truncate(3);
                }
                added.sort();
                let hint = Hint {
                    columns: p,
                    reason,
                    compare,
                    added: gain,
                    lost,
                    duplicates: counts.duplicates,
                    examples: added,
                };
                let rank = |h: &Hint| {
                    (
                        h.duplicates == [0, 0],
                        h.added as isize - h.lost as isize,
                        h.added,
                    )
                };
                if let Some(old) = hints
                    .last_mut()
                    .filter(|h| h.columns == p && h.reason == reason)
                {
                    if rank(&hint) > rank(old) {
                        *old = hint;
                    }
                } else {
                    hints.push(hint);
                }
            };
            // Skip transformations that cannot change any checked key.
            let mut case = false;
            let mut spaces = false;
            let mut unicode = false;
            let mut zeros = false;
            let mut separators = false;
            let mut slash = false;
            for (side, &col) in p.iter().enumerate() {
                for i in 0..self.rows[side] {
                    self.check()?;
                    let t = self.cell(side, i, col);
                    unicode |= !t.is_ascii();
                    case |= t.bytes().any(|b| b.is_ascii_uppercase());
                    spaces |= t.bytes().any(|b| b.is_ascii_whitespace());
                    zeros |= t.len() > 1 && t.starts_with('0');
                    separators |= t.contains(['.', ',']) || t.starts_with("-0");
                    slash |= t.contains('/');
                }
            }
            for reason in [
                Reason::Case,
                Reason::Spaces,
                Reason::Unicode,
                Reason::LeadingZeros,
            ] {
                match reason {
                    Reason::Case if !case && !unicode => continue,
                    Reason::Spaces if !spaces && !unicode => continue,
                    Reason::Unicode if !unicode => continue,
                    Reason::LeadingZeros if !zeros => continue,
                    _ => {}
                }
                let compare = JoinCompare::Text {
                    ignore_case: reason == Reason::Case,
                    ignore_spaces: reason == Reason::Spaces,
                    normalize_nfc: reason == Reason::Unicode,
                    ignore_leading_zeros: reason == Reason::LeadingZeros,
                };
                let counts = self.count(|s, i| {
                    let part = text_key(self.cell(s, i, p[s]), compare);
                    (!part.is_empty()).then_some((part, rest(s, i)?))
                })?;
                if matches!(reason, Reason::Unicode | Reason::LeadingZeros) {
                    if counts.duplicates != [0, 0] {
                        continue;
                    }
                    if self.tables.map(|t| t.rows.len()) != self.rows {
                        let modes: Vec<_> = key.columns.iter().map(|&p| (p, EXACT)).collect();
                        let at = key.columns.iter().position(|&pair| pair == p).unwrap();
                        if rule_gain(self.tables, &modes, at, compare, self.cancel).is_none() {
                            continue;
                        }
                    }
                }
                record(reason, Some(compare), counts);
            }
            let formats = if separators {
                numbers().to_vec()
            } else if zeros {
                vec![NumberFormat::PLAIN]
            } else {
                Vec::new()
            };
            for &left in &formats {
                for &right in &formats {
                    let counts = self.count(|s, i| {
                        Some((
                            ExactNumber::parse([left, right][s], self.cell(s, i, p[s]))?,
                            rest(s, i)?,
                        ))
                    })?;
                    record(
                        Reason::Number,
                        Some(JoinCompare::Number { left, right }),
                        counts,
                    );
                }
            }
            if !slash {
                continue;
            }
            for left in dates() {
                for right in dates() {
                    if left == right {
                        continue;
                    }
                    let compare = JoinCompare::Date { left, right };
                    let readers = compare.sides().map(|c| Reader::new(c).unwrap());
                    let counts = self.count(|s, i| {
                        let Reader::Date(d) = readers[s] else {
                            return None;
                        };
                        Some((Reader::day(d, self.cell(s, i, p[s]))?, rest(s, i)?))
                    })?;
                    record(Reason::Date, Some(compare), counts);
                }
            }
        }
        Ok(hints)
    }
}

/// Consider the first 16 columns and 40,000 rows per side. Sampling prunes
/// candidates and proposes value types only. All reported counts cover the
/// complete checked prefixes. No setting is applied.
pub fn suggest(
    left: &DataTable,
    right: &DataTable,
    cancel: &AtomicBool,
) -> Result<Suggestions, Cancelled> {
    let tables = [left, right];
    let rows = tables.map(|t| t.rows.len().min(ROWS));
    let widths = tables.map(|t| t.columns.len().min(WIDTH));
    let search = Search {
        tables,
        rows,
        widths,
        cancel,
        deadline: None,
    };
    search.check()?;
    let pairs = search.shortlist()?;
    let keys = search.keys(&pairs)?;
    let mut hints = Vec::new();
    let mut values = Vec::new();
    if let Some(best) = keys.first() {
        hints = search.hints(best)?;
        values = search.values(&pairs, &best.columns);
    }
    search.check()?;
    Ok(Suggestions {
        rows_checked: rows,
        columns_checked: widths,
        keys,
        hints,
        values,
    })
}

/// Check one rule change against every row using the same readers as Compare.
/// A result requires more unique matches, no lost pairs, and no duplicate keys.
pub fn rule_gain(
    tables: [&DataTable; 2],
    pairs: &[(Pair, JoinCompare)],
    at: usize,
    rule: JoinCompare,
    cancel: &AtomicBool,
) -> Option<(usize, usize)> {
    const MAX_RULE_ROWS: usize = 100_000;
    let rows = tables.map(|t| t.rows.len());
    let widths = tables.map(|t| t.columns.len());
    if at >= pairs.len()
        || pairs.len() > MAX_JOIN_PAIRS
        || rows.iter().any(|&n| n > MAX_RULE_ROWS)
        || pairs.iter().any(|(p, _)| (0..2).any(|s| p[s] >= widths[s]))
    {
        return None;
    }
    let search = Search {
        tables,
        rows,
        widths,
        cancel,
        deadline: Some(Instant::now() + Duration::from_secs(2)),
    };
    let count = |changed: bool| {
        let mut reads = [Vec::new(), Vec::new()];
        for (i, (positions, original)) in pairs.iter().enumerate() {
            let compare = if changed && i == at { rule } else { *original };
            let sides = typed_join::Read::sides(compare).ok()?;
            for side in 0..2 {
                reads[side].push((positions[side], sides[side]));
            }
        }
        // Compare records diagnostic counts as it reads each key. Only the
        // key and its paired row positions matter for this check.
        let mut counts = vec![
            KeyCells {
                column: String::new(),
                compare: CellCompare::Text { ignore_case: false },
                empty: 0,
                unfit: 0,
            };
            pairs.len()
        ];
        search
            .count(|side, row| typed_join::key(&tables[side].rows[row], &reads[side], &mut counts))
            .ok()
    };
    let after = count(true)?;
    if after.duplicates != [0, 0] {
        return None;
    }
    let before = count(false)?;
    if after.matches.len() <= before.matches.len() {
        return None;
    }
    let mut matched = HashSet::with_capacity(after.matches.len());
    for &pair in &after.matches {
        search.check().ok()?;
        matched.insert(pair);
    }
    for pair in &before.matches {
        search.check().ok()?;
        if !matched.contains(pair) {
            return None;
        }
    }
    search.check().ok()?;
    Some((before.matches.len(), after.matches.len()))
}

pub use rule_gain as text_rule_gain;

/// Reuse only complete text from a finished run's retained prefix. A clipped
/// cell or heading could turn two distinct keys into the same text.
pub fn retained_sample(rows: &crate::runtime_v1::StepRows) -> Option<DataTable> {
    let width = rows.columns.len();
    if rows.columns.iter().any(|c| c.cut)
        || rows
            .rows
            .iter()
            .any(|r| r.len() != width || r.iter().any(|c| c.cut))
    {
        return None;
    }
    Some(DataTable {
        columns: rows.columns.iter().map(|c| c.text.clone()).collect(),
        kinds: vec![Scalar::Text; width],
        rows: rows
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| crate::csv::Row {
                line: i + 1,
                cells: row.iter().map(|c| c.text.clone()).collect(),
            })
            .collect(),
    })
}
