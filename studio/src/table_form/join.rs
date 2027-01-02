//! Join: two tables, the columns whose cells belong together, what happens to a
//! row with no match or with several, and the columns to add.
use super::*;
#[path = "compare.rs"]
pub(super) mod compare;
use crate::ui::parts::{Density, Parts};
use compare::CompareForm;
use lensweft_editor::{
    Input,
    workflow::{
        column_identity::{
            authoring_provider::{JoinConsumerVisit, JoinSourceLease, TypedJoinApplyIssue},
            saved::join_options,
        },
        typed_join::{
            JoinCompare, JoinPair, MAX_JOIN_PAIRS, RowsAlone, SeveralPartners, TypedJoin,
            TypedJoinError, TypedJoinIssue, saved_typed_join,
        },
        typed_table::CellCompare,
    },
};
use rules::{reading_words, readings};
use tabular_authoring::AttachedTabularMetadata;
use view::{Choices, Pick, problem_line};

/// The blocks of the settings above the first pair.
const BEFORE_PAIRS: usize = 2;
/// What Apply changes in a step of version 1.
const OLDER: Msg = Msg::Source(
    "This step was made with an older version. After Apply, an empty cell matches nothing, a value may repeat in the first table, and the second result has the rows of the first table with their own columns.",
    "Bước này được tạo bằng phiên bản cũ. Sau khi áp dụng, ô trống không khớp với gì, giá trị có thể lặp lại ở bảng đầu, và kết quả thứ hai có các hàng của bảng đầu với chính các cột của nó.",
);
const TEXT: JoinCompare = JoinCompare::Text {
    ignore_case: false,
    ignore_spaces: true,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

pub(super) const NAME: Msg = Msg::Source("Join tables", "Nối bảng");
pub(super) const GIVES: [Gives; 2] = [
    Gives {
        label: Msg::Source("Name for the result", "Tên của kết quả"),
        name: Msg::Source("Joined rows", "Hàng đã nối"),
    },
    Gives {
        label: Msg::Source(
            "Name for the rows with no match",
            "Tên của các hàng không khớp",
        ),
        name: Msg::Source("Rows with no match", "Hàng không khớp"),
    },
];
/// Said beside the settings as long as there is nothing to compare.
pub(super) const CHOOSE_PAIR: Msg = Msg::Source(
    "Choose the two columns that belong together to see the rows here.",
    "Chọn hai cột thuộc về nhau để xem các hàng ở đây.",
);
/// `Failure::DuplicateKey`, with the setting that answers it.
pub(super) const SEVERAL: Msg = Msg::Source(
    "A row matches several rows of the second table, and the step would stop there. Under \"When several rows match\", choose the first one or all of them.",
    "Có hàng khớp nhiều hàng của bảng thứ hai, và bước sẽ dừng ở đó. Ở mục \"Khi nhiều hàng khớp\", hãy chọn hàng đầu tiên hoặc tất cả.",
);
pub(super) const SAME_NAME: Msg = Msg::Source(
    "Both tables have a column with the same name. Choose which columns to add.",
    "Hai bảng có cột trùng tên. Hãy chọn các cột cần thêm.",
);

const LOST: Msg = Msg::Source(
    "The second table no longer has a column that is to be added. Take away its tick:",
    "Bảng thứ hai không còn cột cần thêm. Hãy bỏ dấu chọn của cột:",
);

/// The controls of a pair that open a list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::studio) enum PairPart {
    /// The column of the first or the second table.
    Column(usize),
    /// How the cells of the first or the second column are read.
    Reading(usize),
}

pub(super) struct Side {
    pub(super) name: String,
    /// The columns that can be compared.
    pub(super) columns: Vec<Column>,
}

pub(super) struct PairRow {
    /// Stays the same when other pairs go, for the ids of the controls.
    key: usize,
    pub(super) columns: [Option<ColumnRef>; 2],
    /// Said of a column that is not among those of its table.
    pub(super) missing: [Option<String>; 2],
    pub(super) compare: JoinCompare,
    /// Why these two columns stand here before the user chose any.
    pub(super) found: Option<pairs::Found>,
    /// Columns, readings, spaces, Remove, NFC and leading zeros.
    focus: [FocusHandle; 8],
    details: Option<(bool, FocusHandle)>,
}

/// A column of the second table that can be added.
pub(super) struct Added {
    reference: ColumnRef,
    caption: String,
    pub(super) on: bool,
    /// Saved with the step, and not in the table any more.
    pub(super) lost: bool,
    focus: FocusHandle,
}

/// Which table each column of the result is from.
pub(super) struct Origins {
    tables: [String; 2],
    added: Vec<String>,
}

impl Origins {
    pub(super) fn table_of(&self, column: &str) -> String {
        let second = self.added.iter().any(|name| name == column);
        self.tables[usize::from(second)].clone()
    }
}

pub(super) struct Join {
    /// The step was saved by version 1, which compares in another way.
    older: bool,
    /// The tables that can come in, with their names.
    tables: Vec<(Id, String)>,
    /// A saved step keeps the tables that it has.
    fixed: bool,
    sources: [Id; 2],
    /// Other tables that the user chose. They are read right after the change.
    pub(super) wanted: Option<[Id; 2]>,
    pub(super) sides: [Side; 2],
    authority: Option<JoinAuthority>,
    pub(super) comparison: Option<CompareForm>,
    pair_edited: bool,
    pub(super) pairs: Vec<PairRow>,
    next_key: usize,
    /// The cells were not looked at yet for the first pair.
    guesses: bool,
    /// The user said which columns to add. Nothing found later changes that.
    columns_by_user: bool,
    pub(super) alone: RowsAlone,
    pub(super) several: SeveralPartners,
    pub(super) policy_counts: Option<[usize; 2]>,
    policy_open: bool,
    policy_focus: FocusHandle,
    /// Whether only some columns are added.
    pub(super) chooses: bool,
    pub(super) added: Vec<Added>,
    source_focus: [FocusHandle; 2],
    pub(super) add_focus: FocusHandle,
    alone_focus: [FocusHandle; 2],
    several_focus: [FocusHandle; 3],
    columns_focus: [FocusHandle; 2],
}

/// Two tables and the right to use their columns in one edit.
struct TwoTables {
    sides: [Side; 2],
    added: Vec<(ColumnRef, String)>,
    authority: JoinAuthority,
}

struct JoinAuthority {
    visit: JoinConsumerVisit,
    lease: JoinSourceLease,
}

fn new_stop(cx: &mut Context<Studio>) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

