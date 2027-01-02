//! Settings for reconciling two tables, using Join's source and pair controls.
use super::*;
#[path = "compare_offer.rs"]
mod offer;
#[path = "rule_offer.rs"]
mod rule_offer;
use crate::ui::parts::Button;
use lensweft_editor::workflow::column_identity::authoring_provider::SavedColumn;
use lensweft_editor::workflow::typed_join::{
    CompareRows, CompareStatus, CompareTables, CompareValue, MAX_COMPARE_VALUES, saved_compare,
};
use lensweft_runtime::runtime_v1::suggest::ColumnMatches;
pub(in crate::studio) use rule_offer::{Asked, RuleOffer};
use std::{cell::Cell, collections::HashSet};

pub(in crate::studio) const NAME: Msg = Msg::Source("Compare tables", "So sánh bảng");
pub(in crate::studio::table_form) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("Differences", "Chênh lệch"),
}];

const EMPTY_PAIR: Msg = Msg::Source(
    "Choose one column from each table.",
    "Chọn một cột từ mỗi bảng.",
);
const LOST_COLUMN: Msg = Msg::Source(
    "Choose a column that is still in the table.",
    "Chọn một cột vẫn còn trong bảng.",
);
const KEY_TWICE: Msg = Msg::Source(
    "This column already matches rows in another pair.",
    "Cột này đã dùng để ghép hàng ở cặp khác.",
);
const NEED_TABLE: Msg = Msg::Source(
    "Choose a table with known columns. You can define columns in Data.",
    "Chọn bảng đã biết cột. Bạn có thể khai báo cột trong Dữ liệu.",
);
const SOURCE_GONE: Msg = Msg::Source(
    "This table is missing. Choose another table.",
    "Không tìm thấy bảng này. Hãy chọn bảng khác.",
);
const SOURCE_TYPE: Msg = Msg::Source(
    "This source is no longer a table. Choose another table.",
    "Nguồn này không còn là bảng. Hãy chọn bảng khác.",
);
const BAD_KEY_NAME: Msg = Msg::Source(
    "Choose a match column that has a name, or name the column in Data.",
    "Chọn cột ghép đã có tên hoặc đặt tên cột trong Dữ liệu.",
);
const BAD_NAME: Msg = Msg::Source(
    "Enter a short, non-empty name on one line.",
    "Nhập tên ngắn, không để trống, trên một dòng.",
);
const NAME_TWICE: Msg = Msg::Source(
    "Use a different name for each result column.",
    "Dùng tên riêng cho từng cột kết quả.",
);
const STATUS_TWICE: Msg = Msg::Source(
    "Use different text for each outcome.",
    "Dùng nội dung khác nhau cho từng kết quả.",
);
const LABEL_TWICE: Msg = Msg::Source(
    "Use a label that differs from the other labels and status text.",
    "Dùng nhãn khác các nhãn và nội dung trạng thái còn lại.",
);

const VALUE_NAMES: [Msg; 3] = [
    Msg::Source("Difference label", "Nhãn chênh lệch"),
    Msg::Source("First result column", "Cột kết quả của bảng đầu"),
    Msg::Source("Second result column", "Cột kết quả của bảng thứ hai"),
];
const STATUS_NAMES: [Msg; 4] = [
    Msg::Source("Status column", "Cột trạng thái"),
    Msg::Source("Only in first table", "Chỉ có ở bảng đầu"),
    Msg::Source("Only in second table", "Chỉ có ở bảng thứ hai"),
    Msg::Source("Same", "Giống nhau"),
];

/// Output labels are saved exactly. Suggestions may follow a column choice
/// until the person edits the label. Saved labels are already explicit.
struct Name {
    field: ValueField,
    edited: Rc<Cell<bool>>,
    _watch: gpui::Subscription,
}

impl Name {
    fn new(text: &str, label: Msg, saved: bool, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let field = ValueField::named(text, locale.label(label), cx);
        let edited = Rc::new(Cell::new(saved));
        let flag = edited.clone();
        let watch =
            TextInput::observe_committed_changes(&field.input, cx, move |_, _| flag.set(true));
        Self {
            field,
            edited,
            _watch: watch,
        }
    }

    fn suggest(&mut self, text: &str, label: Msg, locale: Locale, cx: &mut Context<Studio>) {
        if !self.edited.get() && self.text(cx) != text {
            *self = Self::new(text, label, false, locale, cx);
        }
    }

    fn text<'a>(&self, cx: &'a App) -> &'a str {
        self.field.input.read(cx).value()
    }

    fn focus(&self, cx: &App) -> FocusHandle {
        self.field.input.focus_handle(cx)
    }
}

struct ValuePair {
    pair: PairRow,
    names: [Name; 3],
}

pub(in crate::studio::table_form) struct CompareForm {
    values: Vec<ValuePair>,
    pub(in crate::studio::table_form) advice: Option<Rc<matching::Advice>>,
    match_focus: [FocusHandle; 3],
    pub(in crate::studio::table_form) rows: CompareRows,
    names: [Name; 4],
    names_open: bool,
    names_focus: FocusHandle,
    add_value_focus: FocusHandle,
    show_focus: [FocusHandle; 2],
    /// Shared columns are left out because their number exceeds the step limit.
    pub(in crate::studio::table_form) too_many: Option<bool>,
    pub(in crate::studio::table_form) columns_accepted: bool,
    accept_columns_focus: FocusHandle,
    /// Both table selectors remain usable if a saved binding loses its source.
    pub(super) unavailable: [Option<Msg>; 2],
}

