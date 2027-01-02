//! Map columns: which columns the result has. Each item of the list is a column
//! that is there, a text put together, or a calculation in its row.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use lensweft_editor::workflow::{
    column_identity::authoring_provider::TypedTableApplyIssue,
    typed_table::{
        CellCompare, ColumnList, ColumnValue, ListedColumn, MAX_CALCULATED_DECIMALS,
        MAX_LISTED_COLUMNS, MAX_TEXT_PARTS, NumberFormat, Operand, Operator, OtherColumns,
        RowCalculation, RuleValue, TextPart, TypedTableConfig, TypedTableIssue, UnfitResult,
        saved_typed_table,
    },
};
use one_table::{Chosen, ItemField, OneTable};
use rules::{plain_value, readings, shown_value, stray_point, wrong_words};
use view::{Choices, Named, Pick, problem_line};

/// The blocks of the settings above the first item.
const BEFORE_ITEMS: usize = 2;
/// The bytes that the name of a new column can have.
const MOST_NAME: usize = 128;
/// The places of a new division.
const USUAL_DECIMALS: u8 = 2;
const COLUMN_NAME: Msg = Msg::Source("Column name", "Tên cột");
const NEW_NAME: Msg = Msg::Source("New name", "Tên mới");
const GIVEN_NUMBER: Msg = Msg::Source("A number", "Một số");
const PLAIN: CellCompare = CellCompare::Number(NumberFormat::PLAIN);

pub(super) const NAME: Msg = Msg::Source("Change columns", "Đổi các cột");
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("New columns", "Cột mới"),
}];
/// `Failure::UnfitCell`, with the setting that answers it.
pub(super) const UNFIT: Msg = Msg::Source(
    "A calculation has a cell that is no such number, or would divide by zero, and the step would stop there. Change how the column is read, or choose \"Leave empty\" under \"Cells it cannot work with\".",
    "Một phép tính có ô không phải số theo cách đọc này, hoặc sẽ chia cho 0, và bước sẽ dừng ở đó. Hãy đổi cách đọc cột, hoặc chọn \"Để trống\" ở mục \"Ô không tính được\".",
);
const ONE_COLUMN: Msg = Msg::Source(
    "Choose a column on at least one side.",
    "Hãy chọn một cột ở ít nhất một bên.",
);
const NO_NUMBER: Msg = Msg::Source(
    "Type a number, like 1234.5 or as the column writes it. Nothing can be divided by zero.",
    "Nhập một số, như 1234.5 hoặc như cột viết. Không chia được cho 0.",
);
const NO_PARTS: Msg = Msg::Source(
    "Add a column or some text to put together.",
    "Hãy thêm cột hoặc chữ để ghép.",
);

/// What stands on one side of a calculation, or one part of a text: a column,
/// or something typed or taken from a variable.
pub(super) struct Piece {
    key: usize,
    cell: bool,
    pub(super) chosen: Chosen,
    /// How a calculation reads the column.
    format: NumberFormat,
    pub(super) given: ValueField,
    /// The column, and the reading or Remove.
    focus: [FocusHandle; 2],
}

pub(super) enum What {
    Cell(Box<Piece>),
    Text(Vec<Piece>),
    Calculation {
        sides: Box<[Piece; 2]>,
        operator: Operator,
        /// None for as many places as the exact result has.
        decimals: Option<u8>,
        /// The form set the places for a division, so they go with it.
        by_form: bool,
    },
}

pub(super) struct ItemRow {
    /// Stays the same when other items go, for the ids of the controls.
    key: usize,
    pub(super) what: What,
    pub(super) name: ValueField,
    /// The name as the form made it. Another one is that of the user and stays.
    made: String,
    /// The name in the saved step, which can have spaces around it.
    saved: Option<String>,
    /// It was saved as a text with nothing in it.
    empty: bool,
    enabled: bool,
    /// Move up, Remove, the operator, the decimals, one more column, more text.
    focus: [FocusHandle; 6],
}

pub(super) struct Shape {
    pub(super) table: OneTable,
    pub(super) items: Vec<ItemRow>,
    others: OtherColumns,
    unfit: UnfitResult,
    next_key: usize,
    /// Keep, leave out, one more calculation, text, column, every other column,
    /// stop, leave empty.
    focus: [FocusHandle; 8],
    source_focus: Vec<[FocusHandle; 3]>,
    details: bool,
    details_focus: FocusHandle,
    opening: Opening,
}

#[derive(Clone, Copy, Default)]
pub(in crate::studio) enum Opening {
    #[default]
    Choose,
    Rename,
    Add,
}

fn new_stop(cx: &mut Context<Studio>) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

fn sign(operator: Operator) -> &'static str {
    match operator {
        Operator::Add => "+",
        Operator::Subtract => "−",
        Operator::Multiply => "×",
        Operator::Divide => "÷",
    }
}

fn operator_words(operator: Operator, locale: Locale) -> &'static str {
    locale.label(match operator {
        Operator::Add => Msg::Source("+ plus", "+ cộng"),
        Operator::Subtract => Msg::Source("− minus", "− trừ"),
        Operator::Multiply => Msg::Source("× times", "× nhân"),
        Operator::Divide => Msg::Source("÷ divided by", "÷ chia cho"),
    })
}

/// The ways to read a column of this kind as numbers.
fn formats(kind: Scalar) -> Vec<NumberFormat> {
    let ways = readings(kind).into_iter();
    ways.filter_map(|way| match way {
        CellCompare::Number(format) => Some(format),
        _ => None,
    })
    .collect()
}

/// The places that a calculation can round to. A division always rounds.
fn places(operator: Operator) -> Vec<Option<u8>> {
    let exact = (operator != Operator::Divide).then_some(None);
    let some = (0..=MAX_CALCULATED_DECIMALS).map(Some);
    exact.into_iter().chain(some).collect()
}

fn places_words(places: Option<u8>, locale: Locale) -> String {
    match (locale, places) {
        (Locale::En, None) => "all decimals".to_owned(),
        (Locale::En, Some(0)) => "whole number".to_owned(),
        (Locale::En, Some(1)) => "1 decimal".to_owned(),
        (Locale::En, Some(places)) => format!("{places} decimals"),
        (Locale::Vi, None) => "đủ số lẻ".to_owned(),
        (Locale::Vi, Some(0)) => "số nguyên".to_owned(),
        (Locale::Vi, Some(places)) => format!("{places} chữ số thập phân"),
    }
}

impl Piece {
    /// A column when there is no value.
    fn new(key: usize, value: Option<RuleValue>, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let name = locale.label(Msg::Source("Value", "Giá trị"));
        Self {
            key,
            cell: value.is_none(),
            chosen: Chosen::default(),
            format: NumberFormat::PLAIN,
            given: ValueField::new(value, "", name, cx),
            focus: std::array::from_fn(|_| new_stop(cx)),
        }
    }

    fn caption<'a>(&self, table: &'a OneTable) -> Option<&'a str> {
        let at = Column::find(&table.columns, self.chosen.column.as_ref())?;
        self.cell.then(|| table.columns[at].caption.as_str())
    }

    fn kind(&self, table: &OneTable) -> Scalar {
        let at = Column::find(&table.columns, self.chosen.column.as_ref());
        at.map_or(Scalar::Text, |at| table.columns[at].kind)
    }

    /// The control that shows what is chosen or typed.
    fn first(&self, cx: &App) -> Option<FocusHandle> {
        match self.cell {
            true => Some(self.focus[0].clone()),
            false => self.given.stops(cx).next(),
        }
    }

    fn part_focus(&self, part: Part) -> Option<FocusHandle> {
        match part {
            Part::Column => Some(self.focus[0].clone()),
            Part::Reading => Some(self.focus[1].clone()),
            Part::Value(_) => Some(self.given.focus.clone()),
            Part::Operator | Part::Decimals => None,
        }
    }
}