fn is_number(kind: Option<Scalar>) -> bool {
    kind == Some(Scalar::Integer)
}

/// Whether two readings have the same kind of value.
fn alike(one: CellCompare, other: CellCompare) -> bool {
    one.variable_type() == other.variable_type()
}

impl PairRow {
    fn new(key: usize, cx: &mut Context<Studio>) -> Self {
        Self {
            key,
            columns: [None, None],
            missing: [None, None],
            compare: TEXT,
            found: None,
            focus: std::array::from_fn(|_| new_stop(cx)),
            details: None,
        }
    }

    fn enable_details(&mut self, cx: &mut Context<Studio>) {
        self.details = Some((
            self.compare != TEXT
                && !matches!(
                    self.compare,
                    JoinCompare::Text {
                        ignore_case: false,
                        ignore_spaces: false,
                        normalize_nfc: false,
                        ignore_leading_zeros: false,
                    }
                ),
            new_stop(cx),
        ));
    }

    fn comparison_stops(&self, remove: bool, key: bool) -> Vec<FocusHandle> {
        let mut stops = self.focus[..2].to_vec();
        if let Some((open, focus)) = &self.details {
            stops.push(focus.clone());
            if remove {
                stops.push(self.focus[5].clone());
            }
            if *open {
                let second = if self.reads_text() { 4 } else { 3 };
                stops.extend([self.focus[2].clone(), self.focus[second].clone()]);
                if key && self.reads_text() {
                    stops.extend_from_slice(&self.focus[6..]);
                }
            }
        }
        stops
    }

    fn kinds(&self, sides: &[Side; 2]) -> [Option<Scalar>; 2] {
        std::array::from_fn(|side| {
            let columns = &sides[side].columns;
            Column::find(columns, self.columns[side].as_ref()).map(|at| columns[at].kind)
        })
    }

    /// The ways to read the column of this side. The second one has the kind of
    /// value of the first.
    fn ways(&self, side: usize, sides: &[Side; 2]) -> Vec<CellCompare> {
        let kinds = self.kinds(sides);
        let mut ways = readings(kinds[side].unwrap_or(Scalar::Text));
        if side == 0 && is_number(kinds[1]) {
            ways.retain(|way| matches!(way, CellCompare::Number(_)));
        }
        if side == 1 {
            let first = self.compare.sides()[0];
            ways.retain(|way| alike(*way, first));
        }
        ways
    }

    fn read(&mut self, side: usize, way: CellCompare, sides: &[Side; 2]) {
        let now = self.compare.sides();
        let spaces = !matches!(
            self.compare,
            JoinCompare::Text {
                ignore_spaces: false,
                ..
            }
        );
        let other = match side {
            // The second column is read like the first until the user says more.
            0 if is_number(self.kinds(sides)[1]) => readings(Scalar::Integer)[0],
            0 if alike(now[1], way) && now[0] != now[1] => now[1],
            0 => way,
            _ => now[0],
        };
        let (left, right) = if side == 0 {
            (way, other)
        } else {
            (other, way)
        };
        self.compare = match (left, right) {
            (CellCompare::Number(left), CellCompare::Number(right)) => {
                JoinCompare::Number { left, right }
            }
            (CellCompare::Date(left), CellCompare::Date(right)) => {
                JoinCompare::Date { left, right }
            }
            (CellCompare::Text { ignore_case }, _) => {
                let (normalize_nfc, ignore_leading_zeros) = match self.compare {
                    JoinCompare::Text {
                        normalize_nfc,
                        ignore_leading_zeros,
                        ..
                    } => (normalize_nfc, ignore_leading_zeros),
                    _ => (false, false),
                };
                JoinCompare::Text {
                    ignore_case,
                    ignore_spaces: spaces,
                    normalize_nfc,
                    ignore_leading_zeros,
                }
            }
            _ => return,
        };
    }

    fn choose(&mut self, side: usize, column: &Column, sides: &[Side; 2]) {
        self.columns[side] = Some(column.reference.clone());
        self.missing[side] = None;
        self.found = None;
        // A whole number is only read as one.
        for side in [0, 1] {
            let ways = self.ways(side, sides);
            let now = self.compare.sides()[side];
            if !ways.contains(&now)
                && let Some(way) = ways.first()
            {
                self.read(side, *way, sides);
            }
        }
    }

    fn reads_text(&self) -> bool {
        matches!(self.compare, JoinCompare::Text { .. })
    }

    /// Everything of this pair that takes the keyboard, in the order it shows.
    fn stops(&self) -> Vec<FocusHandle> {
        let [left, right, first, second, spaces, remove, ..] = self.focus.clone();
        let last = if self.reads_text() { spaces } else { second };
        vec![left, right, remove, first, last]
    }
}

impl Join {
    fn from_tables(
        sources: [Id; 2],
        tables: Vec<(Id, String)>,
        fixed: bool,
        sides: [Side; 2],
        authority: Option<JoinAuthority>,
        added: Vec<Added>,
        cx: &mut Context<Studio>,
    ) -> Self {
        Self {
            older: false,
            tables,
            fixed,
            sources,
            wanted: None,
            sides,
            authority,
            comparison: None,
            pair_edited: false,
            pairs: Vec::new(),
            next_key: 0,
            guesses: false,
            columns_by_user: false,
            alone: RowsAlone::Keep,
            several: SeveralPartners::Refuse,
            chooses: false,
            added,
            source_focus: std::array::from_fn(|_| new_stop(cx)),
            add_focus: new_stop(cx),
            alone_focus: std::array::from_fn(|_| new_stop(cx)),
            policy_counts: None,
            policy_open: false,
            policy_focus: new_stop(cx),
            several_focus: std::array::from_fn(|_| new_stop(cx)),
            columns_focus: std::array::from_fn(|_| new_stop(cx)),
        }
    }

    pub(super) fn sources(&self) -> [&Id; 2] {
        self.sources.each_ref()
    }

    pub(super) fn preview_names(&self) -> [String; 2] {
        self.sides.each_ref().map(|side| side.name.clone())
    }

    pub(super) fn preview_keys(&self) -> Option<[String; 2]> {
        let pair = self.pairs.first()?;
        let name = |side: usize| {
            let columns = &self.sides[side].columns;
            let at = Column::find(columns, pair.columns[side].as_ref())?;
            Some(columns[at].caption.clone())
        };
        Some([name(0)?, name(1)?])
    }

