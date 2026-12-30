//! What Compare tables found, read in pairs: a value of the first table over
//! the one of the second. Which values differ comes from the engine alone. Here
//! only the letters that make the difference are looked for, and only for the
//! rows on screen.
use super::{
    results_compare::{CompareRow, ResultsCompare, RowState},
    *,
};
use crate::ui::{
    KIT_SURFACE,
    parts::{Button, Density, Parts},
    rows::number_columns,
};
use gpui::{ElementId, HighlightStyle, Hsla, StyledText, UnderlineStyle};
use gpui_component::{
    ActiveTheme, Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_editor::workflow::typed_join::JoinCompare;
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{RunReport, Value},
};
use std::{cell::Cell, collections::HashSet, ops::Range, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

/// Two lines of text, and as much for the head: the name over what it holds.
const PAIR: f32 = 46.;
const NARROWEST: f32 = 80.;
const WIDEST: f32 = 260.;
/// The rows that say how wide a column has to be.
const MEASURED: usize = 40;
/// More of one cell is not looked at.
const LOOKED_AT: usize = 4_000;
const LETTER: f32 = 7.5;
/// The words that there is no difference.
const NONE: f32 = 72.;
/// What stays in front of a difference that is far inside a long text.
const BEFORE: usize = 8;

const EMPTY: Msg = Msg::Source("empty", "trống");

fn count_words(locale: Locale, count: usize, words: Msg) -> String {
    format!("{} {}", locale.quantity(count), locale.label(words))
}

const ONLY_IN: Msg = Msg::Source("Only in", "Chỉ có ở");

fn only_in(locale: Locale, table: &str) -> String {
    format!("{} {table}", locale.label(ONLY_IN))
}

/// One line, with no sign that could turn it around.
fn clean(text: &str) -> String {
    let shown = text.chars().take(LOOKED_AT).map(|c| match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => ' ',
        c => c,
    });
    shown.collect()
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

/// Brings a difference that is far to the right into a column of `room` letters.
fn reveal(text: &str, mark: Range<usize>, room: usize) -> (String, Range<usize>) {
    let before: Vec<_> = text[..mark.start].graphemes(true).collect();
    let inside = text[mark.clone()].graphemes(true).count();
    if before.len() <= BEFORE || before.len() + inside <= room {
        return (text.to_owned(), mark);
    }
    let kept = before[before.len() - BEFORE..].concat();
    let cut = mark.start - kept.len();
    let start = "…".len() + kept.len();
    (format!("…{}", &text[cut..]), start..start + mark.len())
}

struct Pair {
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
    grouped: bool,
}

/// Which numbers stand beside the two views.
#[derive(Clone, Copy, PartialEq)]
enum Counts {
    Every,
    /// Only the rows that are left out.
    Short,
    /// The line with the answer of the run has them.
    Said,
}

/// What the engine said about the rows, without a copy of any cell.
struct Facts {
    step: Id,
    tables: [SharedString; 2],
    keys: Vec<(usize, SharedString)>,
    pairs: Vec<Pair>,
    rows: Vec<CompareRow>,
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
                at,
                first: pair.first,
                second: pair.second,
                name: clean(&pair.name).into(),
                differ: compare.differing_rows(at).unwrap_or_default(),
                number: typed || columns.iter().all(|at| looks[*at]),
                grouped: typed
                    && !cells().any(|row| {
                        let cells = columns.iter().filter_map(|at| row.get(*at));
                        cells.into_iter().any(|cell| cell.contains(sign))
                    }),
            }
        });
        // A wide table begins with what one looks for. The columns that agree
        // everywhere follow, both in their own order.
        let mut pairs: Vec<_> = pairs.collect();
        pairs.sort_by_key(|pair| pair.differ == 0);
        Self {
            step: compare.step.clone(),
            tables: compare.tables.each_ref().map(|name| clean(name).into()),
            keys: compare.keys.iter().map(|&at| (at, name(at))).collect(),
            pairs,
            rows: (0..table.rows().len())
                .map_while(|row| compare.row(row))
                .collect(),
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
}

#[derive(Debug, PartialEq)]
enum Drawn {
    /// Both tables say this, or only one of them has the row.
    One(String),
    Two([Line; 2]),
}

