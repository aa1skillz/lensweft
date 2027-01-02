//! Compare a single pair side by side, or stack each pair in a multi-field
//! comparison. Which values differ comes from the engine alone. Here
//! only the letters that make the difference are looked for, and only for the
//! rows on screen.
use super::{
    results_compare::{CompareRow, ResultsCompare, RowState},
    results_weave::{self, Weave},
    *,
};
use crate::ui::{
    KIT_SURFACE,
    parts::{Button, Density, Parts},
    rows::number_columns,
};
use gpui::{
    Animation, AnimationExt as _, ElementId, HighlightStyle, Hsla, StyledText, TextRun,
    UnderlineStyle, WindowTextSystem,
};
use gpui_component::{
    ActiveTheme, Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_editor::workflow::typed_join::JoinCompare;
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{RunReport, Value},
};
use std::{borrow::Cow, cell::Cell, ops::Range, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

/// Two lines of text.
const PAIR: f32 = 44.;
const HEAD: f32 = 34.;
/// The sign of a row, and the names of the two lines in the head over it.
const SIGN: f32 = 20.;
const NARROWEST: f32 = 80.;
const WIDEST: f32 = 260.;
/// The names of the two tables, on the edges of the band.
const NAMES: f32 = 72.;
/// How long the cloth is made in front of the user after a run.
const MADE: std::time::Duration = std::time::Duration::from_millis(420);
/// The rows that say how wide a column has to be.
const MEASURED: usize = 40;
/// More of one cell is not looked at.
const LOOKED_AT: usize = 4_000;
const LETTER: f32 = 7.5;
/// The words that there is no difference.
const NONE: f32 = 26.;
/// The chosen row stands large beside the table where this much is free.
const CHOSEN: f32 = 280.;
const CHOSEN_WIDEST: f32 = 480.;
/// The space beside the chosen row, and the names of the tables in front of
/// its values.
const CHOSEN_LEFT: f32 = 40.;
const CHOSEN_RIGHT: f32 = 16.;
const CHOSEN_NAME: f32 = 84.;
/// How many lines a large value has.
const CHOSEN_LINES: usize = 3;
/// A value with more letters than this in front of its difference is cut
/// without a look at its width.
const CHOSEN_LONGEST: usize = 400;
/// What stays in front of a difference that is far inside a long text.
const BEFORE: usize = 8;

fn row_height(pairs: usize) -> f32 {
    if pairs == 1 { 32. } else { PAIR }
}

/// The filters, the table and the room around them.
pub(super) fn height_of(rows: usize, pairs: usize) -> f32 {
    match rows {
        0 => 42. + NONE + 14.,
        rows => 42. + HEAD + rows as f32 * row_height(pairs) + 14.,
    }
}

const EMPTY: Msg = Msg::Source("empty", "trống");

const ONLY_IN: Msg = Msg::Source("Only in", "Chỉ có ở");

fn only_in(locale: Locale, table: &str) -> String {
    format!("{} {table}", locale.label(ONLY_IN))
}

/// The beginning of a very long text, in whole characters as people see them.
fn looked_at(text: &str) -> &str {
    let Some((end, _)) = text.char_indices().nth(LOOKED_AT) else {
        return text;
    };
    let ends = { text.grapheme_indices(true) }.map(|(at, one)| at + one.len());
    match ends.take_while(|to| *to <= end).last() {
        Some(end) => &text[..end],
        // One character of thousands of signs is no character that is read.
        None => &text[..end],
    }
}

/// One line, with no sign that could turn it around. A text that goes on says so.
fn clean(text: &str) -> String {
    let looked = looked_at(text);
    let shown = looked.chars().map(|c| match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => ' ',
        c => c,
    });
    let more = (looked.len() < text.len()).then_some('…');
    shown.chain(more).collect()
}

/// What stands for a character that leaves no ink: a sign, or its short name.
fn sign_of(hidden: char) -> Option<Cow<'static, str>> {
    let sign = match hidden {
        ' ' => "·",
        '\t' => "→",
        '\n' => "↵",
        '\r' => "CR",
        '\u{a0}' => "NBSP",
        '\u{ad}' => "SHY",
        '\u{200b}' => "ZWSP",
        '\u{200c}' => "ZWNJ",
        '\u{200d}' => "ZWJ",
        '\u{200e}' => "LRM",
        '\u{200f}' => "RLM",
        '\u{202a}' => "LRE",
        '\u{202b}' => "RLE",
        '\u{202c}' => "PDF",
        '\u{202d}' => "LRO",
        '\u{202e}' => "RLO",
        '\u{202f}' => "NNBSP",
        '\u{2060}' => "WJ",
        '\u{2066}' => "LRI",
        '\u{2067}' => "RLI",
        '\u{2068}' => "FSI",
        '\u{2069}' => "PDI",
        '\u{feff}' => "BOM",
        c if c.is_whitespace() || c.is_control() => {
            return Some(format!("U+{:04X}", c as u32).into());
        }
        _ => return None,
    };
    Some(sign.into())
}

/// The same for a screen reader.
fn spoken_sign(hidden: char, locale: Locale) -> Cow<'static, str> {
    let words = match hidden {
        ' ' => Msg::Source("space", "dấu cách"),
        '\t' => Msg::Source("tab", "tab"),
        '\n' => Msg::Source("line break", "xuống dòng"),
        '\u{a0}' => Msg::Source("no-break space", "dấu cách không ngắt"),
        '\u{200e}' => Msg::Source("left-to-right mark", "dấu trái sang phải"),
        '\u{200f}' => Msg::Source("right-to-left mark", "dấu phải sang trái"),
        _ => return sign_of(hidden).unwrap_or_default(),
    };
    locale.label(words).into()
}

/// Whole characters as people see them: a blank with an accent has ink. What
/// leaves none at the end of a letter, such as ZWJ, is one for itself.
fn whole_characters(text: &str) -> Vec<&str> {
    let mut whole = Vec::new();
    for one in text.graphemes(true) {
        let inked = one.trim_end_matches(|c| sign_of(c).is_some());
        whole.extend(Some(inked).filter(|inked| !inked.is_empty()));
        whole.extend(one[inked.len()..].split_inclusive(|_: char| true));
    }
    whole
}

/// The characters without ink with which each of the two begins to differ. A
/// side whose first one can be seen has none, and neither has the pair when
/// both can be.
fn hidden(first: &str, second: &str) -> Option<[Range<usize>; 2]> {
    let both = [first, second].map(whole_characters);
    let [a, b] = &both;
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let rest = { a[same..].iter().rev() }.zip(b[same..].iter().rev());
    let back = rest.take_while(|(a, b)| a == b).count();
    let start = a[..same].iter().map(|one| one.len()).sum::<usize>();
    let signs = both.map(|whole| {
        let differs = whole[same..whole.len() - back].iter();
        let signs = differs.take_while(|one| one.chars().all(|c| sign_of(c).is_some()));
        start..start + signs.map(|one| one.len()).sum::<usize>()
    });
    signs.iter().any(|signs| !signs.is_empty()).then_some(signs)
}

/// A text as it is shown, and in it the signs for characters without ink.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    text: String,
    signs: Range<usize>,
    /// Those characters.
    hidden: String,
}

impl Shown {
    fn new(text: &str, hidden: Option<Range<usize>>) -> Self {
        let Some(hidden) = hidden else {
            return Self {
                text: clean(text),
                signs: 0..0,
                hidden: String::new(),
            };
        };
        let mut shown = clean(&text[..hidden.start]);
        let start = shown.len();
        shown.extend(text[hidden.clone()].chars().filter_map(sign_of));
        let signs = start..shown.len();
        shown.push_str(&clean(&text[hidden.end..]));
        Self {
            text: shown,
            signs,
            hidden: text[hidden].to_owned(),
        }
    }
}

/// Two values that are compared, from shortly before the place where they part
/// when that is far inside a long text. `differ`: the engine says that they do,
/// so what cannot be seen gets a sign.
fn shown_pair(first: &str, second: &str, differ: bool) -> [Shown; 2] {
    let show = |both: [&str; 2]| {
        let [a, b] = both.map(looked_at);
        let signs = if differ { hidden(a, b) } else { None };
        let [one, two] = match signs {
            Some([one, two]) => [Some(one), Some(two)],
            None => [None, None],
        };
        [Shown::new(both[0], one), Shown::new(both[1], two)]
    };
    let both = [first, second];
    if both.iter().all(|text| looked_at(text).len() == text.len()) {
        return show(both);
    }
    // Whole blocks first: a cell can hold megabytes.
    let blocks = first
        .as_bytes()
        .chunks(4096)
        .zip(second.as_bytes().chunks(4096));
    let same = 4096 * blocks.take_while(|(a, b)| a == b).count();
    let rest = { first.bytes().skip(same) }.zip(second.bytes().skip(same));
    let same = first.len().min(same) + rest.take_while(|(a, b)| a == b).count();
    if same < LOOKED_AT / 2 {
        return show(both);
    }
    // Back to a whole sign, and then over whole characters.
    let same = (0..=same).rev().find(|at| first.is_char_boundary(*at));
    let before = &first[..same.unwrap_or(0)];
    let start = before.grapheme_indices(true).rev().nth(2 * BEFORE);
    match start.map_or(0, |(at, _)| at) {
        0 => show(both),
        start => show(both.map(|text| &text[start..])).map(|mut shown| {
            shown.text.insert(0, '…');
            let more = '…'.len_utf8();
            shown.signs = shown.signs.start + more..shown.signs.end + more;
            shown
        }),
    }
}

