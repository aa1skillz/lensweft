//! Group: which rows share one row of the result, and what is worked out for
//! them, each in a column with a name.
use super::*;
use crate::ui::parts::{Density, Parts};
use lensweft_editor::workflow::{
    column_identity::{authoring_provider::TypedTableApplyIssue, saved::grouping_options},
    typed_table::{
        Calculation, CellCompare, EmptyKeys, GroupKey, MAX_AVERAGE_DECIMALS, MAX_TYPED_RULES,
        NamedCalculation, TypedGroup, TypedTableConfig, TypedTableIssue, UnfitCells, Work,
        saved_typed_table,
    },
};
use one_table::{Chosen, ItemField, OneTable};
use rules::readings;
use view::{Choices, Pick, problem_line};

/// The blocks of the settings above the first key.
const BEFORE_KEYS: usize = 2;
/// The bytes that the name of a new column can have.
const MOST_NAME: usize = 128;
const COLUMN_NAME: Msg = Msg::Source("Column name", "Tên cột");
const EXACT: CellCompare = CellCompare::Text { ignore_case: false };

pub(super) const NAME: Msg = Msg::Source("Group rows", "Nhóm hàng");
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("Grouped rows", "Hàng đã nhóm"),
}];
/// `Failure::UnfitCell`, with the setting that answers it.
/// Numbers fit every calculation that reads a column, so only days are not for
/// all of them.
pub(super) const READ_AS_DAYS: Msg = Msg::Source(
    "Another calculation reads this column as days, and a step reads a column in one way. Choose another column here.",
    "Phép tính khác đang đọc cột này dạng ngày, và một bước chỉ đọc một cột theo một cách. Hãy chọn cột khác ở đây.",
);
pub(super) const UNFIT: Msg = Msg::Source(
    "A calculation has a cell that it cannot read, and the step would stop there. Change how the column is read, or choose \"Pass over\" under \"Cells it cannot read\".",
    "Một phép tính có ô không đọc được, và bước sẽ dừng ở đó. Hãy đổi cách đọc cột, hoặc chọn \"Bỏ qua\" ở mục \"Ô không đọc được\".",
);

/// What can be worked out, in the order of the list. None counts the rows.
const WORKS: [Option<Work>; 6] = [
    None,
    Some(Work::CountFilled),
    Some(Work::Total),
    Some(Work::Average { decimals: 2 }),
    Some(Work::Smallest),
    Some(Work::Largest),
];

pub(super) struct KeyRow {
    /// Stays the same when other rows go, for the ids of the controls.
    key: usize,
    pub(super) chosen: Chosen,
    ignore_case: bool,
    ignore_spaces: bool,
    /// The column, Remove, any case and extra spaces.
    focus: [FocusHandle; 4],
}

pub(super) struct WorkRow {
    key: usize,
    work: Option<Work>,
    pub(super) chosen: Chosen,
    pub(super) compare: CellCompare,
    pub(super) name: ValueField,
    /// The name as the form made it. Another one is that of the user and stays.
    made: String,
    /// The name in the saved step, which can have spaces around it.
    saved: Option<String>,
    /// The work, the column, Remove, the reading and the decimals.
    focus: [FocusHandle; 5],
}

pub(super) struct Group {
    pub(super) table: OneTable,
    pub(super) keys: Vec<KeyRow>,
    pub(super) works: Vec<WorkRow>,
    pub(super) empty: EmptyKeys,
    pub(super) empty_seen: Option<bool>,
    empty_open: bool,
    unfit: UnfitCells,
    next_key: usize,
    /// One more key, share, leave out, one more calculation, stop, pass over, more.
    focus: [FocusHandle; 7],
}

fn new_stop(cx: &mut Context<Studio>) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

fn work_words(work: Option<Work>, locale: Locale) -> &'static str {
    locale.label(match work {
        None => Msg::Source("Count the rows", "Đếm hàng"),
        Some(Work::CountFilled) => Msg::Source("Count filled cells", "Đếm ô có dữ liệu"),
        Some(Work::Total) => Msg::Source("Total", "Tổng"),
        Some(Work::Average { .. }) => Msg::Source("Average", "Trung bình"),
        Some(Work::Smallest) => Msg::Source("Smallest", "Nhỏ nhất"),
        Some(Work::Largest) => Msg::Source("Largest", "Lớn nhất"),
    })
}