impl What {
    pub(super) fn pieces(&self) -> &[Piece] {
        match self {
            Self::Cell(piece) => std::slice::from_ref(piece),
            Self::Text(parts) => parts,
            Self::Calculation { sides, .. } => &sides[..],
        }
    }

    fn pieces_mut(&mut self) -> &mut [Piece] {
        match self {
            Self::Cell(piece) => std::slice::from_mut(piece),
            Self::Text(parts) => parts,
            Self::Calculation { sides, .. } => &mut sides[..],
        }
    }

    /// How the column of a calculation writes numbers, for the typed one.
    pub(super) fn written(&self) -> CellCompare {
        let mut cells = self.pieces().iter().filter(|side| side.cell);
        cells
            .next()
            .map_or(PLAIN, |side| CellCompare::Number(side.format))
    }

    #[cfg(test)]
    pub(super) fn written_words(&self) -> String {
        rules::reading_words(self.written(), Locale::En)
    }

    fn words(&self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Cell(_) => Msg::Source("Column", "Cột"),
            Self::Text(_) => Msg::Source("Text", "Ghép chữ"),
            Self::Calculation { .. } => Msg::Source("Calculation", "Phép tính"),
        })
    }
}

impl ItemRow {
    fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let [up, remove, operator, decimals, add_cell, add_text] = self.focus.clone();
        let mut stops = vec![up, remove];
        match &self.what {
            What::Cell(piece) => stops.push(piece.focus[0].clone()),
            What::Text(parts) => {
                for part in parts {
                    match part.cell {
                        true => stops.push(part.focus[0].clone()),
                        false => stops.extend(part.given.stops(cx)),
                    }
                    stops.push(part.focus[1].clone());
                }
                stops.extend([add_cell, add_text]);
            }
            What::Calculation { sides, .. } => {
                for (at, side) in sides.iter().enumerate() {
                    if at == 1 {
                        stops.push(operator.clone());
                    }
                    stops.push(side.focus[0].clone());
                    if !side.cell {
                        stops.extend(side.given.stops(cx));
                    }
                }
                stops.extend(
                    sides
                        .iter()
                        .filter(|side| side.cell)
                        .map(|side| side.focus[1].clone()),
                );
                stops.push(decimals);
            }
        }
        stops.push(self.name.input.focus_handle(cx));
        stops
    }

    /// Later steps find the column by its name, so a saved one stays as it is.
    fn typed_name(&self, cx: &App) -> String {
        let name = self.name.input.read(cx).value();
        match self.saved.as_deref() == Some(name) {
            true => name.to_owned(),
            false => name.trim().to_owned(),
        }
    }
}

impl Shape {
    fn new(table: OneTable, cx: &mut Context<Studio>) -> Self {
        let source_focus = table
            .columns
            .iter()
            .map(|_| std::array::from_fn(|_| new_stop(cx)))
            .collect();
        Self {
            table,
            items: Vec::new(),
            others: OtherColumns::Keep,
            unfit: UnfitResult::Refuse,
            next_key: 0,
            focus: std::array::from_fn(|_| new_stop(cx)),
            source_focus,
            details: false,
            details_focus: new_stop(cx),
            opening: Opening::Choose,
        }
    }

    pub(super) fn take_table(&mut self, table: OneTable, locale: Locale, cx: &mut Context<Studio>) {
        let rows = self.items.iter();
        let written: Vec<_> = rows.map(|row| (row.key, row.what.written())).collect();
        let before = std::mem::replace(&mut self.table, table);
        self.source_focus = self
            .table
            .columns
            .iter()
            .map(|_| std::array::from_fn(|_| new_stop(cx)))
            .collect();
        for piece in self.items.iter_mut().flat_map(|row| row.what.pieces_mut()) {
            let kind = piece.chosen.follow(&before, &self.table, locale);
            let ways = kind.map(formats).unwrap_or_default();
            if let Some(way) = ways.first().filter(|_| !ways.contains(&piece.format)) {
                piece.format = *way;
            }
        }
        for (item, before) in written {
            self.keep_numbers(item, before, locale, cx);
        }
    }

    fn fresh_key(&mut self) -> usize {
        self.next_key += 1;
        self.next_key - 1
    }