    /// The tables, the heading of the pairs, each pair, one more pair, no
    /// match, several matches, the columns to add, each column.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        if let Some(compare) = &self.comparison {
            return self.compare_blocks(compare, cx);
        }
        let sources = if self.fixed {
            Vec::new()
        } else {
            self.source_focus.to_vec()
        };
        let columns = self.offered().filter(|_| self.chooses);
        let columns = columns.map(|(_, one)| vec![one.focus.clone()]);
        [sources, Vec::new()]
            .into_iter()
            .chain(self.pairs.iter().map(PairRow::stops))
            .chain([
                vec![self.add_focus.clone()],
                {
                    let mut stops = vec![self.policy_focus.clone()];
                    if self.shows_policy(0) {
                        stops.extend(self.alone_focus.iter().cloned());
                    }
                    stops
                },
                if self.shows_policy(1) {
                    self.several_focus.to_vec()
                } else {
                    Vec::new()
                },
                self.columns_focus.to_vec(),
            ])
            // Each one alone, so that the keyboard brings it into view.
            .chain(columns)
            .collect()
    }

    pub(super) fn part_focus(&self, key: usize, part: PairPart) -> Option<FocusHandle> {
        let pair = self.all_pairs().find(|pair| pair.key == key)?;
        let at = match part {
            PairPart::Column(side) => side,
            PairPart::Reading(side) => 2 + side,
        };
        pair.focus.get(at).cloned()
    }

    fn shows_policy(&self, index: usize) -> bool {
        self.policy_open || self.policy_counts.is_some_and(|counts| counts[index] > 0)
    }

    pub(super) fn open_policies(&mut self) {
        self.policy_open = true;
    }

    pub(super) fn source_focus(&self, at: usize) -> Option<FocusHandle> {
        self.source_focus.get(at).cloned()
    }

    pub(super) fn columns_focus(&self) -> FocusHandle {
        self.columns_focus[1].clone()
    }

    /// The first column that is not chosen, a column of the second table that is
    /// in another pair already, or the first column.
    pub(super) fn wrong_part(&self, at: usize) -> Option<FocusHandle> {
        let pair = self.all_pairs().nth(at)?;
        let open = |side: usize| pair.columns[side].is_none() || pair.missing[side].is_some();
        let mut others = self
            .pairs
            .iter()
            .filter(|other| other.key != pair.key && at < self.pairs.len());
        let second = pair.columns[1].as_ref();
        let twice = second.is_some_and(|one| {
            others.any(|other| {
                let mut other = other.columns[1].iter();
                other.any(|other| other.same_column(one))
            })
        });
        Some(pair.focus[usize::from(!open(0) && (open(1) || twice))].clone())
    }

    pub(super) fn first_focus(&self) -> Option<FocusHandle> {
        if self.comparison.is_some() {
            return self.source_focus(0);
        }
        self.wrong_part(0)
    }

    pub(super) fn authority(&self) -> Option<(&JoinConsumerVisit, &JoinSourceLease)> {
        let known = self.authority.as_ref()?;
        Some((&known.visit, &known.lease))
    }

    pub(super) fn holds(
        &self,
        attached: &AttachedTabularMetadata,
        draft: &WorkflowDraft,
        session: &Rc<()>,
    ) -> bool {
        let known = &attached.attachment;
        match self.authority() {
            Some((visit, lease)) => known.join_schemas(draft, session, visit, lease).is_ok(),
            // An unavailable saved source can still be repaired in its
            // selector. Staging always requires a live two-table lease.
            None => self.comparison.is_some(),
        }
    }

    pub(super) fn retire(&self, attached: &mut AttachedTabularMetadata) {
        if let Some((visit, _)) = self.authority() {
            attached.attachment.revoke_join_visit(visit);
        }
    }

    fn pair_mut(&mut self, key: usize) -> Option<&mut PairRow> {
        Self::lookup_pair_mut(&mut self.pairs, &mut self.comparison, key)
    }

    fn add_pair(&mut self, cx: &mut Context<Studio>) -> FocusHandle {
        let pair = PairRow::new(self.next_key, cx);
        let first = pair.focus[0].clone();
        self.next_key += 1;
        self.pairs.push(pair);
        first
    }

    /// Start again with the columns of these tables. Which of them belong
    /// together is found in the cells, as soon as those are there.
    fn begin(&mut self, cx: &mut Context<Studio>) {
        self.pairs.clear();
        self.policy_counts = None;
        self.add_pair(cx);
        self.guesses = true;
        self.columns_by_user = false;
        self.leave_out_taken();
    }

    /// A name that is there already cannot be added again.
    fn leave_out_taken(&mut self) {
        let taken: Vec<_> = self.sides[0].columns.iter().map(|c| &c.caption).collect();
        for one in &mut self.added {
            one.on = !taken.contains(&&one.caption);
        }
        let left_out = self.offered().any(|(_, one)| !one.on);
        self.chooses = left_out;
    }

    /// Whether the cells still have to say which columns belong together. Not
    /// after the user began to choose.
    pub(super) fn guesses(&self) -> bool {
        let [pair] = self.pairs.as_slice() else {
            return false;
        };
        self.guesses && pair.compare == TEXT && pair.columns.iter().all(Option::is_none)
    }

    /// Settings that any two tables allow. They are only for reading both.
    pub(super) fn probe(&self) -> Option<TypedJoin> {
        let text = |side: &Side| {
            let mut columns = side.columns.iter();
            let text = columns.find(|column| column.kind == Scalar::Text)?;
            Some(text.reference.clone())
        };
        let [left, right] = &self.sides;
        Some(TypedJoin {
            pairs: vec![JoinPair {
                left: text(left)?,
                right: text(right)?,
                compare: TEXT,
            }],
            alone: RowsAlone::Keep,
            several: SeveralPartners::First,
            columns: Some(Vec::new()),
        })
    }

    /// The cells were looked at.
    pub(super) fn guessed(&mut self, found: Option<pairs::Found>) {
        let open = self.guesses();
        self.guesses = false;
        let Some(found) = found.filter(|_| open) else {
            return;
        };
        let at = |side: usize| {
            let mut columns = self.sides[side].columns.iter();
            columns.position(|column| column.caption == found.names[side])
        };
        let (Some(left), Some(right)) = (at(0), at(1)) else {
            return;
        };
        let pair = &mut self.pairs[0];
        for (side, at) in [left, right].into_iter().enumerate() {
            pair.choose(side, &self.sides[side].columns[at], &self.sides);
        }
        if let JoinCompare::Text { ignore_case, .. } = &mut pair.compare {
            *ignore_case = found.ignore_case;
        }
        pair.found = Some(found);
        if self.columns_by_user {
            self.pairs_changed();
        } else {
            self.leave_out_taken();
        }
    }

    /// Another pair was chosen. A column that is in no pair any more can have the
    /// name of one in the first table. Then "All" would only be refused, so the
    /// form shows which columns it leaves out.
    fn pairs_changed(&mut self) {
        self.chooses |= !self.names_twice().is_empty();
    }

    fn is_key(&self, column: &ColumnRef) -> bool {
        let mut keys = self
            .pairs
            .iter()
            .filter_map(|pair| pair.columns[1].as_ref());
        keys.any(|key| key.same_column(column))
    }

    /// The columns to choose from. That of a pair is in the result already,
    /// under the name that the first table gives it.
    fn offered(&self) -> impl Iterator<Item = (usize, &Added)> {
        let all = self.added.iter().enumerate();
        all.filter(|(_, one)| !self.is_key(&one.reference))
    }

    /// The names that the result would have twice.
    pub(super) fn names_twice(&self) -> Vec<&str> {
        let first = &self.sides[0].columns;
        let added = self.offered().filter(|(_, one)| !self.chooses || one.on);
        let twice = added.filter(|(_, one)| first.iter().any(|c| c.caption == one.caption));
        twice.map(|(_, one)| one.caption.as_str()).collect()
    }

    pub(super) fn origins(&self) -> Origins {
        let added = self.offered().filter(|(_, one)| !self.chooses || one.on);
        let sides = self.sides.each_ref();
        Origins {
            tables: sides.map(|side| side.name.clone()),
            added: added.map(|(_, one)| one.caption.clone()).collect(),
        }
    }

    /// The chosen columns that the second table does not have any more.
    pub(super) fn names_lost(&self) -> Vec<&str> {
        let added = self.offered().filter(|(_, one)| self.chooses && one.on);
        let lost = added.filter(|(_, one)| one.lost);
        // The name alone, where the box says that the column is not found.
        lost.map(|(_, one)| one.reference.saved_name().unwrap_or(&one.caption))
            .collect()
    }

    pub(super) fn config(&self, locale: Locale) -> Result<TypedJoin, Problem> {
        let mut pairs = Vec::with_capacity(self.pairs.len());
        for (at, row) in self.pairs.iter().enumerate() {
            let wrong = || Problem {
                at: Spot::Item(at),
                words: locale.label(CHOOSE_COLUMN),
            };
            let live = |side: usize| {
                let column = row.columns[side].as_ref();
                Column::find(&self.sides[side].columns, column).and(column.cloned())
            };
            let (Some(left), Some(right)) = (live(0), live(1)) else {
                return Err(wrong());
            };
            pairs.push(JoinPair {
                left,
                right,
                compare: row.compare,
            });
        }
        let columns = self.chooses.then(|| {
            let on = self.offered().filter(|(_, one)| one.on);
            on.map(|(_, one)| one.reference.clone()).collect()
        });
        if !self.names_lost().is_empty() {
            return Err(Problem {
                at: Spot::Columns,
                words: locale.label(LOST),
            });
        }
        if !self.names_twice().is_empty() {
            return Err(Problem {
                at: Spot::Columns,
                words: locale.label(SAME_NAME),
            });
        }
        Ok(TypedJoin {
            pairs,
            alone: self.alone,
            several: self.several,
            columns,
        })
    }

    pub(super) fn refused(&self, issue: TypedJoinApplyIssue, locale: Locale) -> Problem {
        match issue {
            TypedJoinApplyIssue::Config(error) => self.config_problem(error, locale),
            _ => Problem::form(STALE, locale),
        }
    }

    /// What the program found, in words that say what to do.
    fn config_problem(&self, error: TypedJoinError, locale: Locale) -> Problem {
        use TypedJoinIssue as E;

        let item = error.at.map_or(Spot::Form, Spot::Item);
        let (at, words) = match error.issue {
            E::Left(_) | E::Right(_) => (
                item,
                Msg::Source(
                    "These columns cannot be compared like that. Choose them again.",
                    "Không so sánh được các cột theo cách này. Hãy chọn lại.",
                ),
            ),
            E::Repeated => (
                item,
                Msg::Source(
                    "This column of the second table is in another pair already.",
                    "Cột này của bảng thứ hai đã có trong cặp khác.",
                ),
            ),
            E::Count if self.pairs.is_empty() => (
                Spot::Form,
                Msg::Source(
                    "Add at least one pair of columns.",
                    "Thêm ít nhất một cặp cột.",
                ),
            ),
            E::Count if self.pairs.len() > MAX_JOIN_PAIRS => (
                Spot::Form,
                Msg::Source(
                    "One step has at most 8 pairs. Remove some of them.",
                    "Một bước có tối đa 8 cặp. Hãy bỏ bớt.",
                ),
            ),
            E::Added(_) | E::Count => (
                Spot::Columns,
                Msg::Source(
                    "Choose the columns to add again.",
                    "Hãy chọn lại các cột cần thêm.",
                ),
            ),
            E::SameName => (Spot::Columns, SAME_NAME),
            E::TooLarge => (
                Spot::Columns,
                Msg::Source(
                    "These settings are too long to save. Add fewer columns.",
                    "Các cài đặt quá dài để lưu. Hãy thêm ít cột hơn.",
                ),
            ),
            E::Destination => (Spot::Result(0), RESULT_GONE),
            _ => (Spot::Form, STALE),
        };
        Problem {
            at,
            words: locale.label(words),
        }
    }
}