/// The part of each text that makes the two differ, in whole characters as
/// people see them. Where most of it differs, the whole value is marked:
/// single letters that happen to agree would only be noise.
fn marks(first: &str, second: &str) -> [Range<usize>; 2] {
    let whole = [0..first.len(), 0..second.len()];
    let a: Vec<_> = first.graphemes(true).collect();
    let b: Vec<_> = second.graphemes(true).collect();
    let least = a.len().min(b.len());
    let front = (0..least).take_while(|&at| a[at] == b[at]).count();
    let back = (1..=least - front)
        .take_while(|&at| a[a.len() - at] == b[b.len() - at])
        .count();
    let differ = a.len().max(b.len()) - front - back;
    if differ == 0 || differ * 2 > a.len().max(b.len()) {
        return whole;
    }
    let bytes = |parts: &[&str]| parts.iter().map(|part| part.len()).sum::<usize>();
    let start = bytes(&a[..front]);
    let end = bytes(&a[a.len() - back..]);
    [start..first.len() - end, start..second.len() - end]
}

/// Whether this part of a text is in sight where it is drawn.
type InSight<'a> = &'a dyn Fn(&str, &Range<usize>) -> bool;

/// Brings a difference that is far inside a text into sight.
fn reveal(text: &str, mark: Range<usize>, in_sight: InSight) -> (String, Range<usize>) {
    let before: Vec<_> = text[..mark.start].graphemes(true).collect();
    if before.len() <= BEFORE || in_sight(text, &mark) {
        return (text.to_owned(), mark);
    }
    let kept = before[before.len() - BEFORE..].concat();
    let cut = mark.start - kept.len();
    let start = "…".len() + kept.len();
    (format!("…{}", &text[cut..]), start..start + mark.len())
}

/// Whether the end of `mark` is on one of the first lines of a large value, as
/// it is drawn at this width.
fn on_the_first_lines(text: &str, mark: &Range<usize>, width: f32, cx: &App) -> bool {
    text[..mark.end].graphemes(true).count() <= CHOSEN_LONGEST
        && large_line(text, mark, width, cx).is_some_and(|line| line < CHOSEN_LINES)
}

/// On which line of a large value `mark` ends, from the first one, which is 0.
fn large_line(text: &str, mark: &Range<usize>, width: f32, cx: &App) -> Option<usize> {
    let run = |len: usize, weight| TextRun {
        len,
        font: gpui::Font {
            weight,
            ..crate::style::interface_font()
        },
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs = [
        run(mark.start, FontWeight::NORMAL),
        run(mark.len(), FontWeight::SEMIBOLD),
        run(text.len() - mark.end, FontWeight::NORMAL),
    ];
    let shaped = WindowTextSystem::new(cx.text_system().clone()).shape_text(
        text.to_owned().into(),
        px(metrics::BODY),
        &runs,
        Some(px(width)),
        None,
    );
    // Each line of the text can take more than one line here.
    let (mut start, mut above) = (0, 0);
    for line in shaped.iter().flatten() {
        if mark.end <= start + line.len() {
            let at = line.position_for_index(mark.end - start, px(1.))?;
            return Some(above + f32::from(at.y) as usize);
        }
        start += line.len() + 1;
        above += line.wrap_boundaries().len() + 1;
    }
    None
}

#[derive(Clone)]
struct Pair {
    typed: bool,
    /// Its bit in what the engine said of a row.
    at: usize,
    first: usize,
    second: usize,
    name: SharedString,
    /// How many rows differ here.
    differ: usize,
    /// It is read from its end.
    number: bool,
    /// Its thousands are set apart, for the eye only.
    apart: Apart,
}

/// How the thousands of a column are set apart.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Apart {
    No,
    /// The step reads numbers here, so they are written like all numbers.
    Written,
    /// They only look like numbers. A gap adds no sign that the file has not.
    Gap,
}

/// Long whole numbers, with a thin space at each thousand. A code such as 0001
/// and a year stay as they are.
fn gaps(text: String) -> String {
    let digits = text.strip_prefix('-').unwrap_or(&text);
    let plain = digits.bytes().all(|digit| digit.is_ascii_digit());
    if digits.len() < 5 || digits.starts_with('0') || !plain {
        return text;
    }
    let start = text.len() - digits.len();
    let mut out = text[..start].to_owned();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(digit);
    }
    out
}

/// What the engine said about the rows, without a copy of any cell.
#[derive(Clone)]
struct Facts {
    step: Id,
    tables: [SharedString; 2],
    keys: Vec<(usize, SharedString)>,
    pairs: Vec<Pair>,
    rows: Vec<CompareRow>,
    /// Which one of its kind each row is, from 1.
    nth: Vec<u32>,
    /// Different, only first, only second, same.
    counts: [usize; 4],
    /// Equal rows are a number only: the step left them out.
    left_out: bool,
}

const STATES: [RowState; 4] = [
    RowState::Different,
    RowState::OnlyFirst,
    RowState::OnlySecond,
    RowState::Same,
];

impl Facts {
    fn new(compare: &ResultsCompare, table: &DataTable, locale: Locale) -> Self {
        let name = |at: usize| {
            let column = table.columns().nth(at);
            column.map_or_else(SharedString::default, |column| clean(column.name).into())
        };
        let cells = || table.rows().iter().map(|row| row.cells());
        let looks = number_columns(table.columns().len(), cells());
        // "1250.5" beside "2.634.817" would be read wrongly, so a column with
        // such a value keeps all of them as they are.
        let sign = match locale {
            Locale::En => ',',
            Locale::Vi => '.',
        };
        let pairs = compare.pairs.iter().enumerate().map(|(at, pair)| {
            let typed = matches!(pair.compare, JoinCompare::Number { .. });
            let columns = [pair.first, pair.second];
            Pair {
                typed,
                at,
                first: pair.first,
                second: pair.second,
                name: clean(&pair.name).into(),
                differ: compare.differing_rows(at).unwrap_or_default(),
                number: typed || columns.iter().all(|at| looks[*at]),
                apart: match typed {
                    true if !cells().any(|row| {
                        let cells = columns.iter().filter_map(|at| row.get(*at));
                        cells.into_iter().any(|cell| cell.contains(sign))
                    }) =>
                    {
                        Apart::Written
                    }
                    false if columns.iter().all(|at| looks[*at]) => Apart::Gap,
                    _ => Apart::No,
                },
            }
        });
        // A wide table begins with what one looks for. The columns that agree
        // everywhere follow, both in their own order.
        let mut pairs: Vec<_> = pairs.collect();
        pairs.sort_by_key(|pair| pair.differ == 0);
        let rows: Vec<_> = (0..table.rows().len())
            .map_while(|row| compare.row(row))
            .collect();
        // Every frame asks this of the chosen row, which can be the last one.
        let mut seen = [0; STATES.len()];
        let nth = rows.iter().map(|row| {
            let kind = &mut seen[results_weave::kind(row.state)];
            *kind += 1;
            *kind
        });
        Self {
            step: compare.step.clone(),
            tables: compare.tables.each_ref().map(|name| clean(name).into()),
            keys: compare.keys.iter().map(|&at| (at, name(at))).collect(),
            pairs,
            nth: nth.collect(),
            rows,
            counts: [
                compare.different,
                compare.only_first,
                compare.only_second,
                compare.same,
            ],
            left_out: compare.equal_rows_omitted,
        }
    }

    fn unmatched(&self) -> bool {
        let [different, first, second, same] = self.counts;
        results::none_matched(different + same, first, second)
    }

    /// The kinds of row that the table holds.
    fn kinds(&self) -> impl Iterator<Item = (RowState, usize)> {
        let kinds = STATES.into_iter().zip(self.counts);
        kinds.filter(|(state, count)| *count > 0 && !(self.left_out && *state == RowState::Same))
    }

