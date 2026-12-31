//! Read-only suggestions for Compare. Positions and row examples are zero-based
//! and refer only to the supplied snapshots. Never persist them as identities.
use super::{
    typed::Reader,
    typed_join::{self, text_key, text_part},
    DataTable,
};
use crate::runtime_v1::{DuplicateKeyRows, KeyCells};
use lensweft_editor::workflow::{
    typed_join::{JoinCompare, MAX_COMPARE_VALUES, MAX_JOIN_PAIRS},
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
const MAX_RULE_ROWS: usize = 100_000;
const RULE_TIME: Duration = Duration::from_secs(2);
const EXACT: JoinCompare = JoinCompare::Text {
    ignore_case: false,
    ignore_spaces: false,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

/// Left and right column positions.
pub type Pair = [usize; 2];

/// Prefer exact captions, then unique captions after removing punctuation and
/// case. Keep ambiguous names reserved so evidence cannot pair them elsewhere.
pub struct ColumnMatches {
    right: Vec<Option<usize>>,
    reserved: [Vec<bool>; 2],
}

impl ColumnMatches {
    pub fn new(columns: [&[&str]; 2]) -> Self {
        fn unique<'a>(
            names: impl Iterator<Item = (usize, &'a str)>,
        ) -> HashMap<&'a str, Option<usize>> {
            let mut index = HashMap::new();
            for (at, name) in names {
                index
                    .entry(name)
                    .and_modify(|at| *at = None)
                    .or_insert(Some(at));
            }
            index
        }

        let normalized = columns.map(|names| {
            names
                .iter()
                .map(|name| {
                    name.chars()
                        .filter(|c| c.is_alphanumeric())
                        .flat_map(char::to_lowercase)
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        });
        let exact = columns.map(|names| unique(names.iter().copied().enumerate()));
        let norm = normalized
            .each_ref()
            .map(|names| names.iter().map(String::as_str).collect::<HashSet<_>>());
        let reserved = [0, 1].map(|side| {
            columns[side]
                .iter()
                .zip(&normalized[side])
                .map(|(&name, key)| {
                    exact[1 - side].contains_key(name)
                        || (!key.is_empty() && norm[1 - side].contains(key.as_str()))
                })
                .collect()
        });

        let mut right = vec![None; columns[0].len()];
        let mut taken = vec![false; columns[1].len()];
        for (name, &left) in &exact[0] {
            if let (Some(l), Some(Some(r))) = (left, exact[1].get(name).copied()) {
                right[l] = Some(r);
                taken[r] = true;
            }
        }
        let remaining = |side: usize| {
            let right = &right;
            let taken = &taken;
            normalized[side]
                .iter()
                .enumerate()
                .filter_map(move |(at, name)| {
                    let free = if side == 0 {
                        right[at].is_none()
                    } else {
                        !taken[at]
                    };
                    (free && !name.is_empty()).then_some((at, name.as_str()))
                })
        };
        let left = unique(remaining(0));
        let other = unique(remaining(1));
        for (name, l) in left {
            if let (Some(l), Some(Some(r))) = (l, other.get(name).copied()) {
                right[l] = Some(r);
            }
        }
        Self { right, reserved }
    }

    pub fn named_pairs(&self) -> impl Iterator<Item = Pair> + '_ {
        self.right
            .iter()
            .enumerate()
            .filter_map(|(left, &right)| Some([left, right?]))
    }

    pub fn allows_rename(&self, [l, r]: Pair) -> bool {
        !self.reserved[0][l] && !self.reserved[1][r]
    }

    fn is_named(&self, [l, r]: Pair) -> bool {
        self.right[l] == Some(r)
    }
}

struct Evidence {
    pair: Pair,
    shared: usize,
    named: bool,
    populated: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Suggestions {
    pub rows_checked: [usize; 2],
    pub columns_checked: [usize; 2],
    pub keys: Vec<Candidate>,
    /// Independent changes to the first candidate. Gains can overlap.
    pub hints: Vec<Hint>,
    /// Disjoint non-key pairs. Non-text comparisons require all their cells.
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
}

impl Reason {
    pub const TEXT_RULES: [Self; 4] = [Self::Case, Self::Spaces, Self::Unicode, Self::LeadingZeros];

    pub fn add_to(self, rule: JoinCompare) -> Option<JoinCompare> {
        let JoinCompare::Text {
            mut ignore_case,
            mut ignore_spaces,
            mut normalize_nfc,
            mut ignore_leading_zeros,
        } = rule
        else {
            return None;
        };
        let enabled = match self {
            Self::Case => &mut ignore_case,
            Self::Spaces => &mut ignore_spaces,
            Self::Unicode => &mut normalize_nfc,
            Self::LeadingZeros => &mut ignore_leading_zeros,
        };
        if *enabled {
            return None;
        }
        *enabled = true;
        Some(JoinCompare::Text {
            ignore_case,
            ignore_spaces,
            normalize_nfc,
            ignore_leading_zeros,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCollision {
    pub side: usize,
    pub rows: [usize; 2],
}

impl KeyCollision {
    /// Display evidence from the same tables passed to `rule_effect`.
    pub fn duplicate_rows(self, tables: [&DataTable; 2], columns: Pair) -> DuplicateKeyRows {
        let rows = self.rows.map(|at| &tables[self.side].rows[at]);
        let cells = rows.map(|row| row.cells[columns[self.side]].as_str());
        DuplicateKeyRows {
            right: self.side == 1,
            lines: rows.map(|row| row.end_line()),
            keys: typed_join::compare::duplicate_spellings(cells).map(|cell| vec![cell]),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RuleEffect {
    Gain { before: usize, after: usize },
    Collision(KeyCollision),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Hint {
    pub columns: Pair,
    pub reason: Reason,
    pub compare: JoinCompare,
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
    fn shortlist(&self, names: &ColumnMatches) -> Result<Vec<Evidence>, Cancelled> {
        let mut probes = HashMap::new();
        let mut present = [[false; WIDTH]; 2];
        for row in &self.tables[0].rows[..self.rows[0]] {
            self.check()?;
            for (j, cell) in row.cells.iter().take(self.widths[0]).enumerate() {
                present[0][j] |= !cell.is_empty();
            }
            if present[0][..self.widths[0]].iter().all(|&found| found) {
                break;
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
                present[1][j] |= !cell.is_empty();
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
        let mut left = std::array::from_fn::<_, WIDTH, _>(|_| None);
        let mut right = std::array::from_fn::<_, WIDTH, _>(|_| None);
        let mut pairs = Vec::new();
        for (l, row) in hits.iter().take(self.widths[0]).enumerate() {
            self.check()?;
            for (r, &score) in row.iter().take(self.widths[1]).enumerate() {
                let pair = [l, r];
                let named = names.is_named(pair);
                let populated = present[0][l] && present[1][r];
                if named || (populated && names.allows_rename(pair)) {
                    let shared = if score > 0 {
                        score + SAMPLE
                    } else {
                        // A normalized sample only matters when there were no
                        // exact hits and this pair is eligible for the shortlist.
                        if left[l].is_none() {
                            left[l] = Some(self.sketch(0, l)?);
                        }
                        if right[r].is_none() {
                            right[r] = Some(self.sketch(1, r)?);
                        }
                        left[l]
                            .as_ref()
                            .unwrap()
                            .intersection(right[r].as_ref().unwrap())
                            .count()
                    };
                    pairs.push(Evidence {
                        pair,
                        shared,
                        named,
                        populated,
                    });
                }
            }
        }
        pairs.sort_by_key(|one| Reverse((one.shared, one.named)));
        Ok(pairs)
    }

    // One group per key, never a cross product. Keep the first positions
    // for examples only when both sides are unique.
    fn count<K: Eq + Hash>(
        &self,
        collision: impl Fn(usize, usize, usize) -> bool,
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
                if counts[side] == 1 {
                    positions[side] = i as u32;
                } else if out.collision.is_none() && collision(side, positions[side] as usize, i) {
                    out.collision = Some(KeyCollision {
                        side,
                        rows: [positions[side] as usize, i],
                    });
                }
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

    /// Read the keys with the reader of Compare itself.
    fn read(
        &self,
        pairs: &[(Pair, JoinCompare)],
        collision: impl Fn(usize, usize, usize) -> bool,
    ) -> Result<Counts, Cancelled> {
        let mut reads = [Vec::new(), Vec::new()];
        for (positions, compare) in pairs {
            let sides = typed_join::Read::sides(*compare).map_err(|_| Cancelled)?;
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
        self.count(collision, |side, row| {
            typed_join::key(&self.tables[side].rows[row], &reads[side], &mut counts)
        })
    }

    fn exact(&self, columns: &[Pair]) -> Result<Counts, Cancelled> {
        self.count(
            |_, _, _| false,
            |s, i| {
                let first = self.cell(s, i, columns[0][s]);
                let second = columns.get(1).map(|p| self.cell(s, i, p[s]));
                (!first.is_empty() && second != Some("")).then_some((first, second))
            },
        )
    }

    fn keys(
        &self,
        pairs: &[Evidence],
        names: &ColumnMatches,
        mut exact_first: impl FnMut(&Candidate),
    ) -> Result<Vec<Candidate>, Cancelled> {
        let mut keys = Vec::new();
        for &Evidence {
            pair, populated, ..
        } in pairs
        {
            if !populated
                || pair
                    .iter()
                    .enumerate()
                    .any(|(s, &c)| self.tables[s].kinds[c] != Scalar::Text)
            {
                continue;
            }
            let key = self.exact(&[pair])?.candidate(vec![pair]);
            // The score cannot be improved by any later single or composite key.
            if key.matched > 0
                && key.matched == self.rows[0].min(self.rows[1])
                && key.duplicates == [0, 0]
            {
                exact_first(&key);
            }
            keys.push(key);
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
        // An amount and a date can meet a few rows more than the number of the
        // order does. One column that finds most rows is still the better name.
        let most = self.rows[0].min(self.rows[1]).div_ceil(2);
        keys.sort_by_cached_key(|k| {
            Reverse((
                k.matched > 0,
                k.duplicates == [0, 0],
                k.columns.len() == 1 && k.matched >= most,
                k.matched,
                Reverse(k.columns.len()),
                // Stable sort preserves the shortlist's value evidence
                // before the name tie-breaker for single columns.
                k.columns.len() > 1 && k.columns.iter().all(|&p| names.is_named(p)),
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
    collision: Option<KeyCollision>,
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
    fn values(
        &self,
        pairs: &[Evidence],
        key: &[Pair],
        names: &ColumnMatches,
    ) -> Vec<(Pair, JoinCompare)> {
        let rows = self.tables.map(|t| t.rows.len());
        let verify = rows.iter().all(|&n| n <= MAX_RULE_ROWS).then(|| Self {
            tables: self.tables,
            cancel: self.cancel,
            widths: self.widths,
            rows,
            deadline: Some(Instant::now() + RULE_TIME),
        });
        let renamed = pairs
            .iter()
            .filter(|one| !one.named && one.shared != 0)
            .map(|one| one.pair);
        let mut used = key.to_vec();
        let mut values = Vec::new();
        for p in names.named_pairs().chain(renamed) {
            if used.iter().any(|k| k[0] == p[0] || k[1] == p[1]) {
                continue;
            }
            let compare = verify.as_ref().map_or(EXACT, |search| search.value_rule(p));
            used.push(p);
            values.push((p, compare));
            if values.len() == MAX_COMPARE_VALUES {
                break;
            }
        }
        values
    }

    fn value_rule(&self, pair: Pair) -> JoinCompare {
        #[cfg(test)]
        tests::VALUE_RULE_STARTED.set(true);
        let number = |side: usize| {
            self.value_format(side, pair[side], numbers(), |format, cell| {
                let digits = cell.strip_prefix('-').unwrap_or(cell);
                if matches!(digits.as_bytes(), [b'0', next, ..] if next.is_ascii_digit()) {
                    return None;
                }
                // The reader already rejects plus signs and whitespace.
                ExactNumber::parse(format, cell)
            })
        };
        if let (Some(left), Some(right)) = (number(0), number(1)) {
            return JoinCompare::Number { left, right };
        }
        let formats =
            dates().map(|format| (format, Reader::new(CellCompare::Date(format)).unwrap()));
        let date = |side: usize| {
            self.value_format(side, pair[side], formats, |(_, read), cell| {
                let Reader::Date(pattern) = read else {
                    unreachable!()
                };
                Reader::day(pattern, cell)
            })
            .map(|(format, _)| format)
        };
        if let (Some(left), Some(right)) = (date(0), date(1)) {
            return JoinCompare::Date { left, right };
        }
        EXACT
    }

    /// Every nonblank cell must fit. If multiple complete readings survive,
    /// they must agree on every cell (e.g. 1,234 must not stand for two values).
    fn value_format<F: Copy, T: Eq, const N: usize>(
        &self,
        side: usize,
        column: usize,
        formats: [F; N],
        parse: impl Fn(F, &'a str) -> Option<T>,
    ) -> Option<F> {
        let mut fits = [true; N];
        let mut different = [[false; N]; N];
        let mut populated = false;
        for row in 0..self.rows[side] {
            self.check().ok()?;
            let cell = self.cell(side, row, column);
            if cell.is_empty() {
                continue;
            }
            populated = true;
            let parsed = std::array::from_fn::<_, N, _>(|at| {
                fits[at].then(|| parse(formats[at], cell)).flatten()
            });
            for (i, one) in parsed.iter().enumerate() {
                fits[i] = one.is_some();
                if let Some(one) = one {
                    for (j, other) in parsed.iter().enumerate().skip(i + 1) {
                        different[i][j] |= other.as_ref().is_some_and(|other| one != other);
                    }
                }
            }
            if !fits.contains(&true) {
                return None;
            }
        }
        self.check().ok()?;
        let first = fits.iter().position(|&fits| fits)?;
        (populated
            && !fits
                .iter()
                .enumerate()
                .any(|(at, &fits)| fits && different[first][at]))
        .then_some(formats[first])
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
                hints.push(Hint {
                    columns: p,
                    reason,
                    compare,
                    added: gain,
                    lost,
                    duplicates: counts.duplicates,
                    examples: added,
                });
            };
            // Skip transformations that cannot change any checked key.
            let mut case = false;
            let mut spaces = false;
            let mut unicode = false;
            let mut zeros = false;
            for (side, &col) in p.iter().enumerate() {
                for i in 0..self.rows[side] {
                    self.check()?;
                    let t = self.cell(side, i, col);
                    unicode |= !t.is_ascii();
                    case |= t.bytes().any(|b| b.is_ascii_uppercase());
                    spaces |= t.bytes().any(|b| b.is_ascii_whitespace());
                    zeros |= t.len() > 1 && t.starts_with('0');
                }
            }
            for reason in Reason::TEXT_RULES {
                match reason {
                    Reason::Case if !case && !unicode => continue,
                    Reason::Spaces if !spaces && !unicode => continue,
                    Reason::Unicode if !unicode => continue,
                    Reason::LeadingZeros if !zeros => continue,
                    _ => {}
                }
                let compare = reason.add_to(EXACT).unwrap();
                let counts = self.count(
                    |_, _, _| false,
                    |s, i| {
                        let part = text_key(self.cell(s, i, p[s]), compare);
                        (!part.is_empty()).then_some((part, rest(s, i)?))
                    },
                )?;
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
                record(reason, compare, counts);
            }
        }
        Ok(hints)
    }
}

/// Search the first 16 columns and 40,000 rows per side for keys and renamed
/// columns. Named value pairs can come from any column. Typed value rules
/// require a bounded check of all rows, and sampling only prunes candidates.
pub fn suggest(
    left: &DataTable,
    right: &DataTable,
    cancel: &AtomicBool,
) -> Result<Suggestions, Cancelled> {
    suggest_with([left, right], None, cancel)
}

/// When editing an existing comparison, search for unused value pairs using
/// its live key and values. Key discovery remains independent of those edits.
pub fn suggest_with(
    tables: [&DataTable; 2],
    used: Option<&[Pair]>,
    cancel: &AtomicBool,
) -> Result<Suggestions, Cancelled> {
    suggest_with_first(tables, used, cancel, |_, _| {})
}

/// Deliver the exact-text candidates as soon as they are counted, before text
/// rule hints and the full-table Number/Date checks for value pairs.
pub fn suggest_with_first(
    tables: [&DataTable; 2],
    used: Option<&[Pair]>,
    cancel: &AtomicBool,
    first: impl FnOnce([usize; 2], Option<&Candidate>),
) -> Result<Suggestions, Cancelled> {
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
    let columns = tables.map(|table| table.columns.iter().map(String::as_str).collect::<Vec<_>>());
    let names = ColumnMatches::new(columns.each_ref().map(Vec::as_slice));
    let pairs = search.shortlist(&names)?;
    let mut first = Some(first);
    let keys = search.keys(&pairs, &names, |key| {
        if let Some(first) = first.take() {
            first(rows, Some(key));
        }
    })?;
    search.check()?;
    if let Some(first) = first {
        first(rows, keys.first());
    }
    let mut hints = Vec::new();
    if let Some(best) = keys.first() {
        hints = search.hints(best)?;
    }
    let values = used
        .or_else(|| keys.first().map(|best| best.columns.as_slice()))
        .map_or_else(Vec::new, |used| search.values(&pairs, used, &names));
    search.check()?;
    Ok(Suggestions {
        rows_checked: rows,
        columns_checked: widths,
        keys,
        hints,
        values,
    })
}

/// Two rows with one key, or one row without a partner, by their places.
pub type Partners = [Option<u32>; 2];

/// Which rows find each other, read as Compare reads them.
pub struct Matched {
    /// First the rows of the first table in their order, then those that only
    /// the second one has. Empty when a key occurs twice: Compare refuses that.
    pub partners: Vec<Partners>,
    pub matched: usize,
    /// How many rows of each table were looked at.
    pub rows: [usize; 2],
    /// How many keys occur more than once in each table.
    pub duplicates: [usize; 2],
}

/// Where each row finds its partner under these rules. A long table is looked
/// at only as far as a suggestion does.
pub fn partners(
    tables: [&DataTable; 2],
    pairs: &[(Pair, JoinCompare)],
    cancel: &AtomicBool,
) -> Option<Matched> {
    let widths = tables.map(|t| t.columns.len());
    if pairs.is_empty()
        || pairs.len() > MAX_JOIN_PAIRS
        || pairs.iter().any(|(p, _)| (0..2).any(|s| p[s] >= widths[s]))
    {
        return None;
    }
    let all = tables.map(|t| t.rows.len());
    let whole = all.iter().all(|&n| n <= MAX_RULE_ROWS);
    let rows = if whole { all } else { all.map(|n| n.min(ROWS)) };
    let search = Search {
        tables,
        rows,
        widths,
        cancel,
        deadline: Some(Instant::now() + RULE_TIME),
    };
    let counts = search.read(pairs, |_, _, _| false).ok()?;
    if counts.duplicates != [0, 0] {
        return Some(Matched {
            partners: Vec::new(),
            matched: counts.matches.len(),
            rows,
            duplicates: counts.duplicates,
        });
    }
    let mut partner = vec![None; rows[0]];
    let mut taken = vec![false; rows[1]];
    for &[first, second] in &counts.matches {
        partner[first] = u32::try_from(second).ok();
        taken[second] = true;
    }
    let place = |row: usize| u32::try_from(row).ok();
    let first = { partner.into_iter().enumerate() }.map(|(row, partner)| [place(row), partner]);
    let alone = { taken.into_iter().enumerate() }
        .filter(|(_, taken)| !taken)
        .map(|(row, _)| [None, place(row)]);
    Some(Matched {
        partners: first.chain(alone).collect(),
        matched: counts.matches.len(),
        rows,
        duplicates: [0, 0],
    })
}

/// Check a proposed rule against the same readers used by Compare. A gain
/// requires more matches, no lost pairs, and no duplicate keys.
pub fn rule_gain(
    tables: [&DataTable; 2],
    pairs: &[(Pair, JoinCompare)],
    at: usize,
    rule: JoinCompare,
    cancel: &AtomicBool,
) -> Option<(usize, usize)> {
    match check_rule_change(tables, pairs, at, rule, false, cancel)? {
        RuleEffect::Gain { before, after } => Some((before, after)),
        RuleEffect::Collision(_) => None,
    }
}

pub use rule_gain as text_rule_gain;

/// Evaluate one additive text rule for authoring, retaining a collision
/// example when removing leading zeros would merge distinct original keys.
pub fn rule_effect(
    tables: [&DataTable; 2],
    pairs: &[(Pair, JoinCompare)],
    at: usize,
    reason: Reason,
    cancel: &AtomicBool,
) -> Option<RuleEffect> {
    let (_, original) = *pairs.get(at)?;
    check_rule_change(
        tables,
        pairs,
        at,
        reason.add_to(original)?,
        reason == Reason::LeadingZeros,
        cancel,
    )
}

fn check_rule_change(
    tables: [&DataTable; 2],
    pairs: &[(Pair, JoinCompare)],
    at: usize,
    rule: JoinCompare,
    leading_zeros: bool,
    cancel: &AtomicBool,
) -> Option<RuleEffect> {
    let (positions, original) = *pairs.get(at)?;
    let rows = tables.map(|t| t.rows.len());
    let widths = tables.map(|t| t.columns.len());
    if pairs.len() > MAX_JOIN_PAIRS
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
        deadline: Some(Instant::now() + RULE_TIME),
    };
    if leading_zeros {
        let trim = matches!(
            original,
            JoinCompare::Text {
                ignore_spaces: true,
                ..
            }
        );
        let mut padded = false;
        for side in 0..2 {
            for row in 0..rows[side] {
                search.check().ok()?;
                let cell = search.cell(side, row, positions[side]);
                let cell = if trim { cell.trim() } else { cell };
                padded |= matches!(cell.as_bytes(), [b'0', next, ..] if next.is_ascii_digit());
                if padded {
                    break;
                }
            }
            if padded {
                break;
            }
        }
        if !padded {
            return None;
        }
    }
    let count = |changed: bool| {
        let mut pairs = pairs.to_vec();
        if changed {
            pairs[at].1 = rule;
        }
        search
            .read(&pairs, |side, first, second| {
                if !changed || !leading_zeros {
                    return false;
                }
                let [a, b] = [first, second].map(|row| search.cell(side, row, positions[side]));
                text_key(a, original) != text_key(b, original)
            })
            .ok()
    };
    let after = count(true)?;
    if after.duplicates != [0, 0] {
        return after.collision.map(RuleEffect::Collision);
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
    Some(RuleEffect::Gain {
        before: before.matches.len(),
        after: after.matches.len(),
    })
}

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