/// The step in the words of version 2, and whether it was of version 1. That one
/// compares every text as it is, leaves a row with no match out and stops where
/// several rows match. What version 2 has no setting for is told by `OLDER`.
pub(super) fn saved_join(node: &CatalogAction) -> Option<(TypedJoin, bool)> {
    if let Some(join) = saved_typed_join(node) {
        return Some((join, false));
    }
    let options = join_options(node)?;
    let pairs = options.paired_keys().map(|(left, right)| JoinPair {
        left: left.clone(),
        right: right.clone(),
        compare: JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: false,
            normalize_nfc: false,
            ignore_leading_zeros: false,
        },
    });
    let join = TypedJoin {
        pairs: pairs.collect(),
        alone: RowsAlone::LeaveOut,
        several: SeveralPartners::Refuse,
        columns: None,
    };
    Some((join, true))
}

impl Studio {
    /// Open the form for a new step that can read these tables.
    pub(in crate::studio) fn open_join_form(
        &mut self,
        offer: &Rc<Offer>,
        sources: [Id; 2],
        tables: Vec<(Id, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut join) = self.new_join(sources, tables, false, cx) else {
            self.table_form_refused(offer.locale, cx);
            return;
        };
        join.begin(cx);
        self.show_table_form(
            Place::of(offer),
            Kind::Join(Box::new(join)),
            None,
            window,
            cx,
        );
    }