    fn count_words(&self, locale: Locale) -> String {
        STATES
            .into_iter()
            .zip(self.counts)
            .filter(|(_, count)| *count > 0)
            .map(|(state, count)| {
                format!(
                    "{}: {}",
                    self.state_words(state, locale),
                    locale.quantity(count)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn state_words(&self, state: RowState, locale: Locale) -> String {
        match state {
            RowState::Different => locale.label(Msg::Source("Different", "Khác nhau")).into(),
            RowState::OnlyFirst => only_in(locale, &self.tables[0]),
            RowState::OnlySecond => only_in(locale, &self.tables[1]),
            RowState::Same => locale.label(Msg::Source("Same", "Giống nhau")).into(),
        }
    }
}

/// A value as it stands in its cell.
#[derive(Debug, PartialEq)]
struct Line {
    text: String,
    /// The letters that make the difference.
    mark: Option<Range<usize>>,
    /// Signs among them that stand for characters without ink.
    signs: Range<usize>,
    /// Those characters.
    hidden: String,
}

#[derive(Debug, PartialEq)]
enum Drawn {
    /// Both tables say this, or only one of them has the row.
    One(String),
    Two([Line; 2]),
}

#[derive(Clone)]
struct Grid {
    report: Arc<RunReport>,
    output: usize,
    facts: Facts,
    /// Only the rows of this kind, by their place in the table.
    only: Option<(RowState, Vec<usize>)>,
    widths: Vec<f32>,
    natural: Vec<f32>,
    fitted: Option<i32>,
    locale: Locale,
    dark: Cell<bool>,
}

/// What a column of the view shows.
enum Shows {
    Key(usize),
    /// Which line is of which table, or which table alone has the row.
    Table,
    Side(usize),
    Pair(usize),
    Delta(usize),
}

impl Grid {
    fn theme(&self) -> Theme {
        if self.dark.get() {
            Theme::DARK
        } else {
            Theme::LIGHT
        }
    }

    fn table(&self) -> Option<&DataTable> {
        match self.report.outputs.get(self.output) {
            Some((_, Value::Table(table))) => Some(table),
            _ => None,
        }
    }

    fn cell(&self, place: usize, column: usize) -> &str {
        let row = self.table().and_then(|table| table.rows().get(place));
        let cell = row.and_then(|row| row.cells().get(column));
        cell.map_or("", String::as_str)
    }

    fn place(&self, row: usize) -> usize {
        match &self.only {
            Some((_, places)) => places.get(row).copied().unwrap_or(usize::MAX),
            None => row,
        }
    }

    fn shows(&self, column: usize) -> Shows {
        let keys = self.facts.keys.len();
        match column.checked_sub(keys) {
            None => Shows::Key(column),
            Some(side @ 0..=1) if self.facts.pairs.len() == 1 => Shows::Side(side),
            Some(0) => Shows::Table,
            Some(at) if at > self.facts.pairs.len() => Shows::Delta(
                self.facts
                    .pairs
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.typed)
                    .nth(at - self.facts.pairs.len() - 1)
                    .map_or(usize::MAX, |(i, _)| i),
            ),
            Some(at) => Shows::Pair(at - 1),
        }
    }

    fn absent(&self, place: usize, side: usize) -> bool {
        matches!(
            (self.facts.rows.get(place).map(|row| row.state), side),
            (Some(RowState::OnlyFirst), 1) | (Some(RowState::OnlySecond), 0)
        )
    }

    fn change(&self, place: usize, pair: usize) -> String {
        match self.facts.rows.get(place).map(|row| row.state) {
            Some(state @ (RowState::OnlyFirst | RowState::OnlySecond))
                if self.facts.pairs.len() == 1 =>
            {
                self.facts.state_words(state, self.locale)
            }
            _ => self.delta(place, pair).unwrap_or_default(),
        }
    }

    /// Only plain whole cells whose exact difference fits. Never infer a
    /// decimal or group separator from the displayed value.
    fn delta(&self, place: usize, at: usize) -> Option<String> {
        let fact = self.facts.rows.get(place)?;
        let pair = self.facts.pairs.get(at)?;
        if !pair.typed || !matches!(fact.state, RowState::Different | RowState::Same) {
            return None;
        }
        let value = |col| self.cell(place, col).parse::<i128>().ok();
        let delta = value(pair.second)?.checked_sub(value(pair.first)?)?;
        let sign = if delta > 0 { "+" } else { "" };
        let number = self.locale.grouped(&delta.to_string());
        Some(format!("{sign}{}", number.replacen('-', "−", 1)))
    }

    fn written(&self, text: String, apart: Apart) -> String {
        match apart {
            Apart::Written => self.locale.grouped(&text),
            Apart::Gap => gaps(text),
            Apart::No => text,
        }
    }

    fn value(&self, place: usize, column: usize, apart: Apart) -> String {
        self.written(clean(self.cell(place, column)), apart)
    }

    /// Only a part of the text is shown, which a screen reader says in words.
    fn is_cut(&self, place: usize, column: usize) -> bool {
        let text = self.cell(place, column);
        looked_at(text).len() < text.len()
    }

    /// `in_sight` is for the eye. None: the values as the tables have them, for a
    /// screen reader.
    fn drawn(&self, place: usize, at: usize, in_sight: Option<InSight>) -> Drawn {
        let (Some(fact), Some(pair)) = (self.facts.rows.get(place), self.facts.pairs.get(at))
        else {
            return Drawn::One(String::new());
        };
        let apart = in_sight.map_or(Apart::No, |_| pair.apart);
        match fact.state {
            RowState::OnlyFirst => return Drawn::One(self.value(place, pair.first, apart)),
            RowState::OnlySecond => return Drawn::One(self.value(place, pair.second, apart)),
            _ => {}
        }
        let both = [pair.first, pair.second].map(|column| self.cell(place, column));
        let differ = fact.changed & (1 << pair.at) != 0;
        let both = shown_pair(both[0], both[1], differ);
        let plain = both.iter().all(|one| one.hidden.is_empty());
        let both = both.map(|one| Shown {
            text: self.written(one.text, if plain { apart } else { Apart::No }),
            ..one
        });
        let line = |one: Shown, mark| Line {
            text: one.text,
            mark,
            signs: one.signs,
            hidden: one.hidden,
        };
        if pair.typed && differ {
            return Drawn::Two(both.map(|one| line(one, None)));
        }
        if !differ {
            // Equal for the engine, also where the letters are not: 1.0 and 1.
            return if both[0].text == both[1].text {
                let [first, _] = both;
                Drawn::One(first.text)
            } else {
                Drawn::Two(both.map(|one| line(one, None)))
            };
        }
        let [one, two] = marks(&both[0].text, &both[1].text);
        let [first, second] = both;
        Drawn::Two([(first, one), (second, two)].map(|(mut one, mut mark)| {
            if !plain {
                // The name of a sign is marked as one thing.
                mark = mark.start.min(one.signs.start)..mark.end.max(one.signs.end);
            }
            if let Some(in_sight) = in_sight {
                let start = mark.start;
                (one.text, mark) = reveal(&one.text, mark, in_sight);
                if !plain {
                    let signs = one.signs.start - start..one.signs.end - start;
                    one.signs = mark.start + signs.start..mark.start + signs.end;
                }
            }
            line(one, Some(mark))
        }))
    }

    /// The whole of it for a screen reader: the column, and each table by name.
    fn spoken(&self, place: usize, column: usize) -> String {
        let Some(fact) = self.facts.rows.get(place) else {
            return String::new();
        };
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let words = |text: String| match text.trim().is_empty() {
            true => self.locale.label(EMPTY).to_owned(),
            false => text,
        };
        // A single pair is drawn in two cells. Announce the complete
        // comparison on the first one, including invisible differences.
        let shown = match self.shows(column) {
            Shows::Side(0) if fact.state == RowState::Different => Shows::Pair(0),
            shown => shown,
        };
        match shown {
            Shows::Key(at) => {
                let (column, name) = &self.facts.keys[at];
                format!("{name}: {}", words(clean(self.cell(place, *column))))
            }
            Shows::Delta(at) => self.change(place, at),
            Shows::Side(side) => {
                let pair = &self.facts.pairs[0];
                let name = &self.facts.tables[side];
                let state = self.facts.state_words(fact.state, self.locale);
                if self.absent(place, side) {
                    return format!("{name}, {state}");
                }
                let value = self.cell(place, [pair.first, pair.second][side]);
                format!("{name}, {}: {}, {state}", pair.name, words(clean(value)))
            }
            Shows::Table => self.facts.state_words(fact.state, self.locale),
            Shows::Pair(at) => {
                let Some(pair) = self.facts.pairs.get(at) else {
                    return String::new();
                };
                let cut = [pair.first, pair.second]
                    .iter()
                    .any(|at| self.is_cut(place, *at));
                let name = match (cut, self.locale) {
                    (false, _) => pair.name.to_string(),
                    (true, Locale::En) => format!("{}, a part of a long text", pair.name),
                    (true, Locale::Vi) => format!("{}, một phần của văn bản dài", pair.name),
                };
                let differs = fact.changed & (1 << pair.at) != 0;
                match self.drawn(place, at, None) {
                    Drawn::One(text) if fact.state == RowState::Different => {
                        format!("{name}: {}, {}", words(text), say("the same", "giống nhau"))
                    }
                    Drawn::One(text) => format!("{name}: {}", words(text)),
                    Drawn::Two([first, second]) => {
                        let [one, two] = &self.facts.tables;
                        let hidden = [&first, &second].map(|line| line.hidden.as_str());
                        let end = match differs {
                            true if hidden != [""; 2] => self.hidden_words(hidden),
                            true => say("different", "khác nhau").into(),
                            false => say("counts as the same", "được coi là giống nhau").into(),
                        };
                        // The words at the end name the sign, and the value has none.
                        let [first, second] = [first, second].map(|line| {
                            let mut text = line.text;
                            let blank = if line.signs.is_empty() { "" } else { " " };
                            text.replace_range(line.signs, blank);
                            words(text)
                        });
                        format!("{name}: {one} {first}, {two} {second}, {end}")
                    }
                }
            }
        }
    }

    /// Which characters without ink make the difference.
    fn hidden_words(&self, both: [&str; 2]) -> String {
        let locale = self.locale;
        let [first, second] = both.map(|hidden| {
            let names: Vec<_> = hidden.chars().map(|c| spoken_sign(c, locale)).collect();
            match names.is_empty() {
                true => locale.label(Msg::Source("nothing", "không có gì")).into(),
                false => names.join(" "),
            }
        });
        match locale {
            Locale::En => format!("different: {first} against {second}"),
            Locale::Vi => format!("khác nhau: {first} so với {second}"),
        }
    }

    fn head(&self, column: usize) -> SharedString {
        match self.shows(column) {
            Shows::Delta(at) => {
                let label = self.locale.label(Msg::Source("Change", "Chênh lệch"));
                let name = if self.facts.pairs.len() > 1 {
                    format!("{label} · {}", self.facts.pairs[at].name)
                } else {
                    label.to_owned()
                };
                name.into()
            }
            Shows::Side(side) => self.facts.tables[side].clone(),
            Shows::Key(at) => self.facts.keys[at].1.clone(),
            Shows::Table => {
                let name = self.locale.label(Msg::Source("Table", "Bảng"));
                name.into()
            }
            Shows::Pair(at) => match self.facts.pairs.get(at) {
                Some(pair) => pair.name.clone(),
                None => Default::default(),
            },
        }
    }

    fn is_number(&self, column: usize) -> bool {
        match self.shows(column) {
            Shows::Side(_) => self.facts.pairs[0].number,
            Shows::Delta(_) => true,
            Shows::Pair(at) => self.facts.pairs.get(at).is_some_and(|pair| pair.number),
            _ => false,
        }
    }

    fn measure(&self) -> Vec<f32> {
        let letters = |text: &str| text.chars().count() as f32 * LETTER;
        let rows = self.facts.rows.len().min(MEASURED);
        let columns = 0..self.facts.keys.len()
            + 1
            + self.facts.pairs.len()
            + self.facts.pairs.iter().filter(|p| p.typed).count();
        columns
            .map(|column| {
                let name = self.head(column);
                let key = matches!(self.shows(column), Shows::Key(_));
                let head = letters(&name) + if key { 18. } else { 0. };
                let most = |columns: &[usize]| {
                    let cells = (0..rows).flat_map(|row| columns.iter().map(move |at| (row, *at)));
                    let cells = cells.map(|(row, at)| letters(self.cell(row, at)));
                    cells.fold(head, f32::max)
                };
                let (width, least) = match self.shows(column) {
                    Shows::Side(side) => {
                        let pair = &self.facts.pairs[0];
                        (most(&[[pair.first, pair.second][side]]), 144.)
                    }
                    Shows::Delta(_) => (head, 120.),
                    Shows::Key(at) => (most(&[self.facts.keys[at].0]), 64.),
                    Shows::Table => {
                        // Only the head has the names: a row has its sign.
                        let tables = self.facts.tables.iter().map(|name| letters(name) * 0.9);
                        return (tables.fold(SIGN, f32::max) + 18.).clamp(44., 120.);
                    }
                    Shows::Pair(at) => {
                        let pair = &self.facts.pairs[at];
                        (most(&[pair.first, pair.second]), NARROWEST)
                    }
                };
                (width + 24.).clamp(least, WIDEST)
            })
            .collect()
    }
}

/// The letters that make the difference stand on a ground and are heavier, so
/// they are seen without colour too.
fn marked(line: Line, warning: Hsla, quiet: Hsla) -> StyledText {
    let looks = looks(&line, warning, quiet);
    StyledText::new(line.text).with_highlights(looks)
}

/// How each part of it looks that is not as the rest.
fn looks(line: &Line, warning: Hsla, quiet: Hsla) -> Vec<(Range<usize>, HighlightStyle)> {
    // Dark on light it needs a ground of its own: a thin brown looks like dirt.
    let light = warning.l < 0.5;
    let ground = if light {
        rgb(crate::style::DIFFERENCE).into()
    } else {
        warning.opacity(0.26)
    };
    let style = HighlightStyle {
        background_color: Some(ground),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let mark = line.mark.clone().filter(|mark| !mark.is_empty());
    let mark = mark.into_iter().map(|mark| (mark, style));
    // A sign is not a part of the text, and the text can have the same arrow or
    // dot or the letters RLM. The line under it says so without a colour.
    let sign = HighlightStyle {
        color: Some(quiet),
        font_weight: Some(FontWeight::NORMAL),
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            color: Some(quiet),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let signs = Some(line.signs.clone()).filter(|signs| !signs.is_empty());
    let signs = signs.into_iter().map(|signs| (signs, sign));
    gpui::combine_highlights(mark, signs).collect()
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.widths.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        match &self.only {
            Some((_, places)) => places.len(),
            None => self.facts.rows.len(),
        }
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let name = self.head(column);
        let made = Column::new(format!("difference-{column}"), name).width(px(self.widths[column]));
        // Which row it is, and which line is which, stay in sight.
        let made = match self.shows(column) {
            Shows::Side(_) | Shows::Delta(_) | Shows::Pair(_) => made,
            _ => made.fixed_left(),
        };
        match self.is_number(column) {
            true => made.text_right(),
            false => made,
        }
    }

    fn render_header(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id("differences-header")
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let name = self.head(column);
        let quiet = cx.theme().muted_foreground;
        let head = div()
            .debug_selector(move || format!("difference-head-{column}"))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.));
        let named = |name: SharedString| div().min_w_0().truncate().child(name);
        match self.shows(column) {
            // The upper line of a row is of the first table.
            Shows::Table => {
                let inks = self.theme().yarn().tables;
                let names = self.facts.tables.iter().zip(inks);
                head.flex_col()
                    .items_start()
                    .gap_0()
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(14.))
                    .children(names.map(|(name, ink)| {
                        named(name.clone())
                            .max_w_full()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(ink))
                            .text_ellipsis_middle()
                    }))
            }
            Shows::Key(_) => {
                let tip = self.locale.label(Msg::Source(
                    "The rows are matched by this column",
                    "Các hàng được ghép theo cột này",
                ));
                head.child(named(name)).child(
                    div()
                        .id(("difference-key", column))
                        .flex_none()
                        .tooltip(rail::status_tip(self.theme(), tip))
                        .child(Icon::Key.glyph(self.theme().muted).size(px(12.))),
                )
            }
            Shows::Side(_) | Shows::Delta(_) | Shows::Pair(_) => head
                .when(self.is_number(column), Styled::justify_end)
                .font_weight(FontWeight::NORMAL)
                .text_color(quiet)
                .child(named(name)),
        }
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(("difference-row", row))
            .border_color(cx.theme().table_hover)
            .debug_selector(move || format!("difference-row-{row}"))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let place = self.place(row);
        let state = self.facts.rows.get(place).map(|fact| fact.state);
        let quiet = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        let number = self.is_number(column);
        let line = || div().flex_none().w_full().min_w_0().truncate();
        let empty = |marked: bool| {
            line()
                .italic()
                .text_color(quiet)
                .when(marked, |line| line.text_color(warning))
                .child(self.locale.label(EMPTY))
        };
        let cell = div()
            .debug_selector(move || format!("difference-cell-{row}-{column}"))
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .line_height(px(19.))
            .when(number, Styled::text_right);
        match self.shows(column) {
            Shows::Key(at) => {
                let text = clean(self.cell(place, self.facts.keys[at].0));
                cell.child(line().font_weight(FontWeight::MEDIUM).child(text))
            }
            Shows::Delta(at) => cell.child(line().child(self.change(place, at))),
            Shows::Table => match state {
                Some(state) => {
                    let words = self.facts.state_words(state, self.locale);
                    cell.items_start().child(
                        div()
                            .id(("difference-sign", row))
                            .tooltip(rail::status_tip(self.theme(), &words))
                            .child(results_weave::sign(state, 28., self.theme())),
                    )
                }
                None => cell,
            },
            Shows::Side(side) if self.absent(place, side) => {
                cell.child(line().text_color(quiet).child("—"))
            }
            Shows::Side(_) | Shows::Pair(_) => {
                let (at, side) = match self.shows(column) {
                    Shows::Side(side) => (0, Some(side)),
                    Shows::Pair(at) => (at, None),
                    _ => unreachable!(),
                };
                let room = ((self.widths[column] - 24.) / LETTER) as usize;
                let in_sight = |text: &str, mark: &Range<usize>| {
                    text[..mark.end].graphemes(true).count() <= room
                };
                match self.drawn(place, at, Some(&in_sight)) {
                    Drawn::One(text) if text.trim().is_empty() => cell.child(empty(false)),
                    Drawn::One(text) => cell.child(
                        line()
                            // What agrees steps back behind what does not.
                            .when(state == Some(RowState::Different), |line| {
                                line.text_color(quiet)
                            })
                            .child(text),
                    ),
                    Drawn::Two(lines) => cell.children(
                        lines
                            .into_iter()
                            .enumerate()
                            .filter(move |(i, _)| side.is_none_or(|s| s == *i))
                            .map(|(_, one)| {
                                let mark = one.mark.is_some();
                                if one.text.is_empty() {
                                    empty(mark)
                                } else {
                                    // The ground of the letters is drawn where the line
                                    // begins, so a number is moved and not aligned.
                                    div()
                                        .flex_none()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .when(number, |line| line.justify_end())
                                        .when(!mark, |line| line.text_color(quiet))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .child(marked(one, warning, quiet)),
                                        )
                                }
                            }),
                    ),
                }
            }
        }
    }

    fn cell_label(&self, row: usize, column: usize, _: &App) -> Option<SharedString> {
        Some(self.spoken(self.place(row), column).into())
    }
}