/// The ways to read a column of this kind for this work. Counting reads none.
fn work_readings(work: Option<Work>, kind: Scalar) -> Vec<CellCompare> {
    let mut ways = readings(kind);
    ways.retain(|way| match work {
        None | Some(Work::CountFilled) => false,
        Some(Work::Total | Work::Average { .. }) => matches!(way, CellCompare::Number(_)),
        Some(Work::Smallest | Work::Largest) => !matches!(way, CellCompare::Text { .. }),
    });
    ways
}

/// Whether the list of columns has this one for this work.
fn can_read(work: Option<Work>, kind: Scalar) -> bool {
    work != Some(Work::CountFilled) || kind == Scalar::Text
}

impl KeyRow {
    fn new(key: usize, cx: &mut Context<Studio>) -> Self {
        Self {
            key,
            chosen: Chosen::default(),
            ignore_case: false,
            ignore_spaces: true,
            focus: std::array::from_fn(|_| new_stop(cx)),
        }
    }
}

impl WorkRow {
    fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let [work, column, remove, reading, decimals] = self.focus.clone();
        let mut stops = vec![work];
        if self.work.is_some() {
            stops.push(column);
        }
        stops.push(remove);
        if self.work.is_some_and(|work| work != Work::CountFilled) {
            stops.push(reading);
        }
        if matches!(self.work, Some(Work::Average { .. })) {
            stops.push(decimals);
        }
        stops.push(self.name.input.focus_handle(cx));
        stops
    }

    /// A name that says what the column holds, unless the user gave one.
    fn name_it(
        &mut self,
        table: &OneTable,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        let now = self.name.input.read(cx).value().to_owned();
        if now != self.made {
            return;
        }
        self.made = self.usual_name(table, locale);
        let made = self.made.clone();
        self.name.input.update(cx, |input, cx| {
            input.restore_value(&made, window, cx);
        });
    }

    /// Later steps find the column by its name, so a saved one stays as it is.
    fn typed_name(&self, cx: &App) -> String {
        let name = self.name.input.read(cx).value();
        match self.saved.as_deref() == Some(name) {
            true => name.to_owned(),
            false => name.trim().to_owned(),
        }
    }

    fn usual_name(&self, table: &OneTable, locale: Locale) -> String {
        let words = match self.work {
            None => return locale.label(Msg::Source("Count", "Số hàng")).to_owned(),
            Some(Work::CountFilled) => locale.label(Msg::Source("Filled", "Số ô có dữ liệu")),
            work => work_words(work, locale),
        };
        let column = Column::find(&table.columns, self.chosen.column.as_ref());
        match column {
            Some(at) => {
                let mut name = format!("{words} {}", table.columns[at].caption);
                name.truncate(name.floor_char_boundary(MOST_NAME));
                name
            }
            None => words.to_owned(),
        }
    }
}

impl Group {
    fn new(table: OneTable, cx: &mut Context<Studio>) -> Self {
        Self {
            table,
            keys: Vec::new(),
            works: Vec::new(),
            empty: EmptyKeys::Share,
            empty_seen: None,
            empty_open: false,
            unfit: UnfitCells::Refuse,
            next_key: 0,
            focus: std::array::from_fn(|_| new_stop(cx)),
        }
    }

    pub(super) fn take_table(&mut self, table: OneTable, locale: Locale) {
        let before = std::mem::replace(&mut self.table, table);
        for row in &mut self.keys {
            row.chosen.follow(&before, &self.table, locale);
        }
        for at in 0..self.works.len() {
            let row = &mut self.works[at];
            if row.chosen.follow(&before, &self.table, locale).is_some() {
                self.settle(at);
            }
        }
    }

    fn fresh_key(&mut self) -> usize {
        self.next_key += 1;
        self.next_key - 1
    }

    fn add_key(&mut self, cx: &mut Context<Studio>) -> &mut KeyRow {
        let key = self.fresh_key();
        self.keys.push(KeyRow::new(key, cx));
        self.keys.last_mut().expect("just added")
    }