/// Whether the left out columns were agreed to is a question before Apply, and
/// no setting: the step does not keep it.
#[derive(PartialEq)]
pub(in crate::studio::table_form) struct DraftInputs {
    rows: CompareRows,
    columns: Vec<([Option<ColumnRef>; 2], JoinCompare)>,
    names: Vec<String>,
}

/// Unambiguous names in first-table order with the same rules as suggestions.
fn shared_columns(sides: &[Side; 2]) -> Vec<[usize; 2]> {
    let columns = sides.each_ref().map(|side| {
        side.columns
            .iter()
            .map(|column| column.caption.as_str())
            .collect::<Vec<_>>()
    });
    ColumnMatches::new(columns.each_ref().map(Vec::as_slice))
        .named_pairs()
        .collect()
}

fn short(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes.min(text.len()))]
}

fn unique_label(mut label: String, taken: &mut HashSet<String>) -> String {
    if taken.insert(label.to_lowercase()) {
        return label;
    }
    let original = label.clone();
    for number in 2.. {
        let suffix = format!(" {number}");
        label = format!("{}{suffix}", short(&original, 128 - suffix.len()));
        if taken.insert(label.to_lowercase()) {
            break;
        }
    }
    label
}

fn default_column(column: &str, table: &str, suffix: &str) -> String {
    // Reserve the suffix so even long names retain their side or ordinal.
    let suffix_bytes = suffix.len() + 3;
    let table = short(table, 55);
    let column = short(column, 128 - table.len() - suffix_bytes);
    format!("{column} ({table}){suffix}")
}

fn table_name(side: &Side) -> &str {
    &side.name
}

fn compare_sources(node: &CatalogAction) -> Option<[&Id; 2]> {
    let source = |key: &str| match node.bindings().inputs.get(key)? {
        Input::Variable(id) => Some(id),
        _ => None,
    };
    Some([source("left")?, source("right")?])
}

fn column_name<'a>(pair: &PairRow, sides: &'a [Side; 2], side: usize) -> &'a str {
    let columns = &sides[side].columns;
    Column::find(columns, pair.columns[side].as_ref()).map_or("", |at| &columns[at].caption)
}

/// What a pair compares: "Amount", or "Amount = Total" where the names differ.
fn pair_words(pair: &PairRow, sides: &[Side; 2], ordinal: usize, locale: Locale) -> String {
    let [first, second] = [0, 1].map(|side| match &pair.missing[side] {
        Some(words) => words.as_str(),
        None => column_name(pair, sides, side),
    });
    match (first, second) {
        ("", "") => match locale {
            Locale::En => format!("Comparison pair {ordinal}"),
            Locale::Vi => format!("Cặp so sánh {ordinal}"),
        },
        (one, "") | ("", one) => run_results::readable(one),
        (first, second) if first == second => run_results::readable(first),
        (first, second) => run_results::readable(&format!("{first} = {second}")),
    }
}

fn value_names(
    value: &ValuePair,
    sides: &[Side; 2],
    ordinal: usize,
    taken: &mut HashSet<String>,
    cx: &App,
    locale: Locale,
) -> [String; 3] {
    let suffixes = [
        locale.label(Msg::Source(" · first", " · bảng đầu")),
        locale.label(Msg::Source(" · second", " · bảng thứ hai")),
    ];
    let column = |side| {
        let name = column_name(&value.pair, sides, side);
        if name.is_empty() {
            locale.label(Msg::Source("Value", "Giá trị"))
        } else {
            name
        }
    };
    let result = [0, 1].map(|side| {
        let field = &value.names[side + 1];
        if field.edited.get() {
            return field.text(cx).to_owned();
        }
        let mut suffix = "";
        let mut count = ordinal;
        loop {
            let name = default_column(column(side), table_name(&sides[side]), suffix);
            if taken.insert(name.clone()) {
                break name;
            }
            // Keep the full table name in the normal case. In a collision
            // identify the side and, if needed, the pair.
            if suffix.is_empty() {
                suffix = suffixes[side];
            } else {
                let name = default_column(
                    column(side),
                    table_name(&sides[side]),
                    &format!(" · {count}{}", suffixes[side]),
                );
                if taken.insert(name.clone()) {
                    break name;
                }
                count += 1;
            }
        }
    });
    [
        short(column(0), 128).into(),
        result[0].clone(),
        result[1].clone(),
    ]
}

fn status_names(sides: &[Side; 2], locale: Locale) -> [String; 4] {
    let labels = match locale {
        Locale::En => [
            "Difference",
            "Only in ",
            "Same",
            "first table",
            "second table",
        ],
        Locale::Vi => [
            "Chênh lệch",
            "Chỉ có ở ",
            "Giống nhau",
            "bảng đầu",
            "bảng thứ hai",
        ],
    };
    let tables = sides.each_ref().map(|side| short(table_name(side), 95));
    let distinct = tables[0] != tables[1];
    let only = [0, 1].map(|side| {
        let name = tables[side];
        let name = if distinct && !name.is_empty() {
            name
        } else {
            labels[3 + side]
        };
        format!("{}{name}", labels[1])
    });
    [
        labels[0].into(),
        only[0].clone(),
        only[1].clone(),
        labels[2].into(),
    ]
}