    /// A column when there is no value.
    fn piece(
        &mut self,
        value: Option<RuleValue>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Piece {
        Piece::new(self.fresh_key(), value, locale, cx)
    }

    fn new_calculation(&mut self, locale: Locale, cx: &mut Context<Studio>) -> What {
        What::Calculation {
            sides: Box::new([self.piece(None, locale, cx), self.piece(None, locale, cx)]),
            operator: Operator::Multiply,
            decimals: None,
            by_form: false,
        }
    }

    /// Put an item at the end. A name of None is made by the form.
    fn add(
        &mut self,
        what: What,
        name: Option<&str>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> usize {
        let made = match name {
            None => self.usual_name(&what, None, locale, cx),
            Some(_) => String::new(),
        };
        let shown = name.unwrap_or(&made);
        let blank = |part: &Piece| !part.cell && part.given.is_untouched(cx);
        let empty = name.is_some()
            && matches!(&what, What::Text(parts) if !parts.is_empty() && parts.iter().all(blank));
        let name_field = ValueField::named(shown, locale.label(COLUMN_NAME), cx);
        name_field
            .input
            .update(cx, |input, _| input.show_start_at_rest());
        if let What::Cell(piece) = &what
            && let Some(original) = piece.caption(&self.table)
        {
            name_field.input.update(cx, |input, _| {
                input.set_placeholder(run_results::readable(original));
            });
        }
        let row = ItemRow {
            empty,
            enabled: true,
            key: self.fresh_key(),
            what,
            name: name_field,
            made,
            saved: name.map(str::to_owned),
            focus: std::array::from_fn(|_| new_stop(cx)),
        };
        self.items.push(row);
        self.items.len() - 1
    }

    fn item_mut(&mut self, key: usize) -> Option<&mut ItemRow> {
        self.items.iter_mut().find(|row| row.key == key)
    }

    /// The default column policy already passes these columns through, in their
    /// source order. Make them explicit when a user edits a row in that list.
    fn list_kept_columns(&mut self, locale: Locale, cx: &mut Context<Studio>) -> bool {
        if self.others == OtherColumns::LeaveOut {
            return true;
        }
        let unlisted = self.unlisted();
        if self.items.len() + unlisted.len() > MAX_LISTED_COLUMNS {
            return false;
        }
        let count = unlisted.len();
        for at in unlisted {
            self.add_source_column(at, locale, cx);
        }
        self.items.rotate_right(count);
        self.others = OtherColumns::LeaveOut;
        true
    }

    fn add_source_column(&mut self, at: usize, locale: Locale, cx: &mut Context<Studio>) -> usize {
        let mut piece = self.piece(None, locale, cx);
        let column = &self.table.columns[at];
        piece.chosen.set(column);
        let name = column.caption.clone();
        self.add(What::Cell(Box::new(piece)), Some(&name), locale, cx)
    }

    fn item_for_source(&self, source: usize) -> Option<usize> {
        let reference = &self.table.columns.get(source)?.reference;
        self.items.iter().position(|row| {
            matches!(&row.what, What::Cell(piece)
            if piece.chosen.column.as_ref().is_some_and(|column| column.same_column(reference)))
        })
    }

    pub(super) fn opening_focus(&self, cx: &App) -> Option<FocusHandle> {
        match self.opening {
            Opening::Choose => self.source_focus.first().map(|row| row[1].clone()),
            Opening::Rename => self
                .items
                .first()
                .map(|row| row.name.input.focus_handle(cx)),
            Opening::Add => self.wrong_part(0, cx),
        }
    }

    fn piece_mut(&mut self, key: usize) -> Option<&mut Piece> {
        let mut pieces = self.items.iter_mut().flat_map(|row| row.what.pieces_mut());
        pieces.find(|piece| piece.key == key)
    }

    /// What a new column holds, in words that no other column has.
    fn usual_name(&self, what: &What, item: Option<usize>, locale: Locale, cx: &App) -> String {
        let pieces = what.pieces().iter();
        let captions: Vec<_> = pieces.filter_map(|one| one.caption(&self.table)).collect();
        let words = match (what, &captions[..]) {
            // A column keeps its name until it gets another one.
            (What::Cell(_), _) => return String::new(),
            (_, []) => what.words(locale).to_owned(),
            (What::Text(_), all) => all.join(" "),
            (What::Calculation { operator, .. }, [left, right]) => {
                format!("{left} {} {right}", sign(*operator))
            }
            (What::Calculation { .. }, all) => match locale {
                Locale::En => format!("New {}", all.join(" ")),
                Locale::Vi => format!("{} mới", all.join(" ")),
            },
        };
        let taken = |name: &str| {
            let there = self.table.columns.iter().any(|c| c.caption == name);
            let mut others = self.items.iter().filter(|row| Some(row.key) != item);
            there || others.any(|row| row.typed_name(cx) == name)
        };
        let fit = |suffix: &str| {
            let room = words.floor_char_boundary(MOST_NAME - suffix.len());
            format!("{}{suffix}", &words[..room])
        };
        let numbered = (2..).map(|n| fit(&format!(" {n}")));
        let mut names = std::iter::once(fit("")).chain(numbered);
        names
            .find(|name| !taken(name))
            .expect("the numbers do not end")
    }

    /// The name follows the settings, unless the user gave one.
    fn name_it(
        &mut self,
        key: usize,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        let Some(at) = self.items.iter().position(|row| row.key == key) else {
            return;
        };
        let row = &self.items[at];
        if let What::Cell(piece) = &row.what {
            let hint = piece
                .caption(&self.table)
                .map(run_results::readable)
                .unwrap_or_default();
            row.name
                .input
                .update(cx, |input, _| input.set_placeholder(hint));
        }
        if row.name.input.read(cx).value() != row.made {
            return;
        }
        let made = self.usual_name(&row.what, Some(key), locale, cx);
        let row = &mut self.items[at];
        row.made.clone_from(&made);
        row.name.input.update(cx, |input, cx| {
            input.restore_value(&made, window, cx);
        });
    }

    /// Change how a calculation reads its columns. A number that was typed
    /// stays the same one: it gets the signs of the new reading.
    fn rewrite(
        &mut self,
        item: usize,
        locale: Locale,
        cx: &mut Context<Studio>,
        change: impl FnOnce(&mut Self),
    ) {
        let before = self.item_mut(item).map(|row| row.what.written());
        change(self);
        if let Some(before) = before {
            self.keep_numbers(item, before, locale, cx);
        }
    }

    /// The numbers typed in a calculation were written with the signs of
    /// `before`. They get those of the reading that it has now.
    fn keep_numbers(
        &mut self,
        item: usize,
        before: CellCompare,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let Some(row) = self.item_mut(item) else {
            return;
        };
        let after = row.what.written();
        let What::Calculation { sides, .. } = &mut row.what else {
            return;
        };
        if before == after {
            return;
        }
        // The field of a side that is a column now can come back.
        for side in sides.iter_mut() {
            if let RuleValue::Literal(typed) = side.given.value(cx)
                && !typed.is_empty()
                && !wrong_words(before, typed.clone())
            {
                let plain = RuleValue::Literal(plain_value(before, typed));
                let name = locale.label(Msg::Source("Value", "Giá trị"));
                side.given = ValueField::new(Some(shown_value(after, plain)), "", name, cx);
            }
        }
    }

    /// Put this column in the piece. The same column again changes nothing. A
    /// calculation reads another one as it is read elsewhere, or like the
    /// column before it, or like the last one that was chosen.
    fn choose(&mut self, key: usize, column: usize) {
        let Some(column) = self.table.columns.get(column) else {
            return;
        };
        let mut pieces = self.items.iter().flat_map(|row| row.what.pieces());
        let own = pieces.find(|piece| piece.key == key);
        let own = own.and_then(|piece| Some((piece.chosen.column.as_ref()?, piece.format)));
        let again = own.filter(|(before, _)| before.same_column(&column.reference));
        let ways = formats(column.kind);
        let sides = self.items.iter().flat_map(|row| match &row.what {
            What::Calculation { sides, .. } => &sides[..],
            _ => &[],
        });
        let sides: Vec<_> = sides
            .filter(|side| side.key != key && side.cell)
            .filter_map(|side| Some((side.chosen.column.as_ref()?, side.format)))
            .collect();
        let same = { sides.iter() }.find(|(one, _)| one.same_column(&column.reference));
        let wanted = [again, same.copied(), own, sides.last().copied()];
        let wanted = wanted.map(|found| found.map(|(_, way)| way));
        let way = { wanted.into_iter().flatten() }.find(|way| ways.contains(way));
        let way = way.or(ways.first().copied());
        let mut pieces = self.items.iter_mut().flat_map(|row| row.what.pieces_mut());
        if let Some(piece) = pieces.find(|piece| piece.key == key) {
            piece.chosen.set(column);
            piece.cell = true;
            piece.format = way.unwrap_or(NumberFormat::PLAIN);
        }
    }

    #[cfg(test)]
    pub(super) fn first_piece(&self, item: usize) -> usize {
        self.items[item].what.pieces()[0].key
    }

    /// The columns of the table that no item is.
    fn unlisted(&self) -> Vec<usize> {
        let listed = |column: &Column| {
            self.items.iter().any(|row| match &row.what {
                What::Cell(piece) => {
                    let chosen = piece.chosen.column.as_ref();
                    chosen.is_some_and(|one| one.same_column(&column.reference))
                }
                _ => false,
            })
        };
        let columns = self.table.columns.iter().enumerate();
        columns
            .filter_map(|(at, column)| (!listed(column)).then_some(at))
            .collect()
    }

    /// Whether the settings offer to list every column that is not there yet.
    fn offers_others(&self) -> bool {
        if self.others == OtherColumns::Keep {
            return false;
        }
        let more = self.unlisted().len();
        more > 0 && self.items.len() + more <= MAX_LISTED_COLUMNS
    }

    /// The variables that give a value to a calculation or a text.
    pub(super) fn variables(&self) -> impl Iterator<Item = &Id> {
        let pieces = self.items.iter().flat_map(|row| row.what.pieces());
        let given = pieces.filter(|piece| !piece.cell);
        given.filter_map(|piece| piece.given.variable.as_ref())
    }

    fn calculates(&self) -> bool {
        let mut items = self.items.iter();
        items.any(|row| matches!(row.what, What::Calculation { .. }))
    }

    pub(super) fn calculation_names(&self, cx: &App) -> Vec<String> {
        self.items
            .iter()
            .filter(|row| row.enabled && matches!(row.what, What::Calculation { .. }))
            .map(|row| row.typed_name(cx))
            .collect()
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let typing = |field: &ValueField| field.input.read(cx).is_composing();
        self.items.iter().any(|row| {
            let mut pieces = row.what.pieces().iter();
            typing(&row.name) || pieces.any(|piece| typing(&piece.given))
        })
    }

    /// The source, the other columns, each item, the ways to add one, cells
    /// that a calculation cannot work with.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let [keep, leave, calculation, text, column, others, stop, empty] = self.focus.clone();
        let sources = self
            .unlisted()
            .into_iter()
            .flat_map(|at| self.source_focus[at].clone())
            .collect();
        let mut blocks = vec![Vec::new(), sources];
        blocks.extend(self.items.iter().map(|row| row.stops(cx)));
        let mut add = vec![calculation, self.details_focus.clone()];
        if self.details {
            add.extend([text, column, keep, leave]);
            if self.offers_others() {
                add.push(others);
            }
        }
        blocks.push(add);
        if self.calculates() {
            blocks.push(vec![stop, empty]);
        }
        blocks
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        if let Some(row) = self.items.iter().find(|row| row.key == key) {
            return match part {
                Part::Operator => Some(row.focus[2].clone()),
                Part::Decimals => Some(row.focus[3].clone()),
                _ => None,
            };
        }
        let mut pieces = self.items.iter().flat_map(|row| row.what.pieces());
        pieces.find(|piece| piece.key == key)?.part_focus(part)
    }

    /// The first column that is missing or number that is none, and otherwise
    /// the name.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        let row = self.items.get(at)?;
        let written = row.what.written();
        let calculates = matches!(row.what, What::Calculation { .. });
        let pieces = row.what.pieces();
        if calculates && pieces.iter().all(|side| !side.cell) {
            return Some(pieces.first()?.focus[0].clone());
        }
        let divides = matches!(
            row.what,
            What::Calculation {
                operator: Operator::Divide,
                ..
            }
        );
        let wrong = |(side, piece): &(usize, &Piece)| {
            if piece.cell {
                return !self.has(piece, calculates);
            }
            let RuleValue::Literal(typed) = piece.given.value(cx) else {
                return false;
            };
            let zero = || {
                let plain = plain_value(written, typed.clone());
                plain.chars().all(|c| matches!(c, '0' | '.' | '-'))
            };
            calculates && (wrong_words(written, typed.clone()) || divides && *side == 1 && zero())
        };
        if let Some((_, piece)) = pieces.iter().enumerate().find(wrong) {
            return piece.first(cx);
        }
        // A column that keeps its name is wrong only as a column, unless another
        // item took that name.
        if let What::Cell(piece) = &row.what
            && row.typed_name(cx).is_empty()
        {
            let own = piece.caption(&self.table);
            let mut names = self.items.iter().map(|item| item.typed_name(cx));
            if !names.any(|name| Some(name.as_str()) == own) {
                return piece.first(cx);
            }
        }
        if pieces.is_empty() {
            return Some(row.focus[4].clone());
        }
        Some(row.name.input.focus_handle(cx))
    }