    fn add_work(
        &mut self,
        work: Option<Work>,
        name: Option<&str>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> &mut WorkRow {
        let key = self.fresh_key();
        let mut row = WorkRow {
            key,
            work,
            chosen: Chosen::default(),
            compare: EXACT,
            name: ValueField::named(name.unwrap_or_default(), locale.label(COLUMN_NAME), cx),
            made: String::new(),
            saved: name.map(str::to_owned),
            focus: std::array::from_fn(|_| new_stop(cx)),
        };
        if name.is_none() {
            row.made = row.usual_name(&self.table, locale);
            row.name = ValueField::named(&row.made, locale.label(COLUMN_NAME), cx);
        }
        row.name
            .input
            .update(cx, |input, _| input.show_start_at_rest());
        self.works.push(row);
        self.settle(self.works.len() - 1);
        self.works.last_mut().expect("just added")
    }

    fn key_mut(&mut self, key: usize) -> Option<&mut KeyRow> {
        self.keys.iter_mut().find(|row| row.key == key)
    }

    /// Whether some calculation reads numbers or dates.
    fn reads_values(&self) -> bool {
        let mut works = self.works.iter().filter_map(|row| row.work);
        works.any(|work| work != Work::CountFilled)
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let mut names = self.works.iter();
        names.any(|row| row.name.input.read(cx).is_composing())
    }

    /// The source, the heading, each key, one more key, empty keys, the second
    /// heading, each calculation, one more, cells that cannot be read.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let [add_key, share, leave, add_work, stop, pass, more] = self.focus.clone();
        let mut blocks = vec![Vec::new(), Vec::new()];
        blocks.extend(self.keys.iter().map(|row| row.focus.to_vec()));
        blocks.push(vec![add_key]);
        if !self.keys.is_empty() {
            let mut choices = vec![more];
            if self.empty_seen == Some(true) || self.empty_open {
                choices.extend([share, leave]);
            }
            blocks.push(choices);
        }
        blocks.push(Vec::new());
        blocks.extend(self.works.iter().map(|row| row.stops(cx)));
        blocks.push(vec![add_work]);
        if self.reads_values() {
            blocks.push(vec![stop, pass]);
        }
        blocks
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        if let Some(row) = self.keys.iter().find(|row| row.key == key) {
            return (part == Part::Column).then(|| row.focus[0].clone());
        }
        let row = self.works.iter().find(|row| row.key == key)?;
        let at = match part {
            Part::Operator => 0,
            Part::Column => 1,
            Part::Reading => 3,
            Part::Decimals => 4,
            Part::Value(_) => return None,
        };
        Some(row.focus[at].clone())
    }