impl CompareForm {
    pub(super) fn source_note(
        &self,
        form: &TableForm,
        side: usize,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        let error = form
            .problem
            .as_ref()
            .filter(|problem| problem.at == Spot::CompareSource(side));
        let words = error
            .map(|problem| problem.words)
            .or_else(|| self.unavailable[side].map(|words| form.place.locale.label(words)))?;
        Some(problem_line(
            ["compare-source-first-error", "compare-source-second-error"][side],
            words,
            theme,
        ))
    }
    fn new(
        sides: &[Side; 2],
        unavailable: [Option<Msg>; 2],
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let names = status_names(sides, locale);
        let names =
            std::array::from_fn(|at| Name::new(&names[at], STATUS_NAMES[at], false, locale, cx));
        Self {
            values: Vec::new(),
            advice: None,
            match_focus: std::array::from_fn(|_| new_stop(cx)),
            rows: CompareRows::Different,
            names,
            names_open: false,
            names_focus: new_stop(cx),
            add_value_focus: new_stop(cx),
            show_focus: std::array::from_fn(|_| new_stop(cx)),
            too_many: Some(false),
            columns_accepted: false,
            accept_columns_focus: new_stop(cx),
            unavailable,
        }
    }

    fn names(&self) -> impl Iterator<Item = &Name> {
        self.values
            .iter()
            .flat_map(|value| &value.names)
            .chain(&self.names)
    }

    pub(in crate::studio::table_form) fn name_focus(
        &mut self,
        at: usize,
        cx: &App,
    ) -> Option<FocusHandle> {
        self.names_open = true;
        Some(self.names().nth(at)?.focus(cx))
    }

    pub(in crate::studio::table_form) fn is_composing(&self, cx: &App) -> bool {
        self.names()
            .any(|name| name.field.input.read(cx).is_composing())
    }

    fn default_names(
        &mut self,
        keys: &[PairRow],
        sides: &[Side; 2],
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let mut taken: HashSet<_> = keys
            .iter()
            .map(|pair| column_name(pair, sides, 0).to_owned())
            .collect();
        taken.extend(
            self.values
                .iter()
                .flat_map(|value| &value.names[1..])
                .filter(|field| field.edited.get())
                .map(|field| field.text(cx).to_owned()),
        );
        let [mut name, only_left, only_right, same] = status_names(sides, locale);
        if taken.contains(&name) {
            let base = name.clone();
            for ordinal in 2.. {
                name = format!("{base} {ordinal}");
                if !taken.contains(&name) {
                    break;
                }
            }
        }
        for ((field, text), label) in self
            .names
            .iter_mut()
            .zip([name, only_left, only_right, same])
            .zip(STATUS_NAMES)
        {
            field.suggest(&text, label, locale, cx);
        }
        taken.insert(self.names[0].text(cx).to_owned());
        let mut labels: HashSet<_> = self.names[1..]
            .iter()
            .map(|field| field.text(cx).to_lowercase())
            .collect();
        for value in &self.values {
            if value.names[0].edited.get() {
                labels.insert(value.names[0].text(cx).to_lowercase());
            }
        }
        for (index, value) in self.values.iter_mut().enumerate() {
            let [mut label, left, right] =
                value_names(value, sides, index + 1, &mut taken, cx, locale);
            if !value.names[0].edited.get() {
                label = unique_label(label, &mut labels);
            }
            for ((field, text), label) in value
                .names
                .iter_mut()
                .zip([label, left, right])
                .zip(VALUE_NAMES)
            {
                field.suggest(&text, label, locale, cx);
            }
        }
    }

    fn add_value(
        &mut self,
        pair: PairRow,
        names: Option<[String; 3]>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let saved = names.is_some();
        let names = names.unwrap_or_default();
        let names =
            std::array::from_fn(|at| Name::new(&names[at], VALUE_NAMES[at], saved, locale, cx));
        self.values.push(ValuePair { pair, names });
    }

    pub(in crate::studio::table_form) fn draft_inputs(&self, cx: &App) -> DraftInputs {
        DraftInputs {
            rows: self.rows,
            columns: self
                .values
                .iter()
                .map(|value| (value.pair.columns.clone(), value.pair.compare))
                .collect(),
            names: self.names().map(|name| name.text(cx).to_owned()).collect(),
        }
    }