struct Grid {
    report: Arc<RunReport>,
    output: usize,
    facts: Facts,
    /// Only the rows of this kind, by their place in the table.
    only: Option<(RowState, Vec<usize>)>,
    widths: Vec<f32>,
    locale: Locale,
}

/// What a column of the view shows.
enum Shows {
    Key(usize),
    /// Which line is of which table, or which table alone has the row.
    Table,
    Pair(usize),
}

impl Grid {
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
            Some(0) => Shows::Table,
            Some(at) => Shows::Pair(at - 1),
        }
    }

    fn value(&self, place: usize, column: usize, grouped: bool) -> String {
        let text = clean(self.cell(place, column));
        match grouped {
            true => self.locale.grouped(&text),
            false => text,
        }
    }

    /// `room` is how many letters the column holds. None: the values as the
    /// tables have them, for a screen reader.
    fn drawn(&self, place: usize, at: usize, room: Option<usize>) -> Drawn {
        let (Some(fact), Some(pair)) = (self.facts.rows.get(place), self.facts.pairs.get(at))
        else {
            return Drawn::One(String::new());
        };
        let grouped = pair.grouped && room.is_some();
        let first = || self.value(place, pair.first, grouped);
        let second = || self.value(place, pair.second, grouped);
        match fact.state {
            RowState::OnlyFirst => return Drawn::One(first()),
            RowState::OnlySecond => return Drawn::One(second()),
            _ => {}
        }
        let (first, second) = (first(), second());
        if fact.changed & (1 << pair.at) == 0 {
            // Equal for the engine, also where the letters are not: 1.0 and 1.
            return if first == second {
                Drawn::One(first)
            } else {
                Drawn::Two([first, second].map(|text| Line { text, mark: None }))
            };
        }
        let [one, two] = marks(&first, &second);
        Drawn::Two([(first, one), (second, two)].map(|(text, mark)| {
            let (text, mark) = match room {
                Some(room) => reveal(&text, mark, room),
                None => (text, mark),
            };
            Line {
                text,
                mark: Some(mark),
            }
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
        match self.shows(column) {
            Shows::Key(at) => {
                let (column, name) = &self.facts.keys[at];
                format!("{name}: {}", words(clean(self.cell(place, *column))))
            }
            Shows::Table => self.facts.state_words(fact.state, self.locale),
            Shows::Pair(at) => {
                let Some(pair) = self.facts.pairs.get(at) else {
                    return String::new();
                };
                let name = &pair.name;
                let differs = fact.changed & (1 << pair.at) != 0;
                match self.drawn(place, at, None) {
                    Drawn::One(text) if fact.state == RowState::Different => {
                        format!("{name}: {}, {}", words(text), say("the same", "giống nhau"))
                    }
                    Drawn::One(text) => format!("{name}: {}", words(text)),
                    Drawn::Two([first, second]) => {
                        let [one, two] = &self.facts.tables;
                        let (first, second) = (words(first.text), words(second.text));
                        let end = match differs {
                            true => say("different", "khác nhau"),
                            false => say("counts as the same", "được coi là giống nhau"),
                        };
                        format!("{name}: {one} {first}, {two} {second}, {end}")
                    }
                }
            }
        }
    }

    /// Two lines of a head: the name, and what is under it.
    fn head(&self, column: usize) -> (SharedString, String) {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi)).to_owned();
        match self.shows(column) {
            Shows::Key(at) => (self.facts.keys[at].1.clone(), say("matched by", "để ghép")),
            Shows::Table => (say("Table", "Bảng").into(), String::new()),
            Shows::Pair(at) => match self.facts.pairs.get(at) {
                // Nothing was compared, so nothing can be the same either.
                Some(pair) if self.facts.counts[0] + self.facts.counts[3] == 0 => {
                    (pair.name.clone(), String::new())
                }
                Some(pair) if pair.differ == 0 => {
                    (pair.name.clone(), say("none different", "không khác"))
                }
                Some(pair) => (
                    pair.name.clone(),
                    count_words(
                        self.locale,
                        pair.differ,
                        Msg::Source("different", "chỗ khác"),
                    ),
                ),
                None => Default::default(),
            },
        }
    }

    fn is_number(&self, column: usize) -> bool {
        match self.shows(column) {
            Shows::Pair(at) => self.facts.pairs.get(at).is_some_and(|pair| pair.number),
            _ => false,
        }
    }

    fn measure(&self) -> Vec<f32> {
        let letters = |text: &str| text.chars().count() as f32 * LETTER;
        let rows = self.facts.rows.len().min(MEASURED);
        let columns = 0..self.facts.keys.len() + 1 + self.facts.pairs.len();
        columns
            .map(|column| {
                let (name, under) = self.head(column);
                let head = letters(&name).max(letters(&under) * 0.92);
                let most = |columns: &[usize]| {
                    let cells = (0..rows).flat_map(|row| columns.iter().map(move |at| (row, *at)));
                    let cells = cells.map(|(row, at)| letters(self.cell(row, at)));
                    cells.fold(head, f32::max)
                };
                let (width, least) = match self.shows(column) {
                    Shows::Key(at) => (most(&[self.facts.keys[at].0]), 64.),
                    Shows::Table => {
                        let tables = self.facts.tables.iter().map(|name| letters(name));
                        // "Only in" stands on a line of its own over the name.
                        let kinds = self.facts.kinds();
                        let alone = kinds
                            .filter(|(state, _)| *state != RowState::Different)
                            .map(|(state, _)| match state {
                                RowState::Same => {
                                    letters(&self.facts.state_words(state, self.locale))
                                }
                                _ => letters(self.locale.label(ONLY_IN)),
                            });
                        return (tables.chain(alone).fold(head, f32::max) + 24.).clamp(64., 200.);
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

/// The letters that make the difference stand on a ground and on a line, so
/// they are seen without colour too.
fn marked(line: Line, warning: Hsla) -> StyledText {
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
        underline: Some(UnderlineStyle {
            thickness: px(1.5),
            color: Some(warning),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let mark = line.mark.filter(|mark| !mark.is_empty());
    StyledText::new(line.text).with_highlights(mark.into_iter().map(|mark| (mark, style)))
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
        let (name, _) = self.head(column);
        let made = Column::new(format!("difference-{column}"), name).width(px(self.widths[column]));
        // Which row it is, and which line is which, stay in sight.
        let made = match self.shows(column) {
            Shows::Pair(_) => made,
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
        let (name, under) = self.head(column);
        div()
            .debug_selector(move || format!("difference-head-{column}"))
            .w_full()
            .min_w_0()
            .when(self.is_number(column), Styled::text_right)
            .child(div().truncate().child(name))
            .when(!under.is_empty(), |head| {
                head.child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(metrics::CAPTION))
                        .text_color(cx.theme().muted_foreground)
                        .child(under),
                )
            })
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let state = self.facts.rows.get(self.place(row)).map(|fact| fact.state);
        let alone = matches!(state, Some(RowState::OnlyFirst | RowState::OnlySecond));
        div()
            .id(("difference-row", row))
            .debug_selector(move || format!("difference-row-{row}"))
            .when(alone, |row| row.bg(cx.theme().muted))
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
        let line = || div().w_full().min_w_0().truncate();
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
            Shows::Table => {
                let cell = cell.text_size(px(metrics::CAPTION));
                let named = |at: usize| {
                    line()
                        .text_ellipsis_middle()
                        .child(self.facts.tables[at].clone())
                };
                match state {
                    Some(RowState::Different) => cell.text_color(quiet).children([0, 1].map(named)),
                    Some(alone @ (RowState::OnlyFirst | RowState::OnlySecond)) => cell
                        .child(
                            line()
                                .text_color(quiet)
                                .child(self.locale.label(ONLY_IN).to_owned()),
                        )
                        .child(
                            named(usize::from(alone == RowState::OnlySecond))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    Some(state) => cell.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .line_clamp(2)
                            .line_height(px(metrics::CAPTION_LINE))
                            .child(self.facts.state_words(state, self.locale)),
                    ),
                    None => cell,
                }
            }
            Shows::Pair(at) => {
                let room = ((self.widths[column] - 24.) / LETTER) as usize;
                match self.drawn(place, at, Some(room)) {
                    Drawn::One(text) if text.trim().is_empty() => cell.child(empty(false)),
                    Drawn::One(text) => cell.child(
                        line()
                            // What agrees steps back behind what does not.
                            .when(state == Some(RowState::Different), |line| {
                                line.text_color(quiet)
                            })
                            .child(text),
                    ),
                    Drawn::Two(lines) => cell.children(lines.map(|one| {
                        let mark = one.mark.is_some();
                        if one.text.is_empty() {
                            empty(mark)
                        } else {
                            // The ground of the letters is drawn where the line
                            // begins, so a number is moved and not aligned.
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .when(number, |line| line.justify_end())
                                .when(!mark, |line| line.text_color(quiet))
                                .child(div().min_w_0().truncate().child(marked(one, warning)))
                        }
                    })),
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
    /// How wide it was drawn last.
    drawn: Rc<Cell<Pixels>>,
}

/// The Kit takes its selection keys from the state while it draws.
#[derive(IntoElement)]
struct KeyedGrid {
    table: Entity<TableState<Grid>>,
    view: Div,
}

impl RenderOnce for KeyedGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.table
            .update(cx, |table, _| table.col_selectable = true);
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
            locale,
        };
        grid.widths = grid.measure();
        let table = cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        Some(Self {
            table,
            drawn: Rc::default(),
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
        let table = self.table.read(cx);
        let widths = table.delegate().widths.iter().enumerate();
        widths
            .map(|(column, width)| table.col_width(column).map_or(*width, f32::from))
            .sum()
    }

    /// What all rows take with their head, or the words that there are none.
    pub(super) fn height(&self, cx: &App) -> f32 {
        let rows = self.table.read(cx).delegate().facts.rows.len();
        if rows == 0 {
            return NONE;
        }
        (rows + 1) as f32 * PAIR
    }

    /// Which two tables, and what makes two rows a pair.
    pub(super) fn caption(&self, locale: Locale, cx: &App) -> String {
        let facts = &self.table.read(cx).delegate().facts;
        let [first, second] = &facts.tables;
        let keys: Vec<_> = facts.keys.iter().map(|(_, name)| name.as_str()).collect();
        let keys = keys.join(", ");
        match locale {
            Locale::En => format!("{first} and {second}, matched by {keys}"),
            Locale::Vi => format!("{first} và {second}, ghép theo {keys}"),
        }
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

    pub(super) fn view(&self, name: &str, theme: Theme, cx: &App) -> AnyElement {
        let grid = self.table.read(cx).delegate();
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
                        Locale::En => format!("Pairs of rows compared: {same}, all the same."),
                        Locale::Vi => format!("Đã so sánh {same} cặp hàng, tất cả giống nhau."),
                    }
                }
            };
            return div()
                .id("differences-none")
                .debug_selector(|| "differences-none".into())
                .role(Role::Status)
                .aria_label(format!("{words}. {more}"))
                .p_4()
                .flex()
                .gap_2()
                .child(Icon::Check.glyph(theme.success).flex_none().mt(px(2.)))
                .child(
                    div()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(words))
                        .child(div().text_color(rgb(theme.muted)).child(more)),
                )
                .into_any_element();
        }
        let table = KitTable::new(&self.table)
            .with_size(px(PAIR))
            .header_row_height(px(PAIR))
            .bordered(false)
            .accessibility_label(name.to_owned());
        let view = div()
            .key_context(KIT_SURFACE)
            .size_full()
            .text_size(px(metrics::BODY))
            .child(table)
            .child(self.follow_width());
        KeyedGrid {
            table: self.table.clone(),
            view,
        }
        .into_any_element()
    }
}

impl Studio {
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
            .children(change)
    }

    /// Which rows, and in which view. Only a kind that the table holds is a
    /// button. What it does not hold is a number.
    pub(super) fn differences_bar(
        &self,
        differences: Option<&Differences>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let (notice, views, choices) =
            self.differences_parts(differences, Counts::Every, theme, cx);
        // The numbers stand beside the view, the choices have a line of their own.
        div()
            .debug_selector(|| "differences-bar".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(notice)
            .child(views)
            .children(choices)
    }

    /// The same beside the buttons for the table. The answer of the run stands
    /// above it, so only what that leaves out is said here.
    pub(super) fn differences_line(
        &self,
        differences: Option<&Differences>,
        said: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Option<Stateful<Div>>, Div) {
        let counts = if said { Counts::Said } else { Counts::Short };
        let (notice, views, choices) = self.differences_parts(differences, counts, theme, cx);
        let bar = div()
            .debug_selector(|| "differences-bar".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(views)
            .children(choices);
        (notice, bar)
    }

    fn differences_parts(
        &self,
        differences: Option<&Differences>,
        counts: Counts,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Option<Stateful<Div>>, Div, Option<Div>) {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let plain = self.plain_comparison;
        let views = [
            (
                "result-view-differences",
                say("Differences", "Chỗ khác nhau"),
                false,
            ),
            ("result-view-table", say("Table", "Bảng"), true),
        ];
        let views = views.map(|(id, words, to)| {
            let button = parts
                .segment(id, words, plain == to)
                .debug_selector(move || id.into())
                .flex_none();
            in_memory_run::pressed(button, cx, move |s, _, c| {
                s.plain_comparison = to;
                c.notify();
            })
        });
        let line = || div().flex().flex_wrap().items_center().min_w_0();
        let views = parts
            .segments("result-view", say("View", "Cách xem"))
            .flex_none()
            .children(views);
        let Some(differences) = differences.filter(|_| !plain) else {
            return (None, line().child(views), None);
        };
        let grid = differences.table.read(cx).delegate();
        let facts = &grid.facts;
        let chosen = grid.only.as_ref().map(|(state, _)| *state);
        let words = |state: RowState, count: usize| match state {
            RowState::Different => {
                count_words(locale, count, Msg::Source("different", "khác nhau"))
            }
            RowState::Same => count_words(locale, count, Msg::Source("same", "giống nhau")),
            alone => {
                let words = facts.state_words(alone, locale);
                let mut letters = words.chars();
                let first = letters.next().into_iter().flat_map(char::to_lowercase);
                let words: String = first.chain(letters).collect();
                format!("{} {words}", locale.quantity(count))
            }
        };
        let kinds: HashSet<_> = facts.kinds().map(|(state, _)| state as usize).collect();
        let choice = |id: ElementId, words: String, only: Option<RowState>| {
            let on = chosen == only;
            let button = parts
                .action(id, Button::Quiet, words.clone())
                .aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .px(px(10.))
                .when(on, |button| {
                    button
                        .bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                })
                .child(div().max_w(px(220.)).truncate().child(words));
            in_memory_run::pressed(button, cx, move |s, _, c| {
                if let Some(shown) = s.results.as_ref().and_then(|r| r.differences()) {
                    shown.choose(only, c);
                    c.notify();
                }
            })
        };
        let several = kinds.len() > 1;
        let all = several.then(|| {
            let all = say("All", "Tất cả");
            let words = format!("{all} {}", locale.quantity(facts.rows.len()));
            choice("difference-all".into(), words, None).debug_selector(|| "difference-all".into())
        });
        let mut quiet = Vec::new();
        let mut buttons = Vec::new();
        for (at, (state, count)) in STATES.into_iter().zip(facts.counts).enumerate() {
            if several && kinds.contains(&(state as usize)) {
                buttons.push(
                    choice(
                        ("difference-kind", at).into(),
                        words(state, count),
                        Some(state),
                    )
                    .debug_selector(move || format!("difference-kind-{at}")),
                );
            } else if state == RowState::Same && facts.left_out {
                if count > 0 {
                    let left_out = say("left out", "không liệt kê");
                    quiet.push(format!("{}, {left_out}", words(state, count)));
                }
            } else if counts == Counts::Every {
                quiet.push(words(state, count));
            }
        }
        // Without a row the words in the table's place say it all, and without
        // a pair the words on top.
        let unmatched = facts.unmatched();
        if facts.rows.is_empty() || unmatched || counts == Counts::Said {
            quiet.clear();
        }
        let notice = unmatched.then(|| self.unmatched_notice(facts, theme, cx));
        let quiet = quiet.join(" · ");
        let views = line().gap_3().child(views).when(!quiet.is_empty(), |bar| {
            bar.child(
                div()
                    .id("difference-counts")
                    .debug_selector(|| "difference-counts".into())
                    .role(Role::Label)
                    .aria_label(quiet.clone())
                    .when(counts == Counts::Every, |line| {
                        line.flex_1().min_w(px(160.))
                    })
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(metrics::CAPTION_LINE))
                    .text_color(rgb(theme.muted))
                    .child(quiet),
            )
        });
        let choices = several.then(|| line().gap_1().children(all).children(buttons));
        (notice, views, choices)
    }
}

#[cfg(test)]
#[path = "results_differences_test.rs"]
mod tests;