    /// The column of a key. Of a calculation the column when it is missing, and
    /// otherwise the name.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        if let Some(row) = self.keys.get(at) {
            return Some(row.focus[0].clone());
        }
        let at = at - self.keys.len();
        let row = self.works.get(at)?;
        if row.work.is_some() && (row.chosen.live(&self.table).is_none() || self.clashes(at)) {
            return Some(row.focus[1].clone());
        }
        Some(row.name.input.focus_handle(cx))
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<TypedTableConfig, Problem> {
        let wrong = |at: usize| {
            move || Problem {
                at: Spot::Item(at),
                words: locale.label(CHOOSE_COLUMN),
            }
        };
        let mut keys = Vec::with_capacity(self.keys.len());
        for (at, row) in self.keys.iter().enumerate() {
            keys.push(GroupKey {
                column: row.chosen.live(&self.table).ok_or_else(wrong(at))?,
                ignore_case: row.ignore_case,
                ignore_spaces: row.ignore_spaces,
            });
        }
        let mut calculations = Vec::with_capacity(self.works.len());
        for (at, row) in self.works.iter().enumerate() {
            let calculation = match row.work {
                None => Calculation::CountRows,
                Some(work) => {
                    let column = row.chosen.live(&self.table);
                    let column = column.ok_or_else(wrong(self.keys.len() + at))?;
                    if self.clashes(at) {
                        return Err(Problem {
                            at: Spot::Item(self.keys.len() + at),
                            words: locale.label(READ_AS_DAYS),
                        });
                    }
                    Calculation::Of {
                        column,
                        work,
                        compare: row.compare,
                    }
                }
            };
            calculations.push(NamedCalculation {
                name: row.typed_name(cx),
                calculation,
            });
        }
        Ok(TypedTableConfig::Group(TypedGroup {
            keys,
            empty: self.empty,
            unfit: self.unfit,
            calculations,
        }))
    }

    pub(super) fn refused(&self, issue: TypedTableApplyIssue, locale: Locale) -> Problem {
        use TypedTableIssue as E;

        let TypedTableApplyIssue::Config(error) = issue else {
            return Problem::form(STALE, locale);
        };
        let at = error.at.map_or(Spot::Form, Spot::Item);
        let (at, words) = match error.issue {
            E::DuplicateKey => (
                at,
                Msg::Source(
                    "This column is there already. Choose another one.",
                    "Cột này đã có. Hãy chọn cột khác.",
                ),
            ),
            E::Name => (
                at,
                Msg::Source(
                    "Give this column a name of one line that is not too long.",
                    "Hãy đặt cho cột này một tên trên một dòng và không quá dài.",
                ),
            ),
            E::SameName => (
                at,
                Msg::Source(
                    "The result has a column with this name already. Use another one.",
                    "Kết quả đã có cột tên này. Hãy dùng tên khác.",
                ),
            ),
            E::Column(_) | E::MixedSnapshot | E::Operator | E::OtherReading => (
                at,
                Msg::Source(
                    "This column cannot be read like that. Choose the column again.",
                    "Không đọc được cột theo cách này. Hãy chọn lại cột.",
                ),
            ),
            E::Count => (
                Spot::Form,
                Msg::Source(
                    "Add at least one calculation.",
                    "Thêm ít nhất một phép tính.",
                ),
            ),
            E::TooLarge => (
                Spot::Form,
                Msg::Source(
                    "These settings are too long to save. Use fewer columns.",
                    "Các cài đặt quá dài để lưu. Hãy dùng ít cột hơn.",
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

    /// The other calculations that read the column of this one.
    fn beside(&self, at: usize) -> impl Iterator<Item = &WorkRow> {
        let column = self.works[at].chosen.column.as_ref();
        let others = self.works.iter().enumerate();
        others.filter_map(move |(other, row)| {
            let same = row.chosen.column.as_ref().zip(column);
            let same = same.is_some_and(|(one, column)| one.same_column(column));
            let reads = row.work.is_some_and(|work| work != Work::CountFilled);
            (other != at && reads && same).then_some(row)
        })
    }

    fn kind(&self, row: &WorkRow) -> Scalar {
        let found = Column::find(&self.table.columns, row.chosen.column.as_ref());
        found.map_or(Scalar::Text, |at| self.table.columns[at].kind)
    }

    /// Whether another calculation reads the column in a way that this one
    /// cannot, like the first day and a total. A step reads a column in one way.
    fn clashes(&self, at: usize) -> bool {
        let row = &self.works[at];
        let ways = work_readings(row.work, self.kind(row));
        !ways.is_empty() && self.beside(at).any(|other| !ways.contains(&other.compare))
    }

    /// The user reads the column in this way. The other calculations follow,
    /// but not one with a way that this one does not have: its choice stays.
    fn read(&mut self, at: usize, way: CellCompare) {
        let row = &self.works[at];
        let mine = work_readings(row.work, self.kind(row));
        let Some(column) = row.chosen.column.clone() else {
            self.works[at].compare = way;
            return;
        };
        let kind = self.kind(row);
        for (other, row) in self.works.iter_mut().enumerate() {
            let mut same = row.chosen.column.iter();
            let same = same.any(|one| one.same_column(&column));
            let can = work_readings(row.work, kind).contains(&way);
            if other == at || same && can && mine.contains(&row.compare) {
                row.compare = way;
            }
        }
    }

    /// Make the reading of this calculation fit its work and its column.
    fn settle(&mut self, at: usize) {
        let row = &mut self.works[at];
        let found = Column::find(&self.table.columns, row.chosen.column.as_ref());
        let Some(found) = found else {
            // The field shows a reading that its list has.
            let ways = work_readings(row.work, Scalar::Text);
            if !ways.contains(&row.compare) {
                row.compare = ways.first().copied().unwrap_or(EXACT);
            }
            return;
        };
        let row = &self.works[at];
        let kind = self.table.columns[found].kind;
        if !can_read(row.work, kind) {
            self.works[at].chosen = Chosen::default();
            return;
        }
        let ways = work_readings(row.work, kind);
        // As another calculation reads this column, if that fits. The other one
        // stays as it is also when it does not.
        let wanted = self.beside(at).map(|row| row.compare).chain([row.compare]);
        let way = { wanted }.find(|way| ways.contains(way));
        self.works[at].compare = way.or(ways.first().copied()).unwrap_or(EXACT);
    }
}

/// The step in the words of version 2. One of version 1 compares every text as
/// it is and counts the rows.
fn saved_group(node: &CatalogAction) -> Option<TypedGroup> {
    if let Some(TypedTableConfig::Group(group)) = saved_typed_table(node) {
        return Some(group);
    }
    let (keys, count) = grouping_options(node)?;
    let keys = keys.into_iter().map(|column| GroupKey {
        column,
        ignore_case: false,
        ignore_spaces: false,
    });
    Some(TypedGroup {
        keys: keys.collect(),
        empty: EmptyKeys::Share,
        unfit: UnfitCells::Refuse,
        calculations: vec![NamedCalculation {
            name: count?,
            calculation: Calculation::CountRows,
        }],
    })
}

impl Studio {
    /// Open the form for a step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_group_form(
        &mut self,
        offer: &Rc<Offer>,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group = saved.and_then(saved_group);
        if saved.is_some() && group.is_none() {
            return;
        }
        let locale = offer.locale;
        let Some(table) = self.offered_table(offer) else {
            self.table_form_refused(locale, cx);
            return;
        };
        let mut form = Group::new(table, cx);
        if let Some(group) = group {
            self.show_saved_group(&mut form, group, locale, cx);
        } else {
            form.add_key(cx);
            form.add_work(None, None, locale, cx);
        }
        self.show_table_form(
            Place::of(offer),
            Kind::Group(Box::new(form)),
            saved,
            window,
            cx,
        );
    }

    fn show_saved_group(
        &self,
        form: &mut Group,
        group: TypedGroup,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        form.empty = group.empty;
        form.unfit = group.unfit;
        let keys = group.keys.iter().map(|key| key.column.clone()).collect();
        let keys = self.saved_choices(&form.table, keys, locale);
        for (key, chosen) in group.keys.into_iter().zip(keys) {
            let row = form.add_key(cx);
            row.chosen = chosen;
            row.ignore_case = key.ignore_case;
            row.ignore_spaces = key.ignore_spaces;
        }
        let columns = group.calculations.iter();
        let columns = columns.filter_map(|one| Some(one.column()?.0.clone()));
        let columns = self.saved_choices(&form.table, columns.collect(), locale);
        let mut columns = columns.into_iter();
        for one in group.calculations {
            let (work, compare) = match one.calculation {
                Calculation::CountRows => (None, EXACT),
                Calculation::Of { work, compare, .. } => (Some(work), compare),
            };
            let row = form.add_work(work, Some(&one.name), locale, cx);
            row.compare = compare;
            if work.is_some() {
                row.chosen = columns.next().unwrap_or_default();
            }
        }
    }

    /// The blocks of the settings, one for each of `Group::blocks`.
    pub(super) fn group_settings(
        &self,
        form: &TableForm,
        group: &Group,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let heading = |words: &'static str| {
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(words)
        };
        let [add_key, share, leave, add_work, stop, pass, empty_more] = &group.focus;
        let set = |change: fn(&mut Group)| {
            move |form: &mut TableForm| {
                if let Some(group) = form.group_mut() {
                    change(group);
                }
            }
        };
        let source = self.source_block(form, &group.table.source, parts, cx);
        let mut blocks = vec![source.into_any_element()];
        blocks.push(
            effect::settings(form, theme)
                .unwrap_or_else(div)
                .into_any_element(),
        );
        let keys = group.keys.iter().enumerate();
        let keys = keys.map(|(at, row)| self.group_key_card(form, group, at, row, parts, cx));
        blocks.extend(keys.map(IntoElement::into_any_element));
        let full = (group.keys.len() >= MAX_TYPED_RULES).then(|| {
            say(
                "One step has at most 32 columns.",
                "Một bước có tối đa 32 cột.",
            )
        });
        let more = self.add_button(
            "group-add-key",
            if group.keys.is_empty() {
                say("Add a column", "Thêm cột")
            } else {
                say("And another column", "Và một cột nữa")
            },
            full,
            add_key,
            |form, window, cx| {
                let Some(group) = form.group_mut() else {
                    return;
                };
                let first = group.add_key(cx).focus[0].clone();
                let last = group.keys.len() - 1;
                window.focus(&first, cx);
                form.scroll.scroll_to_item(BEFORE_KEYS + last);
            },
            cx,
        );
        blocks.push(more.into_any_element());
        if !group.keys.is_empty() {
            let shares = group.empty == EmptyKeys::Share;
            let empty = self.two_choices(
                say("Rows with nothing there", "Hàng để trống ở đó"),
                [
                    self.choice_segment(
                        "group-share",
                        say("Share a row", "Chung một hàng"),
                        shares,
                        share,
                        set(|group| group.empty = EmptyKeys::Share),
                        cx,
                    ),
                    self.choice_segment(
                        "group-leave-out",
                        say("Leave out", "Bỏ ra"),
                        !shares,
                        leave,
                        set(|group| group.empty = EmptyKeys::LeaveOut),
                        cx,
                    ),
                ],
                theme,
            );
            let opened = group.empty_seen == Some(true) || group.empty_open;
            let label = say("Empty key settings", "Tùy chọn khóa trống");
            let more = Parts::new(theme, ui::parts::Density::Compact)
                .button(
                    "group-more",
                    ui::parts::Button::Quiet,
                    label,
                    Some(if opened {
                        Icon::Expanded
                    } else {
                        Icon::Collapsed
                    }),
                )
                .aria_expanded(opened)
                .track_focus(empty_more)
                .key_context("ActivateChoice")
                .on_click(cx.listener(|studio, _, w, cx| studio.toggle_group_empty(w, cx)))
                .on_action(cx.listener(|studio, _: &ActivateChoice, w, cx| {
                    studio.toggle_group_empty(w, cx)
                }));
            blocks.push(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .w_full()
                    .child(more)
                    .children(opened.then_some(empty))
                    .into_any_element(),
            );
        }
        blocks.push(heading(say("Work out", "Tính")).into_any_element());
        let works = group.works.iter().enumerate();
        let works = works.map(|(at, row)| self.work_card(form, group, at, row, parts, cx));
        blocks.extend(works.map(IntoElement::into_any_element));
        let full = (group.works.len() >= MAX_TYPED_RULES).then(|| {
            say(
                "One step has at most 32 calculations.",
                "Một bước có tối đa 32 phép tính.",
            )
        });
        let more = self.add_button(
            "group-add-work",
            say("Add a calculation", "Thêm phép tính"),
            full,
            add_work,
            move |form, window, cx| {
                let Some(group) = form.group_mut() else {
                    return;
                };
                // The rows are counted once; a total is asked for next.
                let counted = group.works.iter().any(|row| row.work.is_none());
                let work = counted.then_some(Work::Total);
                let first = group.add_work(work, None, locale, cx).focus[0].clone();
                window.focus(&first, cx);
                let place = group.blocks(cx);
                let mut place = place.iter();
                let place = place.position(|stops| stops.first() == Some(&first));
                form.scroll.scroll_to_item(place.unwrap_or_default());
            },
            cx,
        );
        blocks.push(more.into_any_element());
        if group.reads_values() {
            let stops = group.unfit == UnfitCells::Refuse;
            let unfit = self.two_choices(
                say("Cells it cannot read", "Ô không đọc được"),
                [
                    self.choice_segment(
                        "group-refuse",
                        say("Stop", "Dừng"),
                        stops,
                        stop,
                        set(|group| group.unfit = UnfitCells::Refuse),
                        cx,
                    ),
                    self.choice_segment(
                        "group-pass-over",
                        say("Pass over", "Bỏ qua"),
                        !stops,
                        pass,
                        set(|group| group.unfit = UnfitCells::PassOver),
                        cx,
                    ),
                ],
                theme,
            );
            let empty = div()
                .debug_selector(|| "group-empty-cells".into())
                .text_color(rgb(theme.muted))
                .child(say(
                    "Empty cells are always passed over.",
                    "Ô trống luôn được bỏ qua.",
                ));
            let unfit = div().flex().flex_col().gap_1().child(unfit).child(empty);
            blocks.push(unfit.into_any_element());
        }
        blocks
    }

    fn group_key_card(
        &self,
        form: &TableForm,
        group: &Group,
        at: usize,
        row: &KeyRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = row.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Column", "Cột"), at + 1);
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let [column, remove, case, spaces] = &row.focus;
        let choose: Pick = Rc::new(move |form, at, _, _| {
            let Some(Group { table, keys, .. }) = form.group_mut() else {
                return;
            };
            let row = keys.iter_mut().find(|row| row.key == key);
            let mut columns = table.columns.iter().filter(|c| c.kind == Scalar::Text);
            if let Some((row, column)) = row.zip(columns.nth(at)) {
                row.chosen.set(column);
            }
        });
        let column = self.column_field(
            form,
            // Only texts share a row.
            (&group.table, &row.chosen, |kind| kind == Scalar::Text),
            ItemField {
                place: Open::Rule(key, Part::Column),
                id: format!("group-{key}-column").into(),
                label: name.clone().into(),
                focus: column,
            },
            parts,
            choose,
            cx,
        );
        let remove = self.item_button(
            format!("group-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            remove,
            move |form, window, cx| {
                let Some(group) = form.group_mut() else {
                    return;
                };
                let Some(at) = group.keys.iter().position(|row| row.key == key) else {
                    return;
                };
                group.keys.remove(at);
                // To the column that took its place, or the one before.
                let next = group.keys.get(at).or(group.keys.last());
                let next = next.map_or(&group.focus[0], |row| &row.focus[1]);
                window.focus(next, cx);
            },
            cx,
        );
        let check = |id: &str, words, on, focus: &FocusHandle, turn: fn(&mut KeyRow)| {
            let id = format!("group-{key}-{id}");
            Parts::new(theme, Density::Compact)
                .check(SharedString::from(id.clone()), words, on)
                .debug_selector(move || id)
                .track_focus(focus)
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.change_table_form(window, cx, |form, _, _| {
                        if let Some(row) = form.group_mut().and_then(|group| group.key_mut(key)) {
                            turn(row);
                        }
                    });
                }))
        };
        effect::sentence(format!("group-{key}"), name)
            .child(
                effect::line()
                    .child(parts.caption(say("Group by", "Nhóm theo")))
                    .child(column)
                    .child(remove),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_4()
                    .child(check(
                        "case",
                        say("Any case", "Không phân biệt hoa thường"),
                        row.ignore_case,
                        case,
                        |row| row.ignore_case = !row.ignore_case,
                    ))
                    .child(check(
                        "spaces",
                        say("Ignore extra spaces", "Bỏ qua khoảng trắng thừa"),
                        row.ignore_spaces,
                        spaces,
                        |row| row.ignore_spaces = !row.ignore_spaces,
                    )),
            )
            .children(problem.map(|problem| problem_line("group-problem", problem.words, theme)))
    }

    fn work_card(
        &self,
        form: &TableForm,
        group: &Group,
        at: usize,
        row: &WorkRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = row.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Calculation", "Phép tính"), at + 1);
        let place = Spot::Item(group.keys.len() + at);
        let problem = form.problem.as_ref().filter(|p| p.at == place);
        let problem = problem.map(|problem| problem.words);
        let clash = || group.clashes(at).then(|| locale.label(READ_AS_DAYS));
        let problem = problem.or_else(clash);
        let [
            work_focus,
            column_focus,
            remove,
            reading_focus,
            decimals_focus,
        ] = &row.focus;
        let id = |part: &str| SharedString::from(format!("work-{key}-{part}"));
        let named = |part: &str| SharedString::from(format!("{name}, {part}"));

        let same = |work: &Option<Work>| match (work, row.work) {
            (Some(Work::Average { .. }), Some(Work::Average { .. })) => true,
            (work, now) => *work == now,
        };
        let works = Choices {
            place: Open::Rule(key, Part::Operator),
            id: id("work"),
            label: named(say("what to work out", "tính gì")),
            words: work_words(row.work, locale).into(),
            chosen: WORKS.iter().position(same),
            items: WORKS
                .iter()
                .map(|work| work_words(*work, locale).into())
                .collect(),
        };
        let choose_work: Pick = Rc::new(move |form, choice, window, cx| {
            let locale = form.place.locale;
            let Some(group) = form.group_mut() else {
                return;
            };
            let Some(at) = group.works.iter().position(|row| row.key == key) else {
                return;
            };
            group.works[at].work = WORKS[choice];
            group.settle(at);
            group.works[at].name_it(&group.table, locale, window, cx);
        });
        let works = self.choice(form, works, work_focus, parts, choose_work, cx);

        let work = row.work;
        let choose_column: Pick = Rc::new(move |form, choice, window, cx| {
            let locale = form.place.locale;
            let Some(group) = form.group_mut() else {
                return;
            };
            let Some(at) = group.works.iter().position(|row| row.key == key) else {
                return;
            };
            let columns = group.table.columns.iter();
            let mut columns = columns.filter(|c| can_read(work, c.kind));
            let Some(column) = columns.nth(choice) else {
                return;
            };
            group.works[at].chosen.set(column);
            group.settle(at);
            group.works[at].name_it(&group.table, locale, window, cx);
        });
        let column = work.map(|_| {
            self.column_field(
                form,
                (&group.table, &row.chosen, |kind| can_read(work, kind)),
                ItemField {
                    place: Open::Rule(key, Part::Column),
                    id: id("column"),
                    label: named(say("column", "cột")),
                    focus: column_focus,
                },
                parts,
                choose_column,
                cx,
            )
        });
        let kind = group.kind(row);
        let mut ways = work_readings(work, kind);
        // One reading is for every calculation of the column that agrees.
        for other in group.beside(at) {
            let theirs = work_readings(other.work, kind);
            ways.retain(|way| other.compare != row.compare || theirs.contains(way));
        }
        let reading = (!ways.is_empty()).then(|| {
            self.reading_field(
                form,
                (ways, row.compare),
                ItemField {
                    place: Open::Rule(key, Part::Reading),
                    id: id("reading"),
                    label: named(say("how to read the cells", "cách đọc ô")),
                    focus: reading_focus,
                },
                parts,
                move |form, way, _| {
                    let Some(group) = form.group_mut() else {
                        return;
                    };
                    let mut works = group.works.iter();
                    if let Some(at) = works.position(|row| row.key == key) {
                        group.read(at, way);
                    }
                },
                cx,
            )
        });
        let decimals = match work {
            Some(Work::Average { decimals }) => {
                let words = |places: u8| match (locale, places) {
                    (Locale::En, 0) => "whole number".to_owned(),
                    (Locale::En, 1) => "1 decimal".to_owned(),
                    (Locale::En, _) => format!("{places} decimals"),
                    (Locale::Vi, 0) => "số nguyên".to_owned(),
                    (Locale::Vi, _) => format!("{places} chữ số thập phân"),
                };
                let choices = Choices {
                    place: Open::Rule(key, Part::Decimals),
                    id: id("decimals"),
                    label: named(say("decimals", "số chữ số thập phân")),
                    words: words(decimals).into(),
                    chosen: Some(usize::from(decimals)),
                    items: (0..=MAX_AVERAGE_DECIMALS)
                        .map(|places| words(places).into())
                        .collect(),
                };
                let pick: Pick = Rc::new(move |form, at, _, _| {
                    let works = form.group_mut().map(|group| &mut group.works);
                    let mut works = works.into_iter().flatten();
                    let row = works.find(|row| row.key == key);
                    if let Some((row, decimals)) = row.zip(u8::try_from(at).ok()) {
                        row.work = Some(Work::Average { decimals });
                    }
                });
                Some(self.choice(form, choices, decimals_focus, parts, pick, cx))
            }
            _ => None,
        };
        let remove = self.item_button(
            format!("work-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            remove,
            move |form, window, cx| {
                let Some(group) = form.group_mut() else {
                    return;
                };
                let Some(at) = group.works.iter().position(|row| row.key == key) else {
                    return;
                };
                group.works.remove(at);
                // To the calculation that took its place, or the one before.
                let next = group.works.get(at).or(group.works.last());
                let next = next.map_or(&group.focus[3], |row| &row.focus[2]);
                window.focus(next, cx);
            },
            cx,
        );
        let label = locale.label(COLUMN_NAME);
        let field = div()
            .id(id("name"))
            .debug_selector(move || format!("work-{key}-name"))
            .role(Role::Group)
            .aria_label(named(label))
            .flex_1()
            .min_w(px(104.))
            .child(row.name.input.clone());
        effect::sentence(format!("work-{key}"), name)
            .child(
                effect::line()
                    .flex_wrap()
                    .child(
                        div()
                            .map(|field| match work {
                                Some(_) => field.max_w(px(104.)),
                                None => field.flex_1().min_w_0(),
                            })
                            .child(works),
                    )
                    .children(column)
                    .child(
                        effect::line()
                            .flex_1()
                            .min_w(px(190.))
                            .child(parts.caption(say("as", "thành")).flex_none())
                            .child(field)
                            .child(remove),
                    ),
            )
            .when(reading.is_some() || decimals.is_some(), |card| {
                card.child(
                    effect::line()
                        // The whole example, like 12/31/2026.
                        .children(reading.map(|field| field.w(px(214.))))
                        .children(decimals.map(|list| div().flex_1().min_w_0().child(list))),
                )
            })
            .children(problem.map(|problem| problem_line("work-problem", problem, theme)))
    }

    fn toggle_group_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_table_form(window, cx, false, |form, _, _| {
            if let Some(group) = form.group_mut() {
                group.empty_open = !group.empty_open;
            }
        });
    }
}