    pub(in crate::studio::table_form) fn draft(
        &self,
        join: &Join,
        locale: Locale,
        cx: &App,
    ) -> Result<CompareTables, Problem> {
        let issue = |at, words| Problem {
            at,
            words: locale.label(words),
        };
        if let Some((side, words)) = self
            .unavailable
            .iter()
            .enumerate()
            .find_map(|(side, words)| words.map(|words| (side, words)))
        {
            return Err(issue(Spot::CompareSource(side), words));
        }
        let mut all = Vec::with_capacity(join.pairs.len() + self.values.len());
        for (at, pair) in join
            .pairs
            .iter()
            .chain(self.values.iter().map(|value| &value.pair))
            .enumerate()
        {
            if pair.missing.iter().any(Option::is_some) {
                return Err(issue(Spot::Item(at), LOST_COLUMN));
            }
            let [Some(left), Some(right)] = &pair.columns else {
                return Err(issue(Spot::Item(at), EMPTY_PAIR));
            };
            all.push(JoinPair {
                left: left.clone(),
                right: right.clone(),
                compare: pair.compare,
            });
        }
        let (pairs, values) = all.split_at(join.pairs.len());
        for (at, pair) in pairs.iter().enumerate() {
            if pairs[..at].iter().any(|previous| {
                previous.left.same_column(&pair.left) || previous.right.same_column(&pair.right)
            }) {
                return Err(issue(Spot::Item(at), KEY_TWICE));
            }
        }
        for (at, field) in self.names().enumerate() {
            let name = field.text(cx);
            if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
                return Err(issue(Spot::CompareName(at), BAD_NAME));
            }
        }
        let mut taken = HashSet::new();
        for (at, pair) in join.pairs.iter().enumerate() {
            let name = column_name(pair, &join.sides, 0);
            // The table limits how long the name of a column can be.
            if name.trim().is_empty() || name.chars().any(char::is_control) {
                return Err(issue(Spot::Item(at), BAD_KEY_NAME));
            }
            if !taken.insert(name) {
                return Err(issue(Spot::Item(at), NAME_TWICE));
            }
        }
        let output_names = self
            .values
            .iter()
            .flat_map(|one| [&one.names[1], &one.names[2]])
            .chain([&self.names[0]]);
        for (at, field) in output_names.enumerate() {
            if !taken.insert(field.text(cx)) {
                return Err(issue(
                    Spot::CompareName(
                        at / 2 * 3
                            + if at == self.values.len() * 2 {
                                0
                            } else {
                                1 + at % 2
                            },
                    ),
                    NAME_TWICE,
                ));
            }
        }
        let [name, only_left, only_right, same] = self.names.each_ref().map(|field| field.text(cx));
        let mut outcomes = HashSet::new();
        for (at, text) in [only_left, only_right, same].into_iter().enumerate() {
            if !outcomes.insert(text) {
                return Err(issue(
                    Spot::CompareName(self.values.len() * 3 + at + 1),
                    STATUS_TWICE,
                ));
            }
        }
        for (at, value) in self.values.iter().enumerate() {
            if !outcomes.insert(value.names[0].text(cx)) {
                return Err(issue(Spot::CompareName(at * 3), LABEL_TWICE));
            }
        }
        let values = self
            .values
            .iter()
            .zip(values)
            .map(|(value, pair)| {
                let [label, left_name, right_name] = value
                    .names
                    .each_ref()
                    .map(|field| field.text(cx).to_owned());
                CompareValue {
                    left: pair.left.clone(),
                    right: pair.right.clone(),
                    compare: pair.compare,
                    label,
                    left_name,
                    right_name,
                }
            })
            .collect();
        Ok(CompareTables {
            pairs: pairs.to_vec(),
            values,
            rows: self.rows,
            status: CompareStatus {
                name: name.into(),
                only_left: only_left.into(),
                only_right: only_right.into(),
                same: same.into(),
            },
        })
    }

    pub(in crate::studio::table_form) fn refused(
        &self,
        join: &Join,
        issue: TypedJoinApplyIssue,
        locale: Locale,
    ) -> Problem {
        use TypedJoinIssue as E;
        let TypedJoinApplyIssue::Config(error) = issue else {
            return Problem::form(STALE, locale);
        };
        let issue = |at, words| Problem {
            at,
            words: locale.label(words),
        };
        match error.issue {
            E::Destination => issue(Spot::Result(0), RESULT_GONE),
            E::Repeated => match error.at.filter(|&at| at < self.values.len()) {
                Some(at) => issue(Spot::CompareName(at * 3), LABEL_TWICE),
                None => Problem::form(STALE, locale),
            },
            E::Left(_) | E::Right(_) => {
                let side = usize::from(matches!(error.issue, E::Right(_)));
                join.all_pairs()
                    .enumerate()
                    .find(|(_, pair)| {
                        pair.columns[side].as_ref().is_some_and(|column| {
                            Column::find(&join.sides[side].columns, Some(column)).is_none()
                        })
                    })
                    .map_or_else(
                        || issue(Spot::CompareSource(side), NEED_TABLE),
                        |(at, _)| issue(Spot::Item(at), LOST_COLUMN),
                    )
            }
            E::TooLarge => issue(
                Spot::Form,
                Msg::Source(
                    "Remove a few column pairs or shorten the result names.",
                    "Bỏ bớt cặp cột hoặc rút ngắn tên kết quả.",
                ),
            ),
            _ => Problem::form(STALE, locale),
        }
    }
}