/// The differences of one result, with the kind of row that was chosen.
pub(super) struct Differences {
    table: Entity<TableState<Grid>>,
    weave: Rc<Weave>,
    /// The band takes the keyboard: from one difference to the next.
    band: FocusHandle,
    /// How wide it was drawn last.
    drawn: Rc<Cell<Pixels>>,
    /// The width that the large values were last measured for.
    #[cfg(test)]
    measured: Cell<f32>,
}

/// The Kit takes its selection keys from the state while it draws.
#[derive(IntoElement)]
struct KeyedGrid {
    room: f32,
    table: Entity<TableState<Grid>>,
    view: Div,
}

impl RenderOnce for KeyedGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.table.update(cx, |table, cx| {
            table.col_selectable = true;
            let grid = table.delegate_mut();
            let width = self.room.floor() as i32;
            // Kit virtualizes headers using the previous viewport. Invalidate
            // that range on expansion even when the columns keep their widths.
            if width > 0 && grid.fitted != Some(width) {
                grid.fitted = Some(width);
                if grid.facts.pairs.len() == 1 {
                    let extra = ((self.room - grid.natural.iter().sum::<f32>() - 12.)
                        / grid.natural.len() as f32)
                        .floor()
                        .max(0.);
                    grid.widths = grid.natural.iter().map(|w| w + extra).collect();
                }
                table.refresh(cx);
            }
        });
        self.view
    }
}