    /// Open the form for the saved step that the popup was opened for.
    pub(in crate::studio) fn reopen_join(
        &mut self,
        node: &CatalogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = |key: &str| match node.bindings().inputs.get(key)? {
            Input::Variable(id) => Some(id.clone()),
            _ => None,
        };
        let (Some(left), Some(right), Some((saved, older))) =
            (table("left"), table("right"), saved_join(node))
        else {
            return;
        };
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let locale = picker.filter.locale;
        let Some(offer) = self.join_offer_for(left.clone(), picker, cx) else {
            return;
        };
        let Some(mut join) = self.new_join([left, right], Vec::new(), true, cx) else {
            self.table_form_refused(locale, cx);
            return;
        };
        join.older = older;
        join.alone = saved.alone;
        join.several = saved.several;
        self.show_saved_pairs(&mut join, saved.pairs, locale, cx);
        self.show_saved_columns(&mut join, saved.columns, locale, cx);
        self.show_table_form(
            Place::of(&offer),
            Kind::Join(Box::new(join)),
            Some(node),
            window,
            cx,
        );
    }

    fn new_join(
        &mut self,
        sources: [Id; 2],
        tables: Vec<(Id, String)>,
        fixed: bool,
        cx: &mut Context<Self>,
    ) -> Option<Join> {
        let two = self.visit_two_tables(&sources)?;
        Some(Join::from_tables(
            sources,
            tables,
            fixed,
            two.sides,
            Some(two.authority),
            columns_to_add(two.added, cx),
            cx,
        ))
    }

    fn visit_two_tables(&mut self, sources: &[Id; 2]) -> Option<TwoTables> {
        let draft = self.document.editable()?;
        let [left, right] = sources.each_ref();
        let names = [
            predicate_picker::source_caption(draft, left)?,
            predicate_picker::source_caption(draft, right)?,
        ];
        let draft = draft.workflow_draft();
        let session = &self.document_session;
        let known = &mut self.tabular_metadata.as_mut()?.attachment;
        let visit = known.begin_join_visit(draft, session, [left, right]).ok()?;
        let lease = known.join_source_lease(draft, session, &visit).ok()?;
        let schemas = known.join_schemas(draft, session, &visit, &lease).ok()?;
        let added = schemas[1].listed_column_choices().ok()?;
        let added = added
            .iter()
            .map(|c| (c.reference().clone(), c.caption().to_owned()));
        let added = added.collect();
        let mut sides = Vec::with_capacity(2);
        for (name, schema) in names.into_iter().zip(&schemas) {
            let columns = Column::all(&schema.typed_column_choices().ok()?);
            sides.push(Side { name, columns });
        }
        drop(schemas);
        Some(TwoTables {
            sides: sides.try_into().ok()?,
            added,
            authority: JoinAuthority { visit, lease },
        })
    }

    /// The user chose other tables, so the columns start again.
    pub(super) fn read_wanted_tables(&mut self, cx: &mut Context<Self>) {
        let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
        let Some(join) = form.and_then(TableForm::join_mut) else {
            return;
        };
        let Some(wanted) = join.wanted.take() else {
            return;
        };
        let locale = self.locale;
        let comparing = join.comparison.is_some();
        let (sides, authority, added, unavailable) = match self.visit_two_tables(&wanted) {
            Some(two) => (two.sides, Some(two.authority), two.added, [None; 2]),
            None if comparing => {
                let (sides, unavailable) = self.unavailable_compare_sources(&wanted, locale);
                (sides, None, Vec::new(), unavailable)
            }
            None => {
                self.table_form_refused(locale, cx);
                return;
            }
        };
        let results = self
            .document
            .editable()
            .map(|draft| predicate_picker::result_tables(draft, &wanted));
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        for field in &mut form.result {
            field.variable = field.variable.take().filter(|id| !wanted.contains(id));
        }
        form.results = results.unwrap_or_default();
        let Some(join) = form.join_mut() else { return };
        join.sources = wanted;
        let previous = std::mem::replace(&mut join.sides, sides);
        join.authority = authority;
        if let Some(compare) = &mut join.comparison {
            compare.unavailable = unavailable;
            join.on_compared_sources(previous, locale, cx);
        } else {
            join.added = columns_to_add(added, cx);
            join.begin(cx);
        }
    }

    /// The pairs as they were saved. A column that is not there any more keeps
    /// its old name, and nothing else is put in its place.
    fn show_saved_pairs(
        &self,
        join: &mut Join,
        pairs: Vec<JoinPair>,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        let saved = |side: fn(&JoinPair) -> &ColumnRef| pairs.iter().map(side).cloned().collect();
        let sides = [saved(|pair| &pair.left), saved(|pair| &pair.right)];
        let mut found = sides.map(|side| self.present_columns(side));
        for (at, pair) in pairs.iter().enumerate() {
            let mut row = PairRow::new(join.next_key, cx);
            join.next_key += 1;
            row.compare = pair.compare;
            for (side, (columns, ambiguous)) in found.iter_mut().enumerate() {
                let offered = &join.sides[side].columns;
                let column = columns[at].clone();
                if Column::find(offered, Some(&column)).is_none() {
                    row.missing[side] = Some(column_label(&[], ambiguous, &column, locale));
                }
                row.columns[side] = Some(column);
            }
            join.pairs.push(row);
        }
    }

    /// The columns to add as they were saved, then those that can be added.
    fn show_saved_columns(
        &self,
        join: &mut Join,
        columns: Option<Vec<ColumnRef>>,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        let Some(columns) = columns else { return };
        let (columns, ambiguous) = self.present_columns(columns);
        join.chooses = true;
        let mut rest = std::mem::take(&mut join.added);
        for column in columns {
            let at = rest
                .iter()
                .position(|one| one.reference.same_column(&column));
            let mut one = match at {
                Some(at) => rest.remove(at),
                None => Added {
                    caption: column_label(&[], &ambiguous, &column, locale),
                    reference: column,
                    on: true,
                    lost: true,
                    focus: new_stop(cx),
                },
            };
            one.on = true;
            join.added.push(one);
        }
        for one in &mut rest {
            one.on = false;
        }
        join.added.extend(rest);
    }