impl Join {
    pub(super) fn lookup_pair_mut<'a>(
        pairs: &'a mut [PairRow],
        comparison: &'a mut Option<CompareForm>,
        key: usize,
    ) -> Option<&'a mut PairRow> {
        let values = comparison
            .iter_mut()
            .flat_map(|compare| compare.values.iter_mut().map(|one| &mut one.pair));
        pairs.iter_mut().chain(values).find(|pair| pair.key == key)
    }
    pub(in crate::studio::table_form) fn all_pairs(&self) -> impl Iterator<Item = &PairRow> {
        self.pairs.iter().chain(
            self.comparison
                .iter()
                .flat_map(|compare| compare.values.iter().map(|value| &value.pair)),
        )
    }

    /// Whether this pair names a column that its table does not have now.
    pub(in crate::studio::table_form) fn is_lost(&self, key: usize, side: usize) -> bool {
        self.all_pairs()
            .any(|pair| pair.key == key && pair.missing[side].is_some())
    }

    fn comparison_pair(
        &mut self,
        value: bool,
        columns: Option<[usize; 2]>,
        cx: &mut Context<Studio>,
    ) -> PairRow {
        let mut pair = PairRow::new(self.next_key, cx);
        self.next_key += 1;
        pair.enable_details(cx);
        if let Some(columns) = columns {
            for (side, at) in columns.into_iter().enumerate() {
                pair.choose(side, &self.sides[side].columns[at], &self.sides);
            }
        }
        if value && matches!(pair.compare, JoinCompare::Text { .. }) {
            pair.compare = matching::EXACT;
        }
        pair
    }

    fn begin_comparison(&mut self, locale: Locale, cx: &mut Context<Studio>) {
        let mut common = shared_columns(&self.sides);
        common.retain(|pair| {
            (0..2).all(|side| self.sides[side].columns[pair[side]].kind != Scalar::Integer)
        });
        let too_many = common.len() > 1 + MAX_COMPARE_VALUES;
        common.truncate(1 + MAX_COMPARE_VALUES);
        let key = self.comparison_pair(false, common.first().copied(), cx);
        self.pairs.clear();
        self.pairs.push(key);
        let compare = self.comparison.as_mut().unwrap();
        compare.values.clear();
        compare.too_many = Some(too_many);
        compare.columns_accepted = false;
        for columns in common.into_iter().skip(1) {
            let value = self.comparison_pair(true, Some(columns), cx);
            self.comparison
                .as_mut()
                .unwrap()
                .add_value(value, None, locale, cx);
        }
        self.suggest_names(locale, cx);
    }

    pub(super) fn pair_indices(&self, pair: &PairRow) -> Option<[usize; 2]> {
        let [first, second] =
            [0, 1].map(|side| Column::find(&self.sides[side].columns, pair.columns[side].as_ref()));
        Some([first?, second?])
    }

    pub(super) fn column_coverage(&self, compare: &CompareForm) -> [matching::ColumnCoverage; 2] {
        let keys = self
            .pairs
            .iter()
            .filter_map(|pair| self.pair_indices(pair))
            .collect::<Vec<_>>();
        let values = compare
            .values
            .iter()
            .filter_map(|row| self.pair_indices(&row.pair))
            .collect::<Vec<_>>();
        matching::coverage(
            self.sides.each_ref().map(|side| side.columns.len()),
            &keys,
            &values,
        )
    }

    pub(in crate::studio::table_form) fn awaiting_column_omissions(&self) -> bool {
        self.comparison
            .as_ref()
            .is_some_and(|compare| compare.too_many.is_none())
    }

    /// The button to press before Apply, when shared columns were left out unasked.
    pub(in crate::studio::table_form) fn unaccepted_columns(&self) -> Option<&FocusHandle> {
        let compare = self.comparison.as_ref()?;
        (compare.too_many == Some(true) && !compare.columns_accepted)
            .then_some(&compare.accept_columns_focus)
    }

    pub(in crate::studio::table_form) fn compare_blocks(
        &self,
        compare: &CompareForm,
        cx: &App,
    ) -> Vec<Vec<FocusHandle>> {
        let key = |pair: &PairRow| pair.comparison_stops(self.pairs.len() > 1, true);
        [self.source_focus.to_vec(), compare.match_stops(self)]
            .into_iter()
            .chain(self.pairs.iter().map(key))
            .chain([
                vec![self.add_focus.clone()],
                self.unaccepted_columns().cloned().into_iter().collect(),
            ])
            .chain(
                compare
                    .values
                    .iter()
                    .map(|one| one.pair.comparison_stops(true, false)),
            )
            .chain([
                vec![compare.add_value_focus.clone()],
                compare.show_focus.to_vec(),
                vec![compare.names_focus.clone()],
            ])
            .chain(
                compare
                    .names_open
                    .then(|| compare.names().map(|field| vec![field.focus(cx)]))
                    .into_iter()
                    .flatten(),
            )
            .collect()
    }

    fn compare_edited(&self) -> bool {
        self.pair_edited
            || self
                .comparison
                .as_ref()
                .is_some_and(|one| one.names().any(|name| name.edited.get()))
    }

    pub(super) fn suggest_names(&mut self, locale: Locale, cx: &mut Context<Studio>) {
        if let Some(comparison) = &mut self.comparison {
            comparison.default_names(&self.pairs, &self.sides, locale, cx);
        }
    }

    pub(super) fn on_compared_sources(
        &mut self,
        previous: [Side; 2],
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        if !self.compare_edited() {
            self.begin_comparison(locale, cx);
            return;
        }
        let compare = self.comparison.as_mut().unwrap();
        for pair in self
            .pairs
            .iter_mut()
            .chain(compare.values.iter_mut().map(|value| &mut value.pair))
        {
            for (side, (current, previous)) in self.sides.iter().zip(&previous).enumerate() {
                let Some(column) = &pair.columns[side] else {
                    continue;
                };
                if Column::find(&current.columns, Some(column)).is_some() {
                    pair.missing[side] = None;
                    continue;
                }
                if pair.missing[side].is_none() {
                    let before = &previous.columns;
                    let caption =
                        Column::find(before, Some(column)).map(|at| before[at].caption.as_str());
                    pair.missing[side] =
                        Some(lost_label(caption.or(column.saved_name()), false, locale));
                }
            }
        }
        self.suggest_names(locale, cx);
    }

    pub(super) fn remove_comparison_pair(&mut self, key: usize) -> Option<FocusHandle> {
        let compare = self.comparison.as_mut()?;
        if let Some(at) = self.pairs.iter().position(|pair| pair.key == key) {
            if self.pairs.len() <= 1 {
                return None;
            }
            self.pairs.remove(at);
            self.pair_edited = true;
            let next = self.pairs.get(at).or(self.pairs.last());
            return next.map(|pair| pair.focus[0].clone());
        }
        let at = compare
            .values
            .iter()
            .position(|value| value.pair.key == key)?;
        compare.values.remove(at);
        self.pair_edited = true;
        Some(
            compare
                .values
                .get(at)
                .or(compare.values.last())
                .map_or(&compare.add_value_focus, |value| &value.pair.focus[0])
                .clone(),
        )
    }
}