    /// Whether the column of this piece is there, for a calculation as one that
    /// it can count with.
    fn has(&self, piece: &Piece, calculates: bool) -> bool {
        let at = Column::find(&self.table.columns, piece.chosen.column.as_ref());
        let reads = at.is_some_and(|at| self.table.columns[at].reads);
        piece.chosen.live(&self.table).is_some() && (reads || !calculates)
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<TypedTableConfig, Problem> {
        let mut columns = Vec::with_capacity(self.items.len());
        for (at, row) in self.items.iter().enumerate() {
            if !row.enabled {
                continue;
            }
            let value = self.value(row, cx).map_err(|words| Problem {
                at: Spot::Item(at),
                words: locale.label(words),
            })?;
            let name = row.typed_name(cx);
            let keeps = name.is_empty() && matches!(value, ColumnValue::Cell(_));
            columns.push(ListedColumn {
                name: (!keeps).then_some(name),
                value,
            });
        }
        Ok(TypedTableConfig::Columns(ColumnList {
            others: self.others,
            unfit: self.unfit,
            columns,
        }))
    }

    fn value(&self, row: &ItemRow, cx: &App) -> Result<ColumnValue, Msg> {
        let live = |piece: &Piece| piece.chosen.live(&self.table).ok_or(CHOOSE_COLUMN);
        Ok(match &row.what {
            What::Cell(piece) => ColumnValue::Cell(live(piece)?),
            What::Text(parts) => {
                let mut texts = Vec::with_capacity(parts.len());
                for part in parts {
                    if part.cell {
                        texts.push(TextPart::Cell(live(part)?));
                    } else if !part.given.is_untouched(cx) {
                        texts.push(TextPart::Given(part.given.value(cx)));
                    }
                }
                // A saved column can be empty on purpose.
                if texts.is_empty() && row.empty && !parts.is_empty() {
                    texts.push(TextPart::Given(RuleValue::Literal(String::new())));
                }
                if texts.is_empty() {
                    return Err(NO_PARTS);
                }
                ColumnValue::Text(texts)
            }
            What::Calculation {
                sides,
                operator,
                decimals,
                ..
            } => {
                if sides.iter().all(|side| !side.cell) {
                    return Err(ONE_COLUMN);
                }
                let written = row.what.written();
                let side = |side: &Piece| {
                    if side.cell {
                        if !self.has(side, true) {
                            return Err(CHOOSE_COLUMN);
                        }
                        return Ok(Operand::Cell {
                            column: live(side)?,
                            format: side.format,
                        });
                    }
                    Ok(Operand::Given(match side.given.value(cx) {
                        RuleValue::Literal(typed) if stray_point(written, &typed) => {
                            return Err(rules::point_words(written).unwrap_or(NO_NUMBER));
                        }
                        RuleValue::Literal(typed) if wrong_words(written, typed.clone()) => {
                            return Err(NO_NUMBER);
                        }
                        RuleValue::Literal(typed) => {
                            RuleValue::Literal(plain_value(written, typed))
                        }
                        variable => variable,
                    }))
                };
                ColumnValue::Calculation(RowCalculation {
                    left: side(&sides[0])?,
                    operator: *operator,
                    right: side(&sides[1])?,
                    decimals: *decimals,
                })
            }
        })
    }

    pub(super) fn refused(&self, issue: TypedTableApplyIssue, locale: Locale) -> Problem {
        use TypedTableIssue as E;

        let TypedTableApplyIssue::Config(error) = issue else {
            return Problem::form(STALE, locale);
        };
        let at = error
            .at
            .and_then(|at| {
                self.items
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.enabled)
                    .nth(at)
            })
            .map_or(Spot::Form, |(at, _)| Spot::Item(at));
        let (at, words) = match error.issue {
            E::DuplicateKey => (
                at,
                Msg::Source(
                    "This column is listed already. Choose another one.",
                    "Cột này đã có trong danh sách. Hãy chọn cột khác.",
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
            E::Variable => (
                at,
                Msg::Source(
                    "This data item is unavailable or holds another type. Choose another one.",
                    "Mục dữ liệu này không còn hoặc chứa kiểu khác. Hãy chọn mục khác.",
                ),
            ),
            E::Value => (at, NO_NUMBER),
            E::ValueCount => (at, NO_PARTS),
            E::Column(_) | E::MixedSnapshot | E::Operator => (
                at,
                Msg::Source(
                    "This column cannot be read like that. Choose the column again.",
                    "Không đọc được cột theo cách này. Hãy chọn lại cột.",
                ),
            ),
            E::Count => (
                Spot::Form,
                Msg::Source("Add at least one column.", "Thêm ít nhất một cột."),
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
}

/// The columns that a value uses, in the order of `What::pieces`.
fn used(value: &ColumnValue) -> Vec<ColumnRef> {
    match value {
        ColumnValue::Cell(column) => vec![column.clone()],
        ColumnValue::Text(parts) => {
            let cells = parts.iter().filter_map(|part| match part {
                TextPart::Cell(column) => Some(column.clone()),
                TextPart::Given(_) => None,
            });
            cells.collect()
        }
        ColumnValue::Calculation(one) => {
            let sides = [&one.left, &one.right].into_iter();
            let cells = sides.filter_map(|side| match side {
                Operand::Cell { column, .. } => Some(column.clone()),
                Operand::Given(_) => None,
            });
            cells.collect()
        }
    }
}

/// An item for this saved value. `columns` are the next ones of the step.
fn saved_item(
    shape: &mut Shape,
    value: ColumnValue,
    columns: &mut impl Iterator<Item = Chosen>,
    locale: Locale,
    cx: &mut Context<Studio>,
) -> What {
    let mut cell = |shape: &mut Shape, cx: &mut Context<Studio>| {
        let mut piece = shape.piece(None, locale, cx);
        piece.chosen = columns.next().unwrap_or_default();
        piece
    };
    match value {
        ColumnValue::Cell(_) => What::Cell(Box::new(cell(shape, cx))),
        ColumnValue::Text(parts) => {
            let parts = parts.into_iter().map(|part| match part {
                TextPart::Cell(_) => cell(shape, cx),
                TextPart::Given(value) => shape.piece(Some(value), locale, cx),
            });
            What::Text(parts.collect())
        }
        ColumnValue::Calculation(one) => {
            let written = one.format().map_or(PLAIN, CellCompare::Number);
            let mut side = |side: Operand| match side {
                Operand::Cell { format, .. } => {
                    let mut piece = cell(shape, cx);
                    piece.format = format;
                    piece
                }
                Operand::Given(value) => shape.piece(Some(shown_value(written, value)), locale, cx),
            };
            What::Calculation {
                sides: Box::new([side(one.left), side(one.right)]),
                operator: one.operator,
                decimals: one.decimals,
                by_form: false,
            }
        }
    }
}

/// What a card needs of the form around it.
#[derive(Clone, Copy)]
struct Card<'a> {
    form: &'a TableForm,
    shape: &'a Shape,
    row: &'a ItemRow,
    /// The name of the item, or of the part of it.
    name: &'a str,
    parts: Parts<'static>,
}

impl Card<'_> {
    fn say(&self, en: &'static str, vi: &'static str) -> &'static str {
        self.form.place.locale.label(Msg::Source(en, vi))
    }
}

fn line() -> Div {
    div().flex().items_center().gap_2()
}

fn sample_cell(value: Option<String>, parts: Parts<'_>) -> Div {
    div()
        .w(px(78.))
        .flex_none()
        .text_right()
        .truncate()
        .children(value.map(|value| parts.caption(value)))
}

fn shown_value_for(form: &TableForm, name: &str, source: bool) -> Option<String> {
    let effect = &form.preview.shown.as_ref()?.effect;
    let values = if source {
        &effect.source_values
    } else {
        &effect.column_values
    };
    values
        .iter()
        .find(|(column, _)| column == name)
        .map(|(_, value)| run_results::readable(value))
}

fn source_key(at: usize) -> usize {
    usize::MAX - at
}

fn reorder_columns(
    form: &mut TableForm,
    key: usize,
    change: effect::Reorder,
    window: &mut Window,
    cx: &mut Context<Studio>,
) {
    let locale = form.place.locale;
    let Some(shape) = form.shape_mut() else {
        return;
    };
    if !shape.list_kept_columns(locale, cx) {
        return;
    }
    let position = |key| {
        shape
            .items
            .iter()
            .position(|row| row.key == key)
            .or_else(|| shape.item_for_source(usize::MAX - key))
    };
    let Some(at) = position(key) else { return };
    let to = match change {
        effect::Reorder::Earlier => at.saturating_sub(1),
        effect::Reorder::Later => (at + 1).min(shape.items.len() - 1),
        effect::Reorder::Before(key) => {
            let Some(to) = position(key) else { return };
            to - usize::from(to > at)
        }
    };
    if to != at {
        let row = shape.items.remove(at);
        shape.items.insert(to, row);
    }
    let focus = shape.items[to].focus[0].clone();
    window.focus(&focus, cx);
    form.scroll.scroll_to_item(BEFORE_ITEMS + to);
}

impl Studio {
    fn shape_source_row(
        &self,
        form: &TableForm,
        shape: &Shape,
        (at, position, unlisted): (usize, usize, usize),
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let column = &shape.table.columns[at];
        let name = run_results::readable(&column.caption);
        let kept = shape.others == OtherColumns::Keep;
        let can_list = if kept {
            shape.items.len() + unlisted <= MAX_LISTED_COLUMNS
        } else {
            shape.items.len() < MAX_LISTED_COLUMNS
        };
        let [grip, tick, name_focus] = &shape.source_focus[at];
        let edit = move |rename: bool| {
            move |form: &mut TableForm, window: &mut Window, cx: &mut Context<Self>| {
                let Some(shape) = form.shape_mut() else {
                    return;
                };
                if !can_list || !shape.list_kept_columns(locale, cx) {
                    return;
                }
                let row = shape
                    .item_for_source(at)
                    .unwrap_or_else(|| shape.add_source_column(at, locale, cx));
                let item = &mut shape.items[row];
                if kept && !rename {
                    item.enabled = false;
                }
                let focus = if rename {
                    item.name.input.focus_handle(cx)
                } else {
                    item.focus[1].clone()
                };
                window.focus(&focus, cx);
                form.scroll.scroll_to_item(BEFORE_ITEMS + row);
            }
        };
        let tag = locale.label(Msg::Source("Keep", "Giữ"));
        let limit = locale.label(Msg::Source(
            "This step can list up to 128 columns",
            "Bước này liệt kê tối đa 128 cột",
        ));
        let state = if can_list {
            State::Rest
        } else {
            State::Disabled(limit)
        };
        let tick = parts
            .state(state)
            .check(
                SharedString::from(format!("shape-source-tick-{at}")),
                "",
                kept,
            )
            .debug_selector(move || format!("shape-source-tick-{at}"))
            .aria_label(format!("{tag} {name}"))
            .track_focus(tick)
            .w(px(28.))
            .flex_none()
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, edit(false))
            }));
        let title = parts
            .state(state)
            .action(
                SharedString::from(format!("shape-source-name-{at}")),
                Button::Quiet,
                name.clone(),
            )
            .debug_selector(move || format!("shape-source-name-{at}"))
            .track_focus(name_focus)
            .flex_1()
            .min_w_0()
            .justify_start()
            .child(div().min_w_0().truncate().child(name.clone()))
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, edit(true))
            }));
        let reorder = (kept && can_list).then(|| {
            self.rule_grip(
                form,
                (format!("shape-source-grip-{at}"), name),
                (source_key(at), position, unlisted + shape.items.len()),
                grip,
                reorder_columns,
                cx,
            )
        });
        line()
            .child(div().w(px(26.)).flex_none().children(reorder))
            .child(tick)
            .child(title)
            .child(sample_cell(
                shown_value_for(form, &column.caption, true),
                parts,
            ))
    }

    /// Open the form for a step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_shape_form(
        &mut self,
        offer: &Rc<Offer>,
        saved: Option<&CatalogAction>,
        opening: Opening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = saved.and_then(|node| match saved_typed_table(node) {
            Some(TypedTableConfig::Columns(list)) => Some(list),
            _ => None,
        });
        if saved.is_some() && list.is_none() {
            return;
        }
        let locale = offer.locale;
        let Some(table) = self.offered_columns(offer, true) else {
            self.table_form_refused(locale, cx);
            return;
        };
        let mut shape = Shape::new(table, cx);
        shape.opening = opening;
        if let Some(list) = list {
            shape.others = list.others;
            shape.unfit = list.unfit;
            let columns = list.columns.iter();
            let columns = columns.flat_map(|one| used(&one.value)).collect();
            let columns = self.saved_choices(&shape.table, columns, locale);
            let mut columns = columns.into_iter();
            for one in list.columns {
                let what = saved_item(&mut shape, one.value, &mut columns, locale, cx);
                let name = one.name.unwrap_or_default();
                shape.add(what, Some(&name), locale, cx);
            }
        } else if matches!(opening, Opening::Add) {
            let what = shape.new_calculation(locale, cx);
            shape.add(what, None, locale, cx);
        } else if matches!(opening, Opening::Rename) {
            shape.list_kept_columns(locale, cx);
        }
        self.show_table_form(
            Place::of(offer),
            Kind::Shape(Box::new(shape)),
            saved,
            window,
            cx,
        );
    }

    /// The blocks of the settings, one for each of `Shape::blocks`.
    pub(super) fn shape_settings(
        &self,
        form: &TableForm,
        shape: &Shape,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [keep, leave, .., stop, empty] = &shape.focus;
        let set = |change: fn(&mut Shape)| {
            move |form: &mut TableForm| {
                if let Some(shape) = form.shape_mut() {
                    change(shape);
                }
            }
        };
        let renamed = shape
            .items
            .iter()
            .filter(|row| {
                let What::Cell(piece) = &row.what else {
                    return false;
                };
                let name = row.typed_name(cx);
                !name.is_empty() && piece.caption(&shape.table).is_some_and(|old| old != name)
            })
            .count();
        let renamed = (renamed > 0 && !shape.is_composing(cx)).then(|| {
            parts.caption(match (locale, renamed) {
                (Locale::En, 1) => "1 column renamed".to_owned(),
                (Locale::En, _) => format!("{} columns renamed", locale.quantity(renamed)),
                (Locale::Vi, _) => format!("Đã đổi tên {} cột", locale.quantity(renamed)),
            })
        });
        let source = self
            .source_block(form, &shape.table.source, parts, cx)
            .children(renamed)
            .children(effect::settings(form, theme));
        let keeps = shape.others == OtherColumns::Keep;
        let others = self.two_choices(
            say("Other columns", "Các cột khác"),
            [
                self.choice_segment(
                    "shape-keep",
                    say("Keep", "Giữ"),
                    keeps,
                    keep,
                    set(|shape| shape.others = OtherColumns::Keep),
                    cx,
                ),
                self.choice_segment(
                    "shape-leave-out",
                    say("Leave out", "Bỏ ra"),
                    !keeps,
                    leave,
                    set(|shape| shape.others = OtherColumns::LeaveOut),
                    cx,
                ),
            ],
            theme,
        );
        let unlisted = shape.unlisted();
        let source_rows =
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(unlisted.iter().enumerate().map(|(position, &at)| {
                    self.shape_source_row(form, shape, (at, position, unlisted.len()), parts, cx)
                }));
        let mut blocks = vec![source.into_any_element(), source_rows.into_any_element()];
        let items = shape.items.iter().enumerate();
        let items = items.map(|(at, row)| self.shape_card(form, shape, at, row, parts, cx));
        blocks.extend(items.map(IntoElement::into_any_element));
        blocks.push(self.shape_adds(form, shape, others, cx).into_any_element());
        if shape.calculates() {
            let stops = shape.unfit == UnfitResult::Refuse;
            let unfit = self.two_choices(
                say("Cells it cannot work with", "Ô không tính được"),
                [
                    self.choice_segment(
                        "shape-refuse",
                        say("Stop", "Dừng"),
                        stops,
                        stop,
                        set(|shape| shape.unfit = UnfitResult::Refuse),
                        cx,
                    ),
                    self.choice_segment(
                        "shape-leave-empty",
                        say("Leave empty", "Để trống"),
                        !stops,
                        empty,
                        set(|shape| shape.unfit = UnfitResult::Empty),
                        cx,
                    ),
                ],
                theme,
            );
            let nothing = div()
                .debug_selector(|| "shape-empty-cells".into())
                .text_color(rgb(theme.muted))
                .child(say(
                    "An empty cell always gives an empty result.",
                    "Ô trống luôn cho kết quả trống.",
                ));
            let unfit = div().flex().flex_col().gap_1().child(unfit).child(nothing);
            blocks.push(unfit.into_any_element());
        }
        blocks
    }

    /// The buttons that put one more item at the end.
    fn shape_adds(&self, form: &TableForm, shape: &Shape, choices: Div, cx: &Context<Self>) -> Div {
        type New = fn(&mut Shape, Locale, &mut Context<Studio>) -> What;

        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [_, _, calculation, text, column, others, ..] = &shape.focus;
        let full = (shape.items.len() >= MAX_LISTED_COLUMNS).then(|| {
            say(
                "One step has at most 128 columns.",
                "Một bước có tối đa 128 cột.",
            )
        });
        let more = |id, words, focus: &FocusHandle, new: New| {
            self.add_button(
                id,
                words,
                full,
                focus,
                move |form, window, cx| {
                    let Some(shape) = form.shape_mut() else {
                        return;
                    };
                    let what = new(shape, locale, cx);
                    let at = shape.add(what, None, locale, cx);
                    if let Some(first) = shape.wrong_part(at, cx) {
                        window.focus(&first, cx);
                    }
                    form.scroll.scroll_to_item(BEFORE_ITEMS + at);
                },
                cx,
            )
        };
        let every = shape.offers_others().then(|| {
            self.add_button(
                "shape-add-others",
                say("Every other column", "Mọi cột còn lại"),
                None,
                others,
                move |form, window, cx| {
                    let Some(shape) = form.shape_mut() else {
                        return;
                    };
                    let first = shape.items.len();
                    for column in shape.unlisted() {
                        let mut piece = shape.piece(None, locale, cx);
                        piece.chosen.set(&shape.table.columns[column]);
                        shape.add(What::Cell(Box::new(piece)), None, locale, cx);
                    }
                    if let Some(row) = shape.items.get(first) {
                        window.focus(&row.focus[1], cx);
                    }
                    form.scroll.scroll_to_item(BEFORE_ITEMS + first);
                },
                cx,
            )
        });
        let label = if shape.details {
            say("Fewer column options", "Bớt tùy chọn cột")
        } else {
            say("More column options", "Thêm tùy chọn cột")
        };
        let settings = Parts::new(self.theme(), Density::Compact)
            .button(
                "shape-more",
                Button::Quiet,
                label,
                Some(if shape.details {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                }),
            )
            .debug_selector(|| "shape-more".into())
            .aria_expanded(shape.details)
            .track_focus(&shape.details_focus)
            .on_click(cx.listener(|studio, _, window, cx| {
                studio.change_table_form(window, cx, |form, _, _| {
                    if let Some(shape) = form.shape_mut() {
                        shape.details = !shape.details;
                    }
                });
            }));
        let advanced = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_x_2()
            .gap_y_1()
            .child(more(
                "shape-add-text",
                say("Text from columns", "Ghép chữ"),
                text,
                |shape, locale, cx| What::Text(vec![shape.piece(None, locale, cx)]),
            ))
            .child(more(
                "shape-add-column",
                say("Column", "Cột"),
                column,
                |shape, locale, cx| What::Cell(Box::new(shape.piece(None, locale, cx))),
            ))
            .child(choices.w_full())
            .children(every);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(more(
                "shape-add-calculation",
                say("Add a column", "Thêm cột"),
                calculation,
                Shape::new_calculation,
            ))
            .child(settings)
            .children(shape.details.then_some(advanced))
    }

    fn shape_card(
        &self,
        form: &TableForm,
        shape: &Shape,
        at: usize,
        row: &ItemRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = row.key;
        let title = row.what.words(locale);
        let item = locale.label(Msg::Source("Item", "Mục"));
        let name = format!("{item} {}, {}", at + 1, title.to_lowercase());
        let card = Card {
            form,
            shape,
            row,
            name: &name,
            parts,
        };
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let lines = match &row.what {
            What::Cell(piece) => vec![self.piece_column(card, piece, false, cx)],
            What::Text(pieces) => self.text_lines(card, pieces, cx),
            What::Calculation {
                sides,
                operator,
                decimals,
                ..
            } => {
                let [left, right] = sides.each_ref().map(|side| {
                    let column = self.piece_column(card, side, true, cx);
                    column.children(
                        (!side.cell).then(|| self.given_field(card, side, Scalar::Integer, cx)),
                    )
                });
                let (operator, rounding) = self.work_controls(card, *operator, *decimals, cx);
                let readings = sides
                    .iter()
                    .filter(|side| side.cell)
                    .map(|side| self.side_reading(card, side, cx));
                vec![
                    line()
                        .items_start()
                        .child(left)
                        .child(operator)
                        .child(right),
                    line().children(readings).child(rounding),
                ]
            }
        };
        let label = locale.label(match row.what {
            What::Cell(_) => NEW_NAME,
            _ => COLUMN_NAME,
        });
        let field = div()
            .id(SharedString::from(format!("shape-{key}-name")))
            .debug_selector(move || format!("shape-{key}-name"))
            .role(Role::Group)
            .aria_label(format!("{name}, {}", label.to_lowercase()))
            .flex_1()
            .min_w_0()
            .child(row.name.input.clone());
        let body = match &row.what {
            What::Cell(piece) if let Some(original) = piece.caption(&shape.table) => {
                let shown = row.typed_name(cx);
                let result = if shown.is_empty() { original } else { &shown };
                let old = (result != original).then(|| {
                    let original = run_results::readable(original);
                    parts.caption(format!("{} {original}", card.say("was", "trước đây là")))
                });
                let grip = self.shape_grip(card, at, key, &row.focus[0], cx);
                let description = format!("{} {original}", card.say("Keep", "Giữ"));
                let tick = parts
                    .check(
                        SharedString::from(format!("shape-{key}-tick")),
                        "",
                        row.enabled,
                    )
                    .debug_selector(move || format!("shape-{key}-tick"))
                    .aria_label(description)
                    .track_focus(&row.focus[1])
                    .flex_none()
                    .w(px(28.))
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        studio.change_table_form(window, cx, |form, _, cx| {
                            let Some(shape) = form.shape_mut() else {
                                return;
                            };
                            if shape.list_kept_columns(locale, cx)
                                && let Some(row) = shape.item_mut(key)
                            {
                                row.enabled = !row.enabled;
                            }
                        });
                    }));
                let sample = shown_value_for(form, result, false)
                    .or_else(|| shown_value_for(form, original, true));
                let sample = sample_cell(sample, parts);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        line()
                            .child(div().w(px(26.)).flex_none().child(grip))
                            .child(tick)
                            .child(field)
                            .child(sample),
                    )
                    .children(old.map(|old| old.pl(px(78.))))
                    .children(shape.details.then_some(lines).into_iter().flatten())
            }
            _ => {
                let label = if matches!(&row.what, What::Calculation { .. }) {
                    card.say("as", "thành")
                } else {
                    label
                };
                let name = row.typed_name(cx);
                let sample = sample_cell(shown_value_for(form, &name, false), parts);
                let empty = form
                    .preview
                    .shown
                    .as_ref()
                    .and_then(|shown| {
                        shown
                            .effect
                            .empty_calculations
                            .iter()
                            .find(|(column, _)| column == &name)
                    })
                    .map(|(_, count)| {
                        let n = locale.quantity(*count);
                        parts.note(match (locale, *count) {
                            (Locale::En, 1) => "1 row has no calculated value".into(),
                            (Locale::En, _) => format!("{n} rows have no calculated value"),
                            (Locale::Vi, _) => format!("{n} hàng không có giá trị tính được"),
                        })
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.shape_head(card, at, title, cx))
                    .children(lines)
                    .child(
                        line()
                            .child(div().flex_none().text_color(rgb(theme.muted)).child(label))
                            .child(field)
                            .child(sample),
                    )
                    .children(empty)
            }
        };
        effect::sentence(format!("shape-{key}"), name)
            .child(body)
            .children(problem.map(|problem| problem_line("shape-problem", problem.words, theme)))
    }

    fn shape_grip(
        &self,
        card: Card<'_>,
        at: usize,
        key: usize,
        focus: &FocusHandle,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let before = if card.shape.others == OtherColumns::Keep {
            card.shape.unlisted().len()
        } else {
            0
        };
        self.rule_grip(
            card.form,
            (format!("shape-{key}-earlier"), card.name.to_owned()),
            (key, before + at, before + card.shape.items.len()),
            focus,
            reorder_columns,
            cx,
        )
    }

    /// What the item is, Move up and Remove.
    fn shape_head(
        &self,
        card: Card<'_>,
        at: usize,
        title: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let theme = card.parts.theme;
        let name = card.name;
        let key = card.row.key;
        let [up, remove, ..] = &card.row.focus;
        let grip = self.shape_grip(card, at, key, up, cx);
        let remove = self.item_button(
            format!("shape-{key}-remove"),
            format!("{} {name}", card.say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            remove,
            move |form, window, cx| {
                let Some(shape) = form.shape_mut() else {
                    return;
                };
                let Some(at) = shape.items.iter().position(|row| row.key == key) else {
                    return;
                };
                shape.items.remove(at);
                // To the item that took its place, or the one before.
                let next = shape.items.get(at).or(shape.items.last());
                let next = next.map_or(&shape.focus[2], |row| &row.focus[1]);
                window.focus(next, cx);
            },
            cx,
        );
        let title = div()
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::MEDIUM)
            .child(title);
        line().child(grip).child(title).child(remove)
    }

    /// The columns of the table. A side of a calculation has a number to type
    /// before them.
    fn piece_column(&self, card: Card<'_>, piece: &Piece, number: bool, cx: &Context<Self>) -> Div {
        let locale = card.form.place.locale;
        let (key, item) = (piece.key, card.row.key);
        let columns = &card.shape.table.columns;
        let at = Column::find(columns, piece.chosen.column.as_ref());
        let words = match (at, &piece.chosen.missing) {
            _ if !piece.cell => locale.label(GIVEN_NUMBER).into(),
            (Some(at), _) => columns[at].label.clone().into(),
            (None, Some(missing)) => missing.clone().into(),
            (None, None) => SharedString::from(locale.label(CHOOSE_COLUMN)),
        };
        let first = number.then(|| SharedString::from(locale.label(GIVEN_NUMBER)));
        let before = usize::from(number);
        // Only a column that reads as numbers can be a side of a calculation.
        let offered = columns.iter().enumerate();
        let offered = offered.filter(|(_, column)| column.reads || !number);
        let offered: Vec<_> = offered.map(|(at, _)| at).collect();
        let labels = offered.iter().map(|at| columns[*at].label.clone().into());
        let place = at.and_then(|at| offered.iter().position(|one| *one == at));
        let choices = Choices {
            place: Open::Rule(key, Part::Column),
            id: format!("shape-{key}-column").into(),
            label: format!("{}, {}", card.name, card.say("column", "cột")).into(),
            words,
            chosen: match piece.cell {
                true => place.map(|at| at + before),
                false => Some(0),
            },
            items: first.into_iter().chain(labels).collect(),
        };
        let pick: Pick = Rc::new(move |form, choice, window, cx| {
            let locale = form.place.locale;
            let Some(shape) = form.shape_mut() else {
                return;
            };
            shape.rewrite(item, locale, cx, |shape| {
                match choice.checked_sub(before).map(|at| offered.get(at)) {
                    Some(Some(column)) => shape.choose(key, *column),
                    Some(None) => {}
                    None => {
                        if let Some(piece) = shape.piece_mut(key) {
                            piece.cell = false;
                        }
                    }
                }
            });
            shape.name_it(item, locale, window, cx);
        });
        let list = self.choice(card.form, choices, &piece.focus[0], card.parts, pick, cx);
        div().flex_1().min_w_0().child(list)
    }

    fn side_reading(&self, card: Card<'_>, side: &Piece, cx: &Context<Self>) -> Div {
        let (key, item) = (side.key, card.row.key);
        let ways = formats(side.kind(&card.shape.table)).into_iter();
        let words = card.say("how to read the cells", "cách đọc ô");
        self.reading_field(
            card.form,
            (
                ways.map(CellCompare::Number).collect(),
                CellCompare::Number(side.format),
            ),
            ItemField {
                place: Open::Rule(key, Part::Reading),
                id: format!("shape-{key}-reading").into(),
                label: format!("{}, {words}", card.name).into(),
                focus: &side.focus[1],
            },
            card.parts,
            move |form, way, cx| {
                let locale = form.place.locale;
                let (Some(shape), CellCompare::Number(way)) = (form.shape_mut(), way) else {
                    return;
                };
                shape.rewrite(item, locale, cx, |shape| {
                    if let Some(side) = shape.piece_mut(key) {
                        side.format = way;
                    }
                });
            },
            cx,
        )
    }

    /// The operator, and the places that the result is rounded to.
    fn work_controls(
        &self,
        card: Card<'_>,
        operator: Operator,
        decimals: Option<u8>,
        cx: &Context<Self>,
    ) -> (Div, Div) {
        let locale = card.form.place.locale;
        let key = card.row.key;
        let name = card.name;
        let words = Operator::ALL.iter();
        let words = words.map(|one| operator_words(*one, locale).into());
        let operators = Choices {
            place: Open::Rule(key, Part::Operator),
            id: format!("shape-{key}-operator").into(),
            label: format!("{name}, {}", card.say("what to work out", "tính gì")).into(),
            words: sign(operator).into(),
            chosen: Operator::ALL.iter().position(|one| *one == operator),
            items: words.collect(),
        };
        let choose: Pick = Rc::new(move |form, choice, window, cx| {
            let locale = form.place.locale;
            let Some(shape) = form.shape_mut() else {
                return;
            };
            let row = shape.item_mut(key).map(|row| &mut row.what);
            if let Some(What::Calculation {
                operator,
                decimals,
                by_form,
                ..
            }) = row
            {
                *operator = Operator::ALL[choice];
                if *operator == Operator::Divide && decimals.is_none() {
                    (*decimals, *by_form) = (Some(USUAL_DECIMALS), true);
                } else if *operator != Operator::Divide && *by_form {
                    (*decimals, *by_form) = (None, false);
                }
            }
            shape.name_it(key, locale, window, cx);
        });
        let round = places(operator);
        let words = round.iter().map(|one| places_words(*one, locale).into());
        let rounds = Choices {
            place: Open::Rule(key, Part::Decimals),
            id: format!("shape-{key}-decimals").into(),
            label: format!("{name}, {}", card.say("decimals", "số chữ số thập phân")).into(),
            words: places_words(decimals, locale).into(),
            chosen: round.iter().position(|one| *one == decimals),
            items: words.collect(),
        };
        let pick: Pick = Rc::new(move |form, choice, _, _| {
            let row = form.shape_mut().and_then(|shape| shape.item_mut(key));
            if let Some(What::Calculation {
                decimals, by_form, ..
            }) = row.map(|row| &mut row.what)
            {
                (*decimals, *by_form) = (round[choice], false);
            }
        });
        let [_, _, operator, decimals, ..] = &card.row.focus;
        let operators = self.choice(card.form, operators, operator, card.parts, choose, cx);
        let rounds = self.choice(card.form, rounds, decimals, card.parts, pick, cx);
        (
            div().w(px(58.)).flex_none().child(operators),
            div().flex_1().min_w_0().child(rounds),
        )
    }

    /// Something typed, or a variable of this type.
    fn given_field(&self, card: Card<'_>, piece: &Piece, kind: Scalar, cx: &Context<Self>) -> Div {
        let key = piece.key;
        let field = self.typed_or_chosen(
            card.form,
            &piece.given,
            Named {
                place: Open::Rule(key, Part::Value(0)),
                id: format!("shape-{key}-value").into(),
                label: format!("{}, {}", card.name, card.say("value", "giá trị")).into(),
                button: card.say("Use a data item", "Dùng mục dữ liệu"),
                gone: card.say("Data item not found", "Không tìm thấy mục dữ liệu"),
                icon: Icon::Variable,
                type_again: Some(card.say("Type a value", "Nhập giá trị")),
                kind,
                items: self.variables_of(kind),
            },
            move |form| Some(&mut form.shape_mut()?.piece_mut(key)?.given),
            card.parts,
            cx,
        );
        div().flex_1().min_w_0().child(field)
    }

    /// Each part of a text with its Remove, and the ways to add one.
    fn text_lines(&self, card: Card<'_>, pieces: &[Piece], cx: &Context<Self>) -> Vec<Div> {
        let theme = card.parts.theme;
        let item = card.row.key;
        let mut lines = Vec::with_capacity(pieces.len() + 1);
        for (at, piece) in pieces.iter().enumerate() {
            let key = piece.key;
            let name = format!("{}, {} {}", card.name, card.say("part", "phần"), at + 1);
            let part = Card {
                name: &name,
                ..card
            };
            let field = match piece.cell {
                true => self.piece_column(part, piece, false, cx),
                false => self.given_field(part, piece, Scalar::Text, cx),
            };
            let remove = self.item_button(
                format!("shape-{key}-remove"),
                format!("{} {name}", card.say("Remove", "Bỏ")),
                Icon::Close.glyph(theme.ink),
                &piece.focus[1],
                move |form, window, cx| {
                    let locale = form.place.locale;
                    let Some(shape) = form.shape_mut() else {
                        return;
                    };
                    let Some(row) = shape.item_mut(item) else {
                        return;
                    };
                    let What::Text(pieces) = &mut row.what else {
                        return;
                    };
                    pieces.retain(|piece| piece.key != key);
                    let next = pieces.get(at).or(pieces.last());
                    let next = next.map_or(&row.focus[4], |piece| &piece.focus[1]);
                    window.focus(next, cx);
                    shape.name_it(item, locale, window, cx);
                },
                cx,
            );
            lines.push(line().child(field).child(remove));
        }
        let full = (pieces.len() >= MAX_TEXT_PARTS).then(|| {
            card.say(
                "One text has at most 16 parts.",
                "Một cột ghép có tối đa 16 phần.",
            )
        });
        let more = |id: &str, words: &'static str, focus: &FocusHandle, cell: bool| {
            let id = format!("shape-{item}-{id}");
            let add = move |form: &mut TableForm, window: &mut Window, cx: &mut Context<Self>| {
                let locale = form.place.locale;
                let Some(shape) = form.shape_mut() else {
                    return;
                };
                let value = (!cell).then(|| RuleValue::Literal(String::new()));
                let piece = shape.piece(value, locale, cx);
                if let Some(first) = piece.first(cx) {
                    window.focus(&first, cx);
                }
                if let Some(What::Text(pieces)) = shape.item_mut(item).map(|row| &mut row.what) {
                    pieces.push(piece);
                }
            };
            Parts::new(theme, Density::Compact)
                .state(full.map_or(State::Rest, State::Disabled))
                .button(
                    SharedString::from(id.clone()),
                    Button::Quiet,
                    words,
                    Some(Icon::Plus),
                )
                .debug_selector(move || id)
                .track_focus(focus)
                .when(full.is_none(), |button| {
                    button.on_click(cx.listener(move |studio, _, window, cx| {
                        studio.change_table_form(window, cx, add);
                    }))
                })
        };
        let [.., add_cell, add_text] = &card.row.focus;
        let cell = more("add-column", card.say("Column", "Cột"), add_cell, true);
        let text = more("add-text", card.say("Text", "Chữ"), add_text, false);
        lines.push(line().child(cell).child(text));
        lines
    }
}