impl Differences {
    pub(super) fn new(
        report: Arc<RunReport>,
        output: usize,
        compare: &ResultsCompare,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let Some((_, Value::Table(table))) = report.outputs.get(output) else {
            return None;
        };
        let facts = Facts::new(compare, table, locale);
        let mut grid = Grid {
            report,
            output,
            facts,
            only: None,
            widths: Vec::new(),
            natural: Vec::new(),
            fitted: None,
            locale,
            dark: Cell::default(),
        };
        grid.widths = grid.measure();
        grid.natural = grid.widths.clone();
        let table = cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        Some(Self {
            table,
            weave: Rc::new(Weave::new(
                compare.strands.clone(),
                compare.equal_rows_omitted,
            )),
            band: cx.focus_handle().tab_stop(true),
            drawn: Rc::default(),
            #[cfg(test)]
            measured: Cell::default(),
        })
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }

    /// No row at all: the two tables say the same.
    pub(super) fn is_empty(&self, cx: &App) -> bool {
        self.table.read(cx).delegate().facts.rows.is_empty()
    }

    pub(super) fn width(&self, cx: &App) -> f32 {
        self.table.read(cx).delegate().natural.iter().sum()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(super) fn scroll_to(&self, row: usize, cx: &mut App) {
        self.table
            .update(cx, |table, cx| table.scroll_to_row(row, cx));
    }

    pub(super) fn visible_count(&self, cx: &App) -> usize {
        self.table.read(cx).delegate().rows_count(cx)
    }

    pub(super) fn snapshot(&self, cx: &App) -> super::result_export::View {
        let grid = self.table.read(cx).delegate().clone();
        let columns = 0..grid.columns_count(cx);
        let names = columns
            .clone()
            .map(|at| grid.head(at).to_string())
            .collect();
        let rows = (0..grid.rows_count(cx)).map(move |row| {
            let place = grid.place(row);
            columns
                .clone()
                .map(|at| match grid.shows(at) {
                    Shows::Key(i) => grid.cell(place, grid.facts.keys[i].0).to_owned(),
                    Shows::Side(side) => {
                        let p = &grid.facts.pairs[0];
                        grid.cell(place, [p.first, p.second][side]).to_owned()
                    }
                    Shows::Table => grid
                        .facts
                        .state_words(grid.facts.rows[place].state, grid.locale),
                    Shows::Pair(i) => {
                        let pair = &grid.facts.pairs[i];
                        let a = grid.cell(place, pair.first);
                        let b = grid.cell(place, pair.second);
                        if grid.absent(place, 0) {
                            b.to_owned()
                        } else if grid.absent(place, 1) || a == b {
                            a.to_owned()
                        } else {
                            format!("{a}\n{b}")
                        }
                    }
                    Shows::Delta(i) => grid.change(place, i),
                })
                .collect()
        });
        super::result_export::View::new(names, rows)
    }

    pub(super) fn title(&self, locale: Locale, cx: &App) -> String {
        let grid = self.table.read(cx).delegate();
        let facts = &grid.facts;
        if let Some((kind, _)) = &grid.only {
            let name = facts.state_words(*kind, locale);
            return format!(
                "{name} · {}",
                results::row_words(grid.rows_count(cx), locale)
            );
        }
        let [a, b] = &facts.tables;
        let total = facts.counts[..3].iter().sum::<usize>();
        let n = locale.quantity(total);
        match locale {
            Locale::En if total == 1 => format!("1 difference between {a} and {b}"),
            Locale::En => format!("{n} differences between {a} and {b}"),
            Locale::Vi => format!("{n} khác biệt giữa {a} và {b}"),
        }
    }

    /// Which two tables, and what makes two rows a pair.
    pub(super) fn caption(&self, locale: Locale, cx: &App) -> String {
        let grid = self.table.read(cx).delegate();
        let facts = &grid.facts;
        let [first, second] = &facts.tables;
        let keys: Vec<_> = facts.keys.iter().map(|(_, name)| name.as_str()).collect();
        let keys = keys.join(", ");
        let caption = match locale {
            Locale::En => format!("{first} and {second}, matched by {keys}"),
            Locale::Vi => format!("{first} và {second}, ghép theo {keys}"),
        };
        match &grid.only {
            Some((kind, _)) => format!("{}, {caption}", facts.state_words(*kind, locale)),
            None => caption,
        }
    }

    /// Which kind is chosen, and which row.
    #[cfg(test)]
    pub(super) fn looked(&self, cx: &App) -> (Option<RowState>, Option<usize>) {
        let table = self.table.read(cx);
        let only = { table.delegate().only.as_ref() }.map(|(state, _)| *state);
        let row = { table.selected_cell().map(|(row, _)| row) }.or_else(|| table.selected_row());
        (only, row)
    }

    /// The two large values as they are drawn, the width they were measured for,
    /// and the line where the difference ends.
    #[cfg(test)]
    pub(super) fn large(&self, at: usize, cx: &App) -> (f32, [(String, usize); 2]) {
        let width = self.measured.get();
        let in_sight = |text: &str, mark: &Range<usize>| on_the_first_lines(text, mark, width, cx);
        let place = self.chosen_place(cx).unwrap();
        let grid = self.table.read(cx).delegate();
        let Drawn::Two(lines) = grid.drawn(place, at, Some(&in_sight)) else {
            panic!("the values are the same");
        };
        let lines = lines.map(|line| {
            let ends = large_line(&line.text, &line.mark.unwrap(), width, cx).unwrap();
            (line.text, ends)
        });
        (width, lines)
    }

    /// Another language writes numbers and words in its own way. The kind of
    /// row, the chosen one, the scroll and the keyboard stay.
    pub(super) fn set_locale(&self, compare: &ResultsCompare, locale: Locale, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            let facts = grid.table().map(|rows| Facts::new(compare, rows, locale));
            grid.facts = facts.expect("the table it was made from");
            grid.locale = locale;
            table.refresh(cx);
        });
    }

    fn choose(&self, only: Option<RowState>, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            grid.only = only.map(|state| {
                let rows = grid.facts.rows.iter().enumerate();
                let rows = rows.filter(|(_, row)| row.state == state);
                (state, rows.map(|(place, _)| place).collect())
            });
            table.clear_selection(cx);
            if table.delegate().rows_count(cx) > 0 {
                table.scroll_to_row(0, cx);
            }
            table.refresh(cx);
        });
    }

    /// The Kit chooses the heads to draw by the width of the frame before. After a
    /// change, as into the full view, one more frame brings the rest of them.
    fn follow_width(&self) -> impl IntoElement + use<> {
        let drawn = Rc::clone(&self.drawn);
        gpui::canvas(
            move |bounds, window, _| {
                if drawn.replace(bounds.size.width) != bounds.size.width {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The rows that are on the screen of all that are shown.
    fn window(table: &TableState<Grid>, cx: &App) -> Option<Range<usize>> {
        let all = table.delegate().rows_count(cx);
        let rows = table.visible_range().rows().clone();
        if rows.is_empty() || rows.end >= all && rows.start == 0 {
            return None;
        }
        let place = |row: usize| table.delegate().place(row.min(all - 1));
        // The last one is seldom whole.
        let last = rows.end.saturating_sub(1).max(rows.start + 1);
        Some(place(rows.start)..place(last - 1) + 1)
    }

    /// Goes to the row of a thread. A row that the step left out is not in the
    /// table, so the next one that is there is shown.
    fn go(&self, at: usize, cx: &mut App) {
        let weave = &self.weave;
        // A row that the result leaves out leads to the next one that it has.
        let next = { weave.place_of(at) }.or_else(|| weave.place_after(at));
        let Some(place) = next else {
            return;
        };
        self.table.update(cx, |table, cx| {
            let row = match &table.delegate().only {
                Some((_, places)) => places
                    .partition_point(|at| *at < place)
                    .min(places.len().saturating_sub(1)),
                None => place,
            };
            table.set_selected_row(row, cx);
            table.scroll_to_row(row, cx);
        });
    }

    /// What one thread stands for: which one of its kind, its key, and how much
    /// of the row differs.
    fn thread_words(&self, at: usize, cx: &App) -> Option<String> {
        let strand = self.weave.strand(at)?;
        let grid = self.table.read(cx).delegate();
        let (facts, locale) = (&grid.facts, grid.locale);
        let state = facts.state_words(strand.state, locale);
        let Some(place) = self.weave.place_of(at) else {
            return Some(state);
        };
        let keys = { facts.keys.iter() }.map(|(column, name)| {
            let cell = clean(grid.cell(place, *column));
            match cell.trim().is_empty() {
                true => format!("{name} {}", locale.label(EMPTY)),
                false => format!("{name} {cell}"),
            }
        });
        let keys = keys.collect::<Vec<_>>().join(", ");
        let nth = *facts.nth.get(place)? as usize;
        let all = facts.counts[STATES.iter().position(|state| *state == strand.state)?];
        let [nth, all] = [nth, all].map(|n| locale.quantity(n));
        let columns = facts.rows.get(place)?.changed.count_ones() as usize;
        Some(match (strand.state, locale) {
            (RowState::Different, Locale::En) => {
                let columns = match columns {
                    1 => "1 column".to_owned(),
                    many => format!("{many} columns"),
                };
                format!("Difference {nth} of {all}, {keys}, {columns}")
            }
            (RowState::Different, Locale::Vi) => {
                format!("Chỗ khác {nth} trên {all}, {keys}, {columns} cột")
            }
            (_, Locale::En) => format!("{state}, {nth} of {all}, {keys}"),
            (_, Locale::Vi) => format!("{state}, {nth} trên {all}, {keys}"),
        })
    }

    /// The answer as a picture, over the table.
    pub(super) fn band(
        &self,
        // The run ended just now: the cloth is made in front of the user.
        fresh: bool,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Option<Stateful<Div>> {
        let table = self.table.read(cx);
        let grid = table.delegate();
        let locale = grid.locale;
        let facts = &grid.facts;
        // Without one difference the cloth is whole.
        let whole = facts.rows.is_empty() && facts.counts[3] > 0 && self.weave.is_known();
        if facts.rows.is_empty() && !whole || facts.unmatched() {
            return None;
        }
        let only = grid.only.as_ref().map(|(state, _)| *state);
        let chosen = table
            .selected_cell()
            .map(|(row, _)| row)
            .or_else(|| table.selected_row())
            .and_then(|row| self.weave.of_place(grid.place(row)));
        let yarn = theme.yarn();
        let weave = Rc::clone(&self.weave);
        let entity = self.table.clone();
        let wide: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let measured = Rc::clone(&wide);
        let ground = theme.workspace;
        let veil = theme.hover;
        let cloth = move |part: f32| {
            let (weave, entity, measured) =
                (Rc::clone(&weave), entity.clone(), Rc::clone(&measured));
            gpui::canvas(
                move |bounds, _, cx| {
                    measured.set(bounds);
                    Self::window(entity.read(cx), cx)
                },
                move |bounds, rows, window, _| {
                    let shown = results_weave::Shown {
                        window: rows,
                        only,
                        chosen,
                        yarn,
                        ground,
                        veil,
                        part,
                        whole,
                    };
                    weave.paint(bounds, &shown, window);
                },
            )
            .size_full()
        };
        let cloth = if fresh {
            let made = Animation::new(MADE).with_easing(gpui::ease_in_out);
            div()
                .size_full()
                .with_animation("cloth-made", made, move |el, part| el.child(cloth(part)))
                .into_any_element()
        } else {
            cloth(1.).into_any_element()
        };
        let place = {
            let (weave, wide) = (Rc::clone(&self.weave), Rc::clone(&wide));
            move |at: gpui::Point<Pixels>| {
                let bounds = wide.get();
                let at = at - bounds.origin;
                let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                weave.at((f32::from(at.x), f32::from(at.y)), size)
            }
        };
        let hovered = self.weave.hovered.get().filter(|_| !whole);
        // After a key the words are there without the pointer too.
        let told = chosen.filter(|_| self.weave.told.get());
        let words = hovered.or(told).and_then(|at| self.thread_words(at, cx));
        let name = |side: usize| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .map(|name| {
                    if side == 0 {
                        name.top_0()
                    } else {
                        name.bottom_0()
                    }
                })
                .h(px(2. * results_weave::EDGE))
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(metrics::CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(yarn.tables[side]))
                .child(
                    div()
                        .flex_initial()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .child(facts.tables[side].clone()),
                )
                // The name stands in the thread of its table.
                .child(
                    div()
                        .flex_1()
                        .min_w(px(6.))
                        .h(px(2.))
                        .bg(rgb(yarn.tables[side])),
                )
        };
        let spoken = {
            let counts = facts.count_words(locale);
            let [first, second] = &facts.tables;
            let many = self
                .weave
                .grouped(f32::from(wide.get().size.width).max(600.));
            let grouped = (many > 1).then(|| match locale {
                Locale::En => format!(" Each mark stands for up to {many} rows."),
                Locale::Vi => format!(" Mỗi vạch thay cho tới {many} hàng."),
            });
            let words = match locale {
                Locale::En => format!("The rows of {first} and {second} in their order. {counts}."),
                Locale::Vi => format!("Các hàng của {first} và {second} theo thứ tự. {counts}."),
            };
            format!("{words}{}", grouped.unwrap_or_default())
        };
        let (move_at, press_at) = (place.clone(), place);
        let moved = Rc::clone(&self.weave);
        let left = Rc::clone(&self.weave);
        let band = div()
            .id("difference-band")
            .debug_selector(|| "difference-band".into())
            .role(Role::Slider)
            .aria_label(spoken)
            .when_some(
                chosen.and_then(|at| self.thread_words(at, cx)),
                |band, words| band.aria_value(words),
            )
            .track_focus(&self.band)
            .focus_visible(move |band| theme.focus_ring(band))
            .rounded(px(metrics::CHIP_RADIUS))
            .relative()
            .flex()
            .flex_none()
            .w_full()
            .h(px(results_weave::HEIGHT))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(NAMES))
                    .h_full()
                    .children([0, 1].map(name)),
            )
            .child(
                div()
                    .id("difference-cloth")
                    .debug_selector(|| "difference-cloth".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .cursor_pointer()
                    .child(cloth)
                    .on_mouse_move(cx.listener(move |_, e: &gpui::MouseMoveEvent, _, cx| {
                        let at = move_at(e.position);
                        moved.told.set(false);
                        if moved.hovered.replace(at) != at {
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(move |_, inside: &bool, _, cx| {
                        if !*inside && left.hovered.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, e: &gpui::ClickEvent, _, cx| {
                        let at = press_at(e.position());
                        if let Some(shown) = s.results.as_ref().and_then(|r| r.differences())
                            && let Some(at) = at
                        {
                            shown.go(at, cx);
                            cx.notify();
                        }
                    })),
            )
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                let back = match e.keystroke.key.as_str() {
                    "left" | "up" => true,
                    "right" | "down" => false,
                    _ => return,
                };
                let Some(shown) = s.results.as_ref().and_then(|r| r.differences()) else {
                    return;
                };
                if let Some(next) = shown.weave.beside(chosen, back, only) {
                    shown.weave.hovered.set(None);
                    shown.weave.told.set(true);
                    shown.go(next, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .when_some(words, |band, words| {
                band.child(
                    div()
                        .debug_selector(|| "difference-thread-words".into())
                        .absolute()
                        .right_0()
                        .top(px(-20.))
                        .h(px(18.))
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(words),
                )
            });
        Some(band)
    }

    pub(super) fn view(&self, name: &str, theme: Theme, cx: &App) -> AnyElement {
        let grid = self.table.read(cx).delegate();
        grid.dark.set(theme.ink == Theme::DARK.ink);
        if grid.facts.rows.is_empty() {
            let locale = grid.locale;
            let same = grid.facts.counts[3];
            let words = locale.label(Msg::Source(
                "No differences found",
                "Không có chỗ nào khác nhau",
            ));
            let more = match same {
                0 => locale
                    .label(Msg::Source(
                        "Both tables have no rows.",
                        "Cả hai bảng đều không có hàng.",
                    ))
                    .to_owned(),
                _ => {
                    let same = locale.quantity(same);
                    match locale {
                        Locale::En => format!("{same} pairs of rows compared, all the same."),
                        Locale::Vi => format!("Đã so sánh {same} cặp hàng, tất cả giống nhau."),
                    }
                }
            };
            // The head and the whole cloth say it already.
            return div()
                .id("differences-none")
                .debug_selector(|| "differences-none".into())
                .role(Role::Status)
                .aria_label(format!("{words}. {more}"))
                .pt(px(4.))
                .text_color(rgb(theme.muted))
                .child(more)
                .into_any_element();
        }
        use gpui_component::FocusableExt as _;
        let table = KitTable::new(&self.table)
            .focus_ring(false)
            .with_size(px(row_height(grid.facts.pairs.len())))
            .header_row_height(px(HEAD))
            .fixed_cols_border(false)
            .bordered(false)
            .accessibility_label(name.to_owned());
        let view = div()
            .key_context(KIT_SURFACE)
            .size_full()
            .text_size(px(metrics::BODY))
            .child(table)
            .child(self.follow_width());
        KeyedGrid {
            room: f32::from(self.drawn.get()),
            table: self.table.clone(),
            view,
        }
        .into_any_element()
    }
}

impl Differences {
    /// The table, and beside it the chosen row when `room` has space for both.
    pub(super) fn with_chosen(&self, table: Div, room: f32, theme: Theme, cx: &App) -> AnyElement {
        let wide = self.width(cx);
        let grid = self.table.read(cx).delegate();
        let detail = self.weave.is_known() && grid.facts.pairs.iter().any(|pair| !pair.typed)
            || self.chosen_place(cx).is_some_and(|row| {
                grid.facts.pairs.iter().any(|pair| {
                    [pair.first, pair.second]
                        .iter()
                        .any(|col| grid.cell(row, *col).chars().take(18).count() >= 18)
                })
            });
        let chosen = (detail && room - wide >= CHOSEN).then(|| self.chosen(room - wide, theme, cx));
        let Some(chosen) = chosen.flatten() else {
            return table.into_any_element();
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(table.flex_none().w(px(wide)))
            .child(chosen)
            .into_any_element()
    }

    /// Which row is chosen. Without one it is the first that is shown.
    fn chosen_place(&self, cx: &App) -> Option<usize> {
        let table = self.table.read(cx);
        let row = { table.selected_cell().map(|(row, _)| row) }.or_else(|| table.selected_row());
        let place = table.delegate().place(row.unwrap_or(0));
        (place < table.delegate().facts.rows.len()).then_some(place)
    }

    /// One row, for the eye: its key, and what differs in it with both values
    /// large. The table beside it says all of it to a screen reader.
    fn chosen(&self, room: f32, theme: Theme, cx: &App) -> Option<Stateful<Div>> {
        let place = self.chosen_place(cx)?;
        let grid = self.table.read(cx).delegate();
        let (facts, locale) = (&grid.facts, grid.locale);
        let fact = facts.rows.get(place)?;
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let small = |text: SharedString| {
            div()
                .min_w_0()
                .truncate()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let keys = facts.keys.iter().map(|(column, name)| {
            let column = *column;
            let text = clean(grid.cell(place, column));
            let empty = text.trim().is_empty();
            div()
                .debug_selector(move || format!("difference-chosen-key-{place}-{column}"))
                .min_w_0()
                .child(small(name.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(metrics::HEADING))
                        .line_height(px(metrics::HEADING_LINE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(match empty {
                            true => locale.label(EMPTY).to_owned(),
                            false => text,
                        }),
                )
        });
        let inks = theme.yarn().tables;
        let tables = &facts.tables;
        let differ = facts.pairs.iter().enumerate();
        let differ = differ.filter(|(_, pair)| fact.changed & (1 << pair.at) != 0);
        let width = room.min(CHOSEN_WIDEST) - CHOSEN_LEFT - CHOSEN_RIGHT - CHOSEN_NAME;
        #[cfg(test)]
        self.measured.set(width);
        let values = differ.filter_map(|(at, pair)| {
            let in_sight =
                |text: &str, mark: &Range<usize>| on_the_first_lines(text, mark, width, cx);
            let Drawn::Two(lines) = grid.drawn(place, at, Some(&in_sight)) else {
                return None;
            };
            let lines = lines.into_iter().enumerate().map(|(side, line)| {
                let value = div()
                    .debug_selector(move || format!("difference-chosen-{at}-{side}"))
                    .min_w_0()
                    .flex_1()
                    .line_clamp(CHOSEN_LINES)
                    .text_size(px(metrics::BODY))
                    .line_height(px(metrics::BODY_LINE));
                let value = match line.text.is_empty() {
                    true => value
                        .italic()
                        .text_color(warning)
                        .child(locale.label(EMPTY)),
                    false => value.child(marked(line, warning, muted)),
                };
                let name = div()
                    .flex_none()
                    .w(px(CHOSEN_NAME))
                    .truncate()
                    .text_ellipsis_middle()
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(metrics::BODY_LINE))
                    .text_color(rgb(inks[side]))
                    .child(tables[side].clone());
                div().flex().items_start().child(name).child(value)
            });
            Some(
                div()
                    .debug_selector(move || format!("difference-chosen-{at}"))
                    .child(small(pair.name.clone()))
                    .children(lines),
            )
        });
        let alone = fact.state != RowState::Different;
        Some(
            div()
                .id("difference-chosen")
                .debug_selector(|| "difference-chosen".into())
                .flex_1()
                .min_w_0()
                .max_w(px(CHOSEN_WIDEST))
                .overflow_y_scroll()
                .pl(px(CHOSEN_LEFT))
                .pr(px(CHOSEN_RIGHT))
                .pt(px(6.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().flex().gap(px(24.)).children(keys))
                .children(
                    self.weave
                        .of_place(place)
                        .and_then(|at| self.weave.strand(at))
                        .filter(|_| self.weave.is_known())
                        .map(|strand| {
                            let label = locale.label(Msg::Source("Row", "Hàng"));
                            let rows = strand
                                .rows
                                .into_iter()
                                .zip(&facts.tables)
                                .filter_map(|(row, name)| {
                                    Some(format!("{name} · {label} {}", locale.quantity(row? + 1)))
                                })
                                .collect::<Vec<_>>();
                            small(rows.join("    ").into())
                        }),
                )
                .children(values)
                .when(alone, |row| {
                    let words = facts.state_words(fact.state, locale);
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(results_weave::sign(fact.state, 28., theme))
                            .child(words),
                    )
                }),
        )
    }
}

impl Studio {
    pub(super) fn differences_notice(
        &self,
        differences: &Differences,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let facts = &differences.table.read(cx).delegate().facts;
        facts
            .unmatched()
            .then(|| self.unmatched_notice(facts, theme, cx))
    }

    /// The rule for the head of Results. It stands in the notice where no row
    /// matched.
    pub(super) fn differences_rule(
        &self,
        differences: &Differences,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let facts = &differences.table.read(cx).delegate().facts;
        let more = !facts.rows.is_empty() && !facts.unmatched();
        more.then(|| self.rule_offer(&facts.step, theme, cx))?
    }

    /// First of all that the comparison found no pair, and what to look at.
    fn unmatched_notice(&self, facts: &Facts, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let title = locale.label(Msg::Source("No row matched", "Không hàng nào khớp"));
        let keys: Vec<_> = facts.keys.iter().map(|(_, name)| name.as_str()).collect();
        let names = keys.join(", ");
        let more = match (locale, keys.len()) {
            (Locale::En, ..=1) => {
                format!("Every row is in one table only. Check the column to match by: {names}.")
            }
            (Locale::En, _) => {
                format!("Every row is in one table only. Check the columns to match by: {names}.")
            }
            (Locale::Vi, _) => {
                format!("Mỗi hàng chỉ có ở một bảng. Hãy kiểm tra cột dùng để ghép: {names}.")
            }
        };
        // The form would open behind the full view.
        let open = self
            .results
            .as_ref()
            .is_some_and(|r| r.table_view.is_some());
        let step = { self.document.editable() }.and_then(|draft| draft.node(&facts.step));
        let change = step.filter(|_| !open).map(|node| {
            let step = node.id().clone();
            let words = locale.label(Msg::Source("Edit step", "Sửa bước"));
            let button = Parts::new(theme, Density::Compact)
                .action("differences-edit-step", Button::Secondary, words)
                .debug_selector(|| "differences-edit-step".into())
                .flex_none()
                .child(words);
            in_memory_run::pressed(button, cx, move |s, w, c| {
                if s.blocked(c) {
                    return;
                }
                if let Some(draft) = s.document.editable_mut() {
                    draft.additional_steps.clear();
                    draft.selected = Some(step.clone());
                }
                s.edit_step(w, c);
                c.notify();
            })
        });
        let rule = self.rule_offer(&facts.step, theme, cx).filter(|_| !open);
        div()
            .id("differences-unmatched")
            .debug_selector(|| "differences-unmatched".into())
            .role(Role::Status)
            .aria_label(format!("{title}. {more}"))
            .flex()
            .items_center()
            .gap_2()
            .pt_1()
            .pb(px(6.))
            .child(Icon::Warning.glyph(theme.warning).size(px(16.)).flex_none())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_color(rgb(theme.muted)).child(more)),
            )
            .children(rule)
            .children(change)
    }

    /// The answer of the comparison in its parts. A part that the table holds
    /// shows only its rows when it is pressed.
    pub(super) fn differences_answer(
        &self,
        differences: &Differences,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let locale = self.locale;
        let grid = differences.table.read(cx).delegate();
        let facts = &grid.facts;
        if facts.rows.is_empty() || facts.unmatched() {
            return None;
        }
        let chosen = grid.only.as_ref().map(|(state, _)| *state);
        let kinds: Vec<_> = facts.kinds().map(|(state, _)| state).collect();
        let several = kinds.len() > 1;
        let parts = Parts::new(theme, Density::Compact);
        let choose = |id: ElementId, words: String, only: Option<RowState>| {
            let button = parts.action(id, Button::Quiet, words).px(px(6.));
            in_memory_run::pressed(button, cx, move |s, _, c| {
                if let Some(shown) = s.results.as_ref().and_then(|r| r.differences()) {
                    // The same part once more gives all rows back.
                    shown.choose(only.filter(|_| only != chosen), c);
                    c.notify();
                }
            })
        };
        let all = STATES.into_iter().zip(facts.counts).enumerate();
        let shown = all.filter(|(_, (_, count))| *count > 0);
        let answers = shown.map(|(at, (state, count))| {
            let number = locale.quantity(count);
            let words = match state {
                RowState::Different => locale.label(Msg::Source("different", "khác nhau")).into(),
                RowState::Same => locale.label(Msg::Source("same", "giống nhau")).into(),
                alone => {
                    let words = facts.state_words(alone, locale);
                    let mut letters = words.chars();
                    let first = letters.next().into_iter().flat_map(char::to_lowercase);
                    first.chain(letters).collect::<String>()
                }
            };
            let quiet = state == RowState::Same || chosen.is_some_and(|only| only != state);
            let face = |part: Stateful<Div>| {
                part.gap(px(5.)).flex_shrink(1.).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(quiet, |words| words.text_color(rgb(theme.muted)))
                        .when(!quiet, |words| words.font_weight(FontWeight::SEMIBOLD))
                        .child(format!("{number} {words}")),
                )
            };
            let selector = format!("difference-kind-{at}");
            if several && kinds.contains(&state) {
                let id = ("difference-kind", at).into();
                let part = choose(id, format!("{number} {words}"), Some(state))
                    .aria_toggled(toggled(chosen == Some(state)))
                    .debug_selector(move || selector.clone());
                return face(crate::ui::form_controls::field::segment(
                    part,
                    theme,
                    chosen == Some(state),
                ));
            }
            let part = div()
                .id(("difference-count", at))
                .debug_selector(move || selector.clone())
                .flex()
                .items_center()
                .min_w_0()
                .px(px(6.));
            let left_out = state == RowState::Same && facts.left_out;
            face(part).when(left_out, |part| {
                let tip = locale.label(Msg::Source(
                    "The step leaves them out of the table",
                    "Bước này không đưa các hàng đó vào bảng",
                ));
                part.tooltip(rail::status_tip(theme, tip))
            })
        });
        let grouped = several && self.last_width >= 1280;
        let back = (several && (chosen.is_some() || grouped)).then(|| {
            let words = format!(
                "{} {}",
                locale.label(Msg::Source("All", "Tất cả")),
                locale.quantity(facts.rows.len())
            );
            crate::ui::form_controls::field::segment(
                choose("difference-all".into(), words.clone(), None),
                theme,
                chosen.is_none(),
            )
            .debug_selector(|| "difference-all".into())
            .flex_none()
            .child(words)
        });
        let answer = crate::ui::form_controls::field::segment_track(theme, div())
            .id("difference-answer")
            .debug_selector(|| "difference-answer".into())
            .role(Role::Group)
            .aria_label(facts.count_words(locale))
            .flex()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .children(back)
            .children(answers);
        Some(answer)
    }

    /// The way to the other of the two views, for the full view: it has no menu.
    pub(super) fn other_view(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let plain = self.plain_comparison;
        let (id, words) = if plain {
            (
                "result-view-differences",
                Msg::Source("Differences", "Chỗ khác nhau"),
            )
        } else {
            ("result-view-table", Msg::Source("Whole table", "Cả bảng"))
        };
        let words = self.locale.label(words);
        let button = Parts::new(theme, Density::Compact)
            .action(id, Button::Quiet, words)
            .debug_selector(move || id.into())
            .flex_none()
            .child(words);
        in_memory_run::pressed(button, cx, move |s, w, c| {
            s.plain_comparison = !plain;
            // The button has another name now. The rows have the keyboard.
            let results = s.results.as_ref();
            let rows = results.and_then(|results| {
                let full = results.table_view.as_ref()?;
                Some(match results.differences().filter(|_| plain) {
                    Some(shown) if shown.is_empty(c) => full.close.clone(),
                    Some(shown) => shown.focus_handle(c),
                    None => full.view.read(c).focus_handle(),
                })
            });
            if let Some(rows) = rows {
                w.focus(&rows, c);
            }
            c.notify();
        })
    }
}

#[cfg(test)]
#[path = "results_differences_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
impl Differences {
    pub(super) fn assert_text_values(&self, cx: &App) {
        let g = self.table.read(cx).delegate();
        let pair = &g.facts.pairs[0];
        for row in 0..43 {
            let raw = g.cell(row, pair.first);
            assert_eq!(g.value(row, pair.first, pair.apart), raw);
            assert_eq!(
                g.drawn(row, 0, Some(&|_, _| true)),
                Drawn::One(raw.to_owned())
            );
        }
    }
}