impl Studio {
    /// Missing names in files that supplied the live schemas, using the same
    /// saved-column resolution as the form.
    pub(in crate::studio) fn missing_compare_columns(
        &self,
        node: &CatalogAction,
    ) -> Vec<(String, String)> {
        let Some((saved, sources)) = saved_compare(node).zip(compare_sources(node)) else {
            return Vec::new();
        };
        let Some((draft, attached)) = self.document.editable().zip(
            self.tabular_metadata
                .as_ref()
                .filter(|attached| attached.pin.matches(self)),
        ) else {
            return Vec::new();
        };
        let known = &attached.attachment;
        let mut missing = Vec::new();
        for (table, keys) in sources.into_iter().zip(saved.references()) {
            if known.told_by_steps(table)
                || known
                    .describe_schema(draft.document(), &self.document_session, table)
                    .is_err()
            {
                continue;
            }
            let Some(file) = self.checked_file_name(draft, table) else {
                continue;
            };
            let (matches, values) = keys.split_at(saved.pairs.len());
            for group in [matches, values] {
                let columns: Vec<_> = group.iter().map(|column| (*column).clone()).collect();
                let resolved = known.find_saved_columns(&columns);
                for (column, resolution) in columns.iter().zip(resolved) {
                    if matches!(resolution, SavedColumn::Missing)
                        && let Some(name) = column.saved_name()
                    {
                        missing.push((file.clone(), name.to_owned()));
                    }
                }
            }
        }
        missing
    }

    pub(in crate::studio) fn open_compare_form(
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
        join.comparison = Some(CompareForm::new(&join.sides, [None; 2], offer.locale, cx));
        join.added.clear();
        join.begin_comparison(offer.locale, cx);
        self.show_table_form(
            Place::of(offer),
            Kind::Join(Box::new(join)),
            None,
            window,
            cx,
        );
    }