    /// The blocks of the settings, one for each of `Join::blocks`.
    pub(super) fn join_settings(
        &self,
        form: &TableForm,
        join: &Join,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        if let Some(compare) = &join.comparison {
            return self.compare_settings(form, join, compare, parts, cx);
        }
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let heading = effect::settings(form, theme).unwrap_or_else(div);
        let pairs = join.pairs.iter().enumerate();
        let pairs = pairs.map(|(at, pair)| {
            self.pair_card(form, join, at, pair, parts, cx)
                .into_any_element()
        });
        let full = join.pairs.len() >= MAX_JOIN_PAIRS;
        let full = full.then(|| say("One step has at most 8 pairs.", "Một bước có tối đa 8 cặp."));
        let more = self.add_button(
            "join-add-pair",
            say("And another pair of columns", "Và một cặp cột nữa"),
            full,
            &join.add_focus,
            |form, window, cx| {
                let Some(join) = form.join_mut() else { return };
                let first = join.add_pair(cx);
                let last = join.pairs.len() - 1;
                window.focus(&first, cx);
                form.scroll.scroll_to_item(BEFORE_PAIRS + last);
            },
            cx,
        );
        let set = |change: fn(&mut Join)| {
            move |form: &mut TableForm| {
                if let Some(join) = form.join_mut() {
                    change(join);
                }
            }
        };
        let [stay, leave] = &join.alone_focus;
        let keeps = join.alone == RowsAlone::Keep;
        let counts = join.policy_counts.unwrap_or_default();
        let policy_label = |at, en, vi| {
            let label = say(en, vi);
            if counts[at] == 0 {
                label.to_owned()
            } else {
                format!("{label} · {}", locale.quantity(counts[at]))
            }
        };
        let unmatched = policy_label(0, "Rows with no match", "Hàng không khớp");
        let alone = self.two_choices(
            unmatched,
            [
                self.choice_segment(
                    "join-stay",
                    say("Stay", "Giữ"),
                    keeps,
                    stay,
                    set(|join| join.alone = RowsAlone::Keep),
                    cx,
                ),
                self.choice_segment(
                    "join-leave-out",
                    say("Leave out", "Bỏ ra"),
                    !keeps,
                    leave,
                    set(|join| join.alone = RowsAlone::LeaveOut),
                    cx,
                ),
            ],
            theme,
        );
        let [stop, first, every] = &join.several_focus;
        let multiple = policy_label(1, "Rows with several matches", "Hàng khớp nhiều hàng");
        let several = self.two_choices(
            multiple,
            [
                self.choice_segment(
                    "join-refuse",
                    say("Stop", "Dừng"),
                    join.several == SeveralPartners::Refuse,
                    stop,
                    set(|join| join.several = SeveralPartners::Refuse),
                    cx,
                ),
                self.choice_segment(
                    "join-first",
                    say("Use the first", "Lấy hàng đầu"),
                    join.several == SeveralPartners::First,
                    first,
                    set(|join| join.several = SeveralPartners::First),
                    cx,
                ),
                self.choice_segment(
                    "join-every",
                    say("Use all", "Lấy tất cả"),
                    join.several == SeveralPartners::Every,
                    every,
                    set(|join| join.several = SeveralPartners::Every),
                    cx,
                ),
            ],
            theme,
        );
        let policy_caption = if join.policy_open {
            say("Fewer match settings", "Bớt tùy chọn ghép")
        } else {
            say("More match settings", "Thêm tùy chọn ghép")
        };
        let policy = parts
            .button(
                "join-policy-more",
                crate::ui::parts::Button::Quiet,
                policy_caption,
                Some(if join.policy_open {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                }),
            )
            .debug_selector(|| "join-policy-more".into())
            .aria_expanded(join.policy_open)
            .track_focus(&join.policy_focus)
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, |form, _, _| {
                    if let Some(join) = form.join_mut() {
                        join.policy_open = !join.policy_open;
                    }
                });
            }));
        let mut blocks = vec![
            self.join_sources(form, join, parts, cx).into_any_element(),
            heading.into_any_element(),
        ];
        blocks.extend(pairs);
        blocks.extend([
            more.into_any_element(),
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap_2()
                .items_start()
                .child(policy)
                .children(join.shows_policy(0).then_some(alone))
                .into_any_element(),
            div()
                .children(join.shows_policy(1).then_some(several))
                .into_any_element(),
            self.columns_block(form, join, theme, cx).into_any_element(),
        ]);
        blocks.extend(self.column_boxes(join, theme, cx));
        blocks
    }

    fn join_sources(
        &self,
        form: &TableForm,
        join: &Join,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let labels = if join.comparison.is_some() {
            [
                Msg::Source("First table", "Bảng đầu"),
                Msg::Source("Second table", "Bảng thứ hai"),
            ]
        } else {
            [
                Msg::Source("Rows of", "Các hàng của"),
                Msg::Source("Look for matches in", "Tìm hàng khớp trong"),
            ]
        };
        let fields = labels.into_iter().enumerate().map(|(side, label)| {
            let label = locale.label(label);
            let id: &'static str = ["join-source-0", "join-source-1"][side];
            let field = if join.fixed {
                let name = join.sides[side].name.clone();
                let held =
                    file_form::field_anatomy::held(name, Some(Scalar::DataTable), parts.theme);
                div().flex().child(held).into_any_element()
            } else {
                let choices = Choices {
                    place: Open::Source(side),
                    id: id.into(),
                    label: label.into(),
                    words: join.sides[side].name.clone().into(),
                    chosen: join
                        .tables
                        .iter()
                        .position(|(id, _)| *id == join.sources[side]),
                    items: join
                        .tables
                        .iter()
                        .map(|(_, name)| name.clone().into())
                        .collect(),
                };
                let pick: Pick = Rc::new(move |form, at, _, _| {
                    let Some(join) = form.join_mut() else { return };
                    let Some((table, _)) = join.tables.get(at) else {
                        return;
                    };
                    let mut now = join.sources.clone();
                    // The table of the other side changes places with this one.
                    if now[1 - side] == *table {
                        now.swap(0, 1);
                    } else {
                        now[side] = table.clone();
                    }
                    join.wanted = (now != join.sources).then_some(now);
                });
                let focus = &join.source_focus[side];
                self.choice(form, choices, focus, parts, pick, cx)
                    .into_any_element()
            };
            div()
                .flex_1()
                .min_w_0()
                .child(parts.field_group((id, 1_usize), label, field, None))
                .children(
                    join.comparison
                        .as_ref()
                        .and_then(|compare| compare.source_note(form, side, parts.theme)),
                )
        });
        let older = locale.label(OLDER);
        let older = join.older.then(|| {
            parts
                .caption(older)
                .id("join-older")
                .debug_selector(|| "join-older".into())
                .role(Role::Note)
                .aria_label(older)
                .whitespace_normal()
        });
        // Only one of the two may come from the workflow alone.
        let recalled = [0, 1].map(|side| self.only_recalled([join.sources()[side]]));
        let table = (recalled[0] != recalled[1]).then(|| {
            let side = usize::from(recalled[1]);
            run_results::readable(&join.sides[side].name)
        });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_2().children(fields))
            .children(older)
            .children(self.recalled_note_of(table.as_deref(), join.sources(), locale, parts.theme))
    }

    fn pair_card(
        &self,
        form: &TableForm,
        join: &Join,
        at: usize,
        pair: &PairRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = pair.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compact = Parts::new(theme, Density::Compact);
        let (word, ordinal) = if join.comparison.is_none() {
            (say("Pair", "Cặp"), at + 1)
        } else if at < join.pairs.len() {
            (say("Match pair", "Cặp ghép"), at + 1)
        } else {
            (
                say("Comparison pair", "Cặp so sánh"),
                at + 1 - join.pairs.len(),
            )
        };
        let name = format!("{word} {ordinal}");
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let comparing = join.comparison.is_some();
        let id = |part: &str| SharedString::from(format!("pair-{key}-{part}"));
        let side_name = |side: usize| {
            let table = &join.sides[side].name;
            format!("{name}, {} {table}", say("column of", "cột của"))
        };
        let column = |side: usize| {
            let columns = &join.sides[side].columns;
            let chosen = Column::find(columns, pair.columns[side].as_ref());
            let words = match (chosen, &pair.missing[side]) {
                (Some(at), _) => columns[at].label.clone().into(),
                (None, Some(missing)) => missing.clone().into(),
                (None, None) => SharedString::from(locale.label(CHOOSE_COLUMN)),
            };
            let choices = Choices {
                place: Open::Pair(key, PairPart::Column(side)),
                id: id(["left", "right"][side]),
                label: side_name(side).into(),
                words,
                chosen,
                items: columns.iter().map(|c| c.label.clone().into()).collect(),
            };
            let pick: Pick = Rc::new(move |form, at, _, cx| {
                let Some(join) = form.join_mut() else {
                    return;
                };
                let Join {
                    sides,
                    pairs,
                    comparison,
                    ..
                } = join;
                let pair = Join::lookup_pair_mut(pairs, comparison, key);
                if let Some((pair, column)) = pair.zip(sides[side].columns.get(at)) {
                    pair.choose(side, column, sides);
                    join.pair_edited = true;
                    if join.comparison.is_some() {
                        join.suggest_names(locale, cx);
                    } else {
                        join.pairs_changed();
                    }
                }
            });
            let field = if comparing {
                if pair.missing[side].is_some() {
                    compact.state(crate::ui::parts::State::Error(say(
                        "Choose a column that is still in the table.",
                        "Chọn một cột vẫn còn trong bảng.",
                    )))
                } else {
                    compact
                }
            } else {
                parts
            };
            let list = self.choice(form, choices, &pair.focus[side], field, pick, cx);
            div().flex_1().min_w_0().child(list)
        };
        let reading = |side: usize| {
            let ways = pair.ways(side, &join.sides);
            let now = pair.compare.sides()[side];
            let how = say("how to read the cells", "cách đọc ô");
            let choices = Choices {
                place: Open::Pair(key, PairPart::Reading(side)),
                id: id(["left-reading", "right-reading"][side]),
                label: format!("{}, {how}", side_name(side)).into(),
                words: reading_words(now, locale).into(),
                chosen: ways.iter().position(|way| *way == now),
                items: ways
                    .iter()
                    .map(|way| reading_words(*way, locale).into())
                    .collect(),
            };
            let pick: Pick = Rc::new(move |form, at, _, _| {
                let Some(Join {
                    sides,
                    pairs,
                    comparison,
                    pair_edited,
                    ..
                }) = form.join_mut()
                else {
                    return;
                };
                let pair = Join::lookup_pair_mut(pairs, comparison, key);
                if let Some((pair, way)) = pair.zip(ways.get(at)) {
                    pair.read(side, *way, sides);
                    *pair_edited = true;
                }
            });
            let list = self.choice(form, choices, &pair.focus[2 + side], parts, pick, cx);
            div().flex_1().min_w_0().child(list)
        };
        let second = match pair.compare {
            JoinCompare::Text { ignore_spaces, .. } => {
                let words = say("Ignore extra spaces", "Bỏ qua khoảng trắng thừa");
                let spaces = compact
                    .check(id("spaces"), words, ignore_spaces)
                    .debug_selector(move || format!("pair-{key}-spaces"))
                    .track_focus(&pair.focus[4])
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        studio.change_table_form(window, cx, |form, _, _| {
                            let pair = form.join_mut().and_then(|join| {
                                join.pair_edited = true;
                                join.pair_mut(key)
                            });
                            if let Some(JoinCompare::Text { ignore_spaces, .. }) =
                                pair.map(|pair| &mut pair.compare)
                            {
                                *ignore_spaces = !*ignore_spaces;
                            }
                        });
                    }));
                div().flex_none().child(spaces)
            }
            _ => reading(1),
        };
        let key_rules = match pair.compare {
            JoinCompare::Text {
                normalize_nfc,
                ignore_leading_zeros,
                ..
            } if comparing && at < join.pairs.len() => Some(
                [
                    (
                        "normalize-nfc",
                        say("Normalize Unicode (NFC)", "Chuẩn hóa Unicode (NFC)"),
                        normalize_nfc,
                    ),
                    (
                        "leading-zeros",
                        say("Ignore leading zeros", "Bỏ số 0 ở đầu"),
                        ignore_leading_zeros,
                    ),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (part, label, enabled))| {
                    compact
                        .check(id(part), label, enabled)
                        .debug_selector(move || format!("pair-{key}-{part}"))
                        .track_focus(&pair.focus[6 + i])
                        .on_click(cx.listener(move |studio, _, window, cx| {
                            studio.change_table_form(window, cx, |form, _, _| {
                                let Some(join) = form.join_mut() else { return };
                                let Some(pair) = join.pair_mut(key) else {
                                    return;
                                };
                                if let JoinCompare::Text {
                                    normalize_nfc,
                                    ignore_leading_zeros,
                                    ..
                                } = &mut pair.compare
                                {
                                    let rule = if i == 0 {
                                        normalize_nfc
                                    } else {
                                        ignore_leading_zeros
                                    };
                                    *rule = !*rule;
                                    join.pair_edited = true;
                                }
                            });
                        }))
                }),
            ),
            _ => None,
        };
        let can_remove = !comparing || at >= join.pairs.len() || join.pairs.len() > 1;
        let remove = can_remove.then(|| {
            self.item_button(
                format!("pair-{key}-remove"),
                format!("{} {name}", say("Remove", "Bỏ")),
                Icon::Close.glyph(theme.ink),
                &pair.focus[5],
                move |form, window, cx| {
                    let Some(join) = form.join_mut() else { return };
                    if comparing {
                        if let Some(next) = join.remove_comparison_pair(key) {
                            join.suggest_names(locale, cx);
                            window.focus(&next, cx);
                        }
                        return;
                    }
                    let Some(at) = join.pairs.iter().position(|pair| pair.key == key) else {
                        return;
                    };
                    join.pairs.remove(at);
                    join.pairs_changed();
                    // To the pair that took its place, or the one before.
                    let next = join.pairs.get(at).or(join.pairs.last());
                    let next = next.map_or(&join.add_focus, |pair| &pair.focus[5]);
                    window.focus(next, cx);
                },
                cx,
            )
        });
        let details = pair.details.as_ref().map(|(open, focus)| {
            let columns = &join.sides[0].columns;
            let heading = Column::find(columns, pair.columns[0].as_ref())
                .map(|at| columns[at].caption.as_str());
            let how = heading.map_or_else(
                || say("How to compare cells", "Cách so sánh ô").to_owned(),
                |column| format!("{} {column}", say("How to compare", "Cách so sánh")),
            );
            self.item_button(
                format!("pair-{key}-options"),
                format!("{name}, {how}"),
                Icon::Settings.glyph(theme.muted),
                focus,
                move |form, _, _| {
                    let pair = form.join_mut().and_then(|join| join.pair_mut(key));
                    if let Some((open, _)) = pair.and_then(|pair| pair.details.as_mut()) {
                        *open = !*open;
                    }
                },
                cx,
            )
            .aria_expanded(*open)
        });
        let reading_open = pair.details.as_ref().is_none_or(|(open, _)| *open);
        let text_reading = matches!(pair.compare, JoinCompare::Text { .. });
        let line = || {
            div()
                .flex()
                .items_center()
                .when(comparing, |line| line.gap_1())
                .when(!comparing, |line| line.gap_2())
        };
        let gap = || div().w(px(REMOVE)).flex_none();
        effect::sentence(format!("pair-{key}"), name.clone())
            .child(
                line()
                    .child(column(0))
                    .child(div().flex_none().text_color(rgb(theme.muted)).child("="))
                    .child(column(1))
                    .children(details)
                    .children(remove),
            )
            .children(comparing.then(|| {
                let words = matching::rule_words(pair.compare, locale);
                div()
                    .id(id("rule"))
                    .role(Role::Label)
                    .aria_label(words.clone())
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(words)
            }))
            .children(reading_open.then(|| {
                // In a comparison the two take the room below the buttons too, so
                // that the format of a number or date can be read.
                line()
                    .child(reading(0).when(text_reading, |field| field.min_w(px(116.))))
                    .children((!text_reading).then(|| div().flex_none().opacity(0.).child("=")))
                    .child(second)
                    .flex_wrap()
                    .children((!text_reading && !comparing).then(gap))
            }))
            .children(
                key_rules
                    .filter(|_| reading_open)
                    .map(|checks| line().flex_wrap().children(checks)),
            )
            .children(pair.found.as_ref().map(|found| {
                let [left, right] = join
                    .sides
                    .each_ref()
                    .map(|side| run_results::readable(&side.name));
                let (shared, of) = (locale.quantity(found.shared), locale.quantity(found.of));
                let words = match locale {
                    Locale::En => {
                        format!("{shared} of {of} values in {right} are also in {left}.")
                    }
                    Locale::Vi => {
                        format!("{shared} trong {of} giá trị ở {right} cũng có trong {left}.")
                    }
                };
                div()
                    .id(id("found"))
                    .debug_selector(move || format!("pair-{key}-found"))
                    .role(Role::Label)
                    .aria_label(words.clone())
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(words)
            }))
            .children(problem.map(|problem| problem_line("pair-problem", problem.words, theme)))
    }

    fn columns_block(
        &self,
        form: &TableForm,
        join: &Join,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [all, some] = &join.columns_focus;
        let chooses = |on| {
            move |form: &mut TableForm| {
                if let Some(join) = form.join_mut() {
                    join.chooses = on;
                    join.columns_by_user = true;
                }
            }
        };
        let head = self.two_choices(
            say("Columns to add", "Cột cần thêm"),
            [
                self.choice_segment(
                    "join-all-columns",
                    say("All", "Tất cả"),
                    !join.chooses,
                    all,
                    chooses(false),
                    cx,
                ),
                self.choice_segment(
                    "join-some-columns",
                    say("Choose", "Chọn"),
                    join.chooses,
                    some,
                    chooses(true),
                    cx,
                ),
            ],
            theme,
        );
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Columns);
        let mut names = join.names_lost();
        if names.is_empty() {
            names = join.names_twice();
        }
        let names = names.join(", ");
        let words = problem.map(|problem| match names.as_str() {
            "" => problem.words.to_owned(),
            names => format!("{} {names}", problem.words),
        });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .child(head)
            .children(words.map(|words| problem_line("columns-problem", words, theme)))
    }

    /// One line for each column that can be added.
    fn column_boxes(&self, join: &Join, theme: Theme, cx: &Context<Self>) -> Vec<AnyElement> {
        let compact = Parts::new(theme, Density::Compact);
        let boxes = join.offered().filter(|_| join.chooses);
        let boxes = boxes.map(|(at, one)| {
            compact
                .check(("join-column", at), one.caption.clone(), one.on)
                .debug_selector(move || format!("join-column-{at}"))
                .track_focus(&one.focus)
                .flex_none()
                // They belong together, closer than the blocks around them.
                .mt(px(4. - metrics::SPACE_14))
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.change_table_form(window, cx, |form, _, _| {
                        let Some(join) = form.join_mut() else { return };
                        if let Some(one) = join.added.get_mut(at) {
                            one.on = !one.on;
                            join.columns_by_user = true;
                        }
                    });
                }))
                .into_any_element()
        });
        boxes.collect()
    }
}

fn columns_to_add(columns: Vec<(ColumnRef, String)>, cx: &mut Context<Studio>) -> Vec<Added> {
    let columns = columns.into_iter().map(|(reference, caption)| Added {
        reference,
        caption,
        on: true,
        lost: false,
        focus: new_stop(cx),
    });
    columns.collect()
}