    pub(in crate::studio) fn reopen_compare(
        &mut self,
        node: &CatalogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(saved), Some(sources), Some(picker), Some(pin)) = (
            saved_compare(node),
            compare_sources(node),
            self.picker.as_ref(),
            DraftPin::current(self),
        ) else {
            return;
        };
        let sources = sources.map(Clone::clone);
        let left = &sources[0];
        let tables = self.comparison_tables(picker);
        let locale = picker.filter.locale;
        let slot = picker.target.slot.clone();
        let lease = self
            .tabular_metadata
            .as_ref()
            .map(|attached| attached.lease.clone());
        let place = Place {
            pin,
            slot,
            locale,
            known: lease.map(|lease| (left.clone(), lease)),
        };
        let live = self.visit_two_tables(&sources);
        let (sides, authority, unavailable) = if let Some(live) = live {
            (live.sides, Some(live.authority), [None; 2])
        } else {
            let (sides, unavailable) = self.unavailable_compare_sources(&sources, locale);
            (sides, None, unavailable)
        };
        let mut compare = CompareForm::new(&sides, unavailable, locale, cx);
        compare.rows = saved.rows;
        compare.columns_accepted = true;
        let CompareStatus {
            name,
            only_left,
            only_right,
            same,
        } = saved.status;
        let restored = [name, only_left, only_right, same];
        compare.names =
            std::array::from_fn(|at| Name::new(&restored[at], STATUS_NAMES[at], true, locale, cx));
        let mut join = Join::from_tables(sources, tables, false, sides, authority, Vec::new(), cx);
        self.show_saved_pairs(&mut join, saved.pairs, locale, cx);
        // The Join helper resolves authenticated pins in one operation.
        // Value pairs use the same resolution and their own stable control IDs.
        let n = join.pairs.len();
        let value_pairs = saved
            .values
            .iter()
            .map(|value| JoinPair {
                left: value.left.clone(),
                right: value.right.clone(),
                compare: value.compare,
            })
            .collect();
        self.show_saved_pairs(&mut join, value_pairs, locale, cx);
        let values = join.pairs.split_off(n);
        for (mut pair, value) in values.into_iter().zip(saved.values) {
            pair.enable_details(cx);
            compare.add_value(
                pair,
                Some([value.label, value.left_name, value.right_name]),
                locale,
                cx,
            );
        }
        for pair in &mut join.pairs {
            pair.enable_details(cx);
        }
        join.comparison = Some(compare);
        join.pair_edited = true;
        self.show_table_form(place, Kind::Join(Box::new(join)), Some(node), window, cx);
    }

    pub(super) fn unavailable_compare_sources(
        &mut self,
        sources: &[Id; 2],
        locale: Locale,
    ) -> ([Side; 2], [Option<Msg>; 2]) {
        let [(left, first), (right, second)] = sources
            .each_ref()
            .map(|source| self.compare_source_state(source, locale));
        let problems = if first.is_none() && second.is_none() {
            [Some(NEED_TABLE), None]
        } else {
            [first, second]
        };
        ([left, right], problems)
    }

    fn compare_source_state(&mut self, id: &Id, locale: Locale) -> (Side, Option<Msg>) {
        let missing = || Side {
            name: locale
                .label(Msg::Source("Table unavailable", "Bảng không khả dụng"))
                .into(),
            columns: Vec::new(),
        };
        let Some(draft) = self.document.editable() else {
            return (missing(), Some(SOURCE_GONE));
        };
        let vars = draft.document().variables();
        let Some(var) = vars.iter().find(|var| &var.id == id) else {
            return (missing(), Some(SOURCE_GONE));
        };
        let mut side = Side {
            name: file_form::variable_label(var, &file_form::name_counts(vars)),
            columns: Vec::new(),
        };
        if var.ty != Scalar::DataTable {
            return (side, Some(SOURCE_TYPE));
        }
        if let Some(table) = self.columns_of(id, false)
            && let Some(attached) = self.tabular_metadata.as_mut()
        {
            table.retire(attached);
            side.columns = table.columns;
        }
        let problem = side.columns.is_empty().then_some(NEED_TABLE);
        (side, problem)
    }

    pub(super) fn compare_settings(
        &self,
        form: &TableForm,
        join: &Join,
        compare: &CompareForm,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let theme = parts.theme;
        let mut blocks = vec![
            self.join_sources(form, join, parts, cx).into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(effect::settings(form, theme))
                .child(
                    self.match_heading(
                        join,
                        compare,
                        (
                            locale,
                            form.preview
                                .shown
                                .as_ref()
                                .is_some_and(|shown| shown.effect.title.is_some()),
                        ),
                        parts,
                        cx,
                    ),
                )
                .into_any_element(),
        ];
        for (at, pair) in join.pairs.iter().enumerate() {
            blocks.push(
                self.pair_card(form, join, at, pair, parts, cx)
                    .into_any_element(),
            );
        }
        let more = |value, id, label, full, stop| {
            self.add_button(
                id,
                label,
                full,
                stop,
                move |form, window, cx| {
                    let locale = form.place.locale;
                    let Some(join) = form.join_mut() else { return };
                    let pair = join.comparison_pair(value, None, cx);
                    let first = pair.focus[0].clone();
                    if value {
                        join.comparison
                            .as_mut()
                            .unwrap()
                            .add_value(pair, None, locale, cx);
                    } else {
                        join.pairs.push(pair);
                    }
                    join.pair_edited = true;
                    join.suggest_names(locale, cx);
                    let at = if value {
                        3 + join.pairs.len() + join.comparison.as_ref().unwrap().values.len()
                    } else {
                        1 + join.pairs.len()
                    };
                    window.focus(&first, cx);
                    form.scroll.scroll_to_item(at);
                },
                cx,
            )
            .into_any_element()
        };
        blocks.push(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .children(
                    form.preview
                        .duplicate
                        .as_ref()
                        .map(|words| problem_line("compare-duplicate-key", words.clone(), theme)),
                )
                .child(more(
                    false,
                    "compare-add-key",
                    say("Add match column", "Thêm cột ghép"),
                    (join.pairs.len() >= MAX_JOIN_PAIRS)
                        .then(|| say("Use up to 8 match pairs.", "Dùng tối đa 8 cặp ghép.")),
                    &join.add_focus,
                ))
                .into_any_element(),
        );
        let unaccepted = join.unaccepted_columns();
        blocks.push(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .child(parts.section("compare-values-heading", say("Compare", "So sánh")))
                .children(form.preview.compare_left_out().map(|left_out| {
                    let label = say("Not compared", "Không so sánh");
                    let names = join.preview_names();
                    let omitted = left_out.columns.iter().zip(names).flat_map(|(columns, name)| {
                        columns.iter().map(move |column| format!("{column} ({name})"))
                    }).collect::<Vec<_>>();
                    div()
                        .id("compare-left-out")
                        .debug_selector(|| "compare-left-out".into())
                        .role(Role::Label)
                        .aria_label(format!("{label}\n{}", left_out.detail.join("\n")))
                        .text_size(px(metrics::CAPTION))
                        .line_height(px(metrics::CAPTION_LINE))
                        .text_color(rgb(theme.muted))
                        .children((!omitted.is_empty()).then(|| format!("{label}: {}", omitted.join(", "))))
                }))
                .children(unaccepted.map(|_| {
                    let words = match locale {
                        Locale::En => format!(
                            "One step compares up to {MAX_COMPARE_VALUES} columns. Change the columns below if you need one of the columns left out."
                        ),
                        Locale::Vi => format!(
                            "Một bước so sánh tối đa {MAX_COMPARE_VALUES} cột. Hãy đổi cột bên dưới nếu bạn cần cột bị bỏ qua."
                        ),
                    };
                    problem_line("compare-too-many", words, theme)
                }))
                .children(unaccepted.filter(|_| form.preview.compare_left_out().is_some()).map(|stop| {
                    let accept = Parts::new(theme, Density::Compact)
                        .button(
                            "compare-accept-columns",
                            Button::Secondary,
                            say("Use the columns below", "Dùng các cột bên dưới"),
                            None,
                        )
                        .debug_selector(|| "compare-accept-columns".into())
                        .track_focus(stop)
                        .on_click(cx.listener(|studio, _, window, cx| {
                            if studio.table_form_current(window, cx)
                                && let Some(form) =
                                    studio.picker.as_mut().and_then(|p| p.table_form.as_mut())
                                && form.preview.compare_left_out().is_some()
                                && let Some(join) = form.join_mut()
                                && join.unaccepted_columns().is_some()
                                && let Some(compare) = join.comparison.as_mut()
                            {
                                // Consent acknowledges the columns of the current preview.
                                join.pair_edited = true;
                                compare.columns_accepted = true;
                                window.focus(&compare.add_value_focus, cx);
                                form.problem = None;
                                form.before.edited = true;
                                cx.notify();
                            }
                        }));
                    div().flex().flex_none().child(accept)
                }))
                .into_any_element(),
        );
        for (at, value) in compare.values.iter().enumerate() {
            blocks.push(
                self.pair_card(form, join, join.pairs.len() + at, &value.pair, parts, cx)
                    .into_any_element(),
            );
        }
        blocks.push(more(
            true,
            "compare-add-value",
            say("Add comparison column", "Thêm cột so sánh"),
            (compare.values.len() >= MAX_COMPARE_VALUES).then(|| {
                say(
                    "Use up to 16 comparison pairs.",
                    "Dùng tối đa 16 cặp so sánh.",
                )
            }),
            &compare.add_value_focus,
        ));
        let choice = |at, id, label, rows| {
            self.choice_segment(
                id,
                label,
                rows == compare.rows,
                &compare.show_focus[at],
                move |form| {
                    if let Some(compare) = form.join_mut().and_then(|join| join.comparison.as_mut())
                    {
                        compare.rows = rows;
                    }
                },
                cx,
            )
        };
        blocks.push(
            self.two_choices(
                say("Show", "Hiện"),
                [
                    choice(
                        0,
                        "compare-different",
                        say("Only differences", "Chỉ chênh lệch"),
                        CompareRows::Different,
                    ),
                    choice(
                        1,
                        "compare-all",
                        say("All rows", "Mọi hàng"),
                        CompareRows::All,
                    ),
                ],
                theme,
            )
            .into_any_element(),
        );
        let names = say("Names in the result", "Tên trong kết quả");
        let open = compare.names_open;
        let disclosure = Parts::new(theme, Density::Compact)
            .button(
                "compare-names",
                Button::Quiet,
                names,
                Some(if open {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                }),
            )
            .debug_selector(|| "compare-names".into())
            .track_focus(&compare.names_focus)
            .aria_expanded(open)
            .on_click(cx.listener(|studio, _, window, cx| {
                studio.change_table_form(window, cx, |form, _, _| {
                    if let Some(compare) = form.join_mut().and_then(|join| join.comparison.as_mut())
                    {
                        compare.names_open = !compare.names_open;
                    }
                });
            }));
        blocks.push(
            div()
                .flex()
                .flex_none()
                .child(disclosure)
                .into_any_element(),
        );
        if open {
            let labels = (0..compare.values.len())
                .flat_map(|_| VALUE_NAMES)
                .chain(STATUS_NAMES);
            let compact = Parts::new(theme, Density::Compact);
            for (at, (field, label)) in compare.names().zip(labels).enumerate() {
                // The heading is in the block of the first field, so that the
                // keyboard brings both into view.
                let heading = (at % VALUE_NAMES.len() == 0)
                    .then(|| at / VALUE_NAMES.len())
                    .filter(|&value| value <= compare.values.len())
                    .map(|value| {
                        let words = compare.values.get(value).map_or_else(
                            || say("Status of each row", "Trạng thái của mỗi hàng").to_owned(),
                            |one| pair_words(&one.pair, &join.sides, value + 1, locale),
                        );
                        compact
                            .section(("compare-name-heading", value), words)
                            .debug_selector(move || format!("compare-name-heading-{value}"))
                    });
                let problem = form
                    .problem
                    .as_ref()
                    .filter(|p| p.at == Spot::CompareName(at));
                let text = locale.label(label);
                let group = parts.field_group(
                    ("compare-name-field", at),
                    text,
                    field.field.input.clone(),
                    None,
                );
                blocks.push(
                    div()
                        .flex_none()
                        .children(heading)
                        .child(group)
                        .children(problem.map(|problem| {
                            problem_line("compare-name-problem", problem.words, theme)
                        }))
                        .into_any_element(),
                );
            }
        }
        blocks
    }
}

impl Join {
    /// When no column names coincide, the user still needs both tables
    /// before choosing a key. Only stage a probe for that unfinished pair.
    pub(in crate::studio::table_form) fn compare_probe(&self) -> Option<CompareTables> {
        let [pair] = self.pairs.as_slice() else {
            return None;
        };
        if pair.columns.iter().all(Option::is_some) || self.authority().is_none() {
            return None;
        }
        let probe = self.probe()?;
        let mut name = "Status".to_string();
        while self.sides[0].columns.iter().any(|c| c.caption == name) {
            name.push('_');
        }
        Some(CompareTables {
            pairs: probe.pairs,
            values: Vec::new(),
            rows: CompareRows::Different,
            status: CompareStatus {
                name,
                only_left: "A".into(),
                only_right: "B".into(),
                same: "Same".into(),
            },
        })
    }
}
