//! For each row of a table: which columns the steps inside can use. Each
//! chosen column is a text of the row that the round is at.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{
    MAX_ROW_CELLS,
    workflow::column_identity::authoring_provider::{
        RowColumn, RowLoopIssue, RowLoopStage, RowLoopTarget, SavedTableTarget,
    },
};
use one_table::Chosen;
use view::problem_line;

pub(super) const ID: &str = "control.for_each";
pub(super) const NAME: Msg = crate::model::ROWS_TITLE;
const ROW_NUMBER: Msg = Msg::Source("Row number", "Số thứ tự hàng");
const TOO_MANY: Msg = Msg::Source("Choose at most 32 columns.", "Chọn tối đa 32 cột.");
const GONE: Msg = Msg::Source(
    "This column is not in the table. Take it out, or read another table.",
    "Bảng không có cột này. Hãy bỏ chọn, hoặc đọc bảng khác.",
);
const IN_USE: Msg = Msg::Source(
    "A step inside uses a column that you took out. Change that step first.",
    "Một bước bên trong đang dùng cột vừa bỏ. Hãy sửa bước đó trước.",
);
/// A table with more columns than this starts with none of them.
const FEW: usize = 12;
/// The source, what the boxes are for, all or none.
const BEFORE_COLUMNS: usize = 3;

/// A column of the table, or one that the saved step had.
struct Cell {
    chosen: Chosen,
    caption: String,
    on: bool,
    /// The value that the steps inside know it by.
    saved: Option<Variable>,
    focus: FocusHandle,
}

pub(super) struct Rows {
    pub(super) table: OneTable,
    cells: Vec<Cell>,
    by_user: bool,
    /// There is a list to go through in place of a table.
    lists: bool,
    /// All, None, A list instead.
    focus: [FocusHandle; 3],
}

fn new_stop(cx: &mut Context<Studio>) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// A heading of a file can have a line break, and a name cannot.
pub(super) fn in_one_line(caption: &str) -> String {
    let words = caption.split(|c: char| c.is_whitespace() || c.is_control());
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Rows {
    fn new(
        table: OneTable,
        saved: Option<Vec<(Chosen, Variable)>>,
        lists: bool,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut rows = Self {
            table,
            cells: Vec::new(),
            by_user: saved.is_some(),
            lists,
            focus: std::array::from_fn(|_| new_stop(cx)),
        };
        rows.list(saved.unwrap_or_default(), cx);
        rows
    }

    /// Every column of the table, with what was held of it. What the table does
    /// not have stays at the end, for the user to take out.
    fn list(&mut self, held: Vec<(Chosen, Variable)>, cx: &mut Context<Studio>) {
        let on = !self.by_user && self.table.columns.len() <= FEW;
        let cells = self.table.columns.iter().map(|column| {
            let mut chosen = Chosen::default();
            chosen.set(column);
            Cell {
                chosen,
                caption: column.caption.clone(),
                on,
                saved: None,
                focus: new_stop(cx),
            }
        });
        self.cells = cells.collect();
        for (chosen, variable) in held {
            let at = Column::find(&self.table.columns, chosen.column.as_ref());
            let free = at.and_then(|at| self.cells.get_mut(at));
            if let Some(cell) = free.filter(|cell| cell.saved.is_none()) {
                cell.on = true;
                cell.saved = Some(variable);
                continue;
            }
            self.cells.push(Cell {
                caption: chosen.missing.clone().unwrap_or(variable.name.clone()),
                chosen,
                on: true,
                saved: Some(variable),
                focus: new_stop(cx),
            });
        }
    }

    /// The columns with the same names stay chosen, and the steps inside keep
    /// the values that they use.
    pub(super) fn take_table(&mut self, table: OneTable, locale: Locale, cx: &mut Context<Studio>) {
        let before = std::mem::replace(&mut self.table, table);
        let mut held = Vec::new();
        let mut names = Vec::new();
        for mut cell in std::mem::take(&mut self.cells) {
            if !cell.on || !(self.by_user || cell.saved.is_some()) {
                continue;
            }
            cell.chosen.follow(&before, &self.table, locale);
            match cell.saved {
                Some(variable) => held.push((cell.chosen, variable)),
                None => names.push(cell.caption),
            }
        }
        self.list(held, cx);
        for cell in &mut self.cells {
            cell.on |= names.contains(&cell.caption);
        }
    }

    fn chosen(&self) -> impl Iterator<Item = (usize, &Cell)> {
        self.cells.iter().enumerate().filter(|(_, cell)| cell.on)
    }

    /// The name of the row number, and of each chosen column.
    fn names(&self, draft: &Draft, locale: Locale) -> (String, Vec<(usize, String)>) {
        let number = draft.free_name(locale.label(ROW_NUMBER), &[]);
        let mut taken = vec![number.clone()];
        let mut names = Vec::new();
        for (at, cell) in self.chosen() {
            let name = cell.saved.as_ref().map(|one| one.name.clone());
            let name = name.unwrap_or_else(|| match in_one_line(&cell.caption).as_str() {
                "" => draft.free_name(&format!("{} {}", locale.label(COLUMN), at + 1), &taken),
                caption => draft.free_name(caption, &taken),
            });
            taken.push(name.clone());
            names.push((at, name));
        }
        (number, names)
    }

    /// The source, the words, all or none, each column, a list instead.
    pub(super) fn blocks(&self) -> Vec<Vec<FocusHandle>> {
        let [all, none, list] = self.focus.clone();
        let cells = self.cells.iter().map(|cell| vec![cell.focus.clone()]);
        [Vec::new(), Vec::new(), vec![all, none]]
            .into_iter()
            .chain(cells)
            .chain(self.lists.then(|| vec![list]))
            .collect()
    }

    pub(super) fn wrong_part(&self, at: usize) -> Option<FocusHandle> {
        self.cells.get(at).map(|cell| cell.focus.clone())
    }

    pub(super) fn ticked(&self) -> Vec<usize> {
        self.chosen().map(|(at, _)| at).collect()
    }

    pub(super) fn config(&self, locale: Locale) -> Result<Vec<(usize, ColumnRef)>, Problem> {
        let mut columns = Vec::new();
        for (at, cell) in self.chosen() {
            let wrong = |words| Problem {
                at: Spot::Item(at),
                words: locale.label(words),
            };
            // A second value of the same column has no box of its own.
            let known = cell.chosen.live(&self.table);
            columns.push((at, known.ok_or_else(|| wrong(GONE))?));
            if columns.len() > MAX_ROW_CELLS {
                return Err(wrong(TOO_MANY));
            }
        }
        Ok(columns)
    }

    pub(super) fn refused(&self, _: TypedTableApplyIssue, locale: Locale) -> Problem {
        Problem::form(STALE, locale)
    }
}

const COLUMN: Msg = Msg::Source("Column", "Cột");

impl TableForm {
    fn rows_mut(&mut self) -> Option<&mut Rows> {
        match &mut self.kind {
            Kind::Rows(rows) => Some(rows),
            _ => None,
        }
    }
}

fn tick(on: bool) -> impl Fn(&mut TableForm) + 'static {
    move |form| {
        let Some(rows) = form.rows_mut() else { return };
        rows.by_user = true;
        for cell in &mut rows.cells {
            cell.on = on;
        }
    }
}

impl Studio {
    /// Open the form for a loop over the rows of the table that is ready at the
    /// place of the popup. False when there is none.
    pub(in crate::studio) fn open_row_loop_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(draft), Some(attached), Some(picker)) = (
            self.document.editable(),
            self.tabular_metadata.as_ref(),
            &self.picker,
        ) else {
            return false;
        };
        let table = picker.table_source(draft, attached, &self.document_session);
        let Some(table) = table.cloned() else {
            return false;
        };
        let lists = draft.editor().for_each_sources(&picker.target.slot);
        let lists = lists.is_ok_and(|lists| !lists.is_empty());
        self.show_row_loop_form(table, None, lists, window, cx)
    }

    fn show_row_loop_form(
        &mut self,
        table: Id,
        saved: Option<Vec<(ColumnRef, Variable)>>,
        lists: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(read) = self.columns_of(&table, true) else {
            return false;
        };
        let (Some(pin), Some(picker), Some(attached)) = (
            DraftPin::current(self),
            &self.picker,
            self.tabular_metadata.as_ref(),
        ) else {
            return false;
        };
        let place = Place {
            pin,
            slot: picker.target.slot.clone(),
            locale: picker.filter.locale,
            known: Some((table, attached.lease.clone())),
        };
        let saved = saved.map(|saved| {
            let (columns, variables): (Vec<_>, Vec<_>) = saved.into_iter().unzip();
            let chosen = self.saved_choices(&read, columns, place.locale);
            chosen.into_iter().zip(variables).collect()
        });
        let kind = Kind::Rows(Box::new(Rows::new(read, saved, lists, cx)));
        self.show_table_form(place, kind, None, window, cx);
        true
    }

    /// The saved loop in a popup of its own. False when it goes through a list,
    /// or when nothing is known of the columns of its table.
    pub(in crate::studio) fn reopen_row_loop_form(
        &mut self,
        pin: &DraftPin,
        step: &Id,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.blocked(cx) || !self.may_open_form(window) || !pin.matches(self) {
            return false;
        }
        let Some(draft) = self.document.editable() else {
            return false;
        };
        let Some(Node::ForEach { items, cells, .. }) = draft.node(step) else {
            return false;
        };
        let variables = draft.document().variables();
        let find = |id: &Id| variables.iter().find(|one| one.id == *id);
        let over_rows = find(items).is_some_and(|one| one.ty == Scalar::DataTable);
        if !over_rows || !self.table_is_known(items) {
            return false;
        }
        let table = items.clone();
        let cells = cells.iter();
        let cells = cells.filter_map(|cell| Some((cell.column.clone(), find(&cell.item)?.clone())));
        let cells = cells.collect();
        // The rows to look at are those that come to the loop.
        let Some((seq, at)) = draft.root().locate(step) else {
            return false;
        };
        let before = seq.target(at);
        let target = SavedTableTarget {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: step.clone(),
        };
        self.recall_columns(&table, Some(step));
        self.open_picker(before, Some(restore), true, window, cx);
        let Some(picker) = self.picker.as_mut() else {
            return false;
        };
        picker.saved_table = Some(target);
        let shown = self.show_row_loop_form(table, Some(cells), false, window, cx);
        if !shown {
            self.close_picker(window, cx);
        }
        shown
    }

    /// The same place, with the form for a list.
    fn go_through_a_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let returning = picker.configuration_return.clone();
        if let Some(form) = picker.table_form.take() {
            self.retire_table_form(&form);
        }
        self.configure_loop(window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.configuration_return = returning;
        }
    }

    pub(super) fn edit_with_row_loop_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let Kind::Rows(rows) = &form.kind else {
            return Err(stale());
        };
        let chosen = rows.config(locale)?;
        let draft = self.document.editable().ok_or_else(stale)?;
        let revision = draft.document().revision();
        let (number, names) = rows.names(draft, locale);
        let text = |prefix: &str, name| Variable {
            id: draft.fresh_authored_id(prefix, revision),
            name,
            ty: Scalar::Text,
            scope: Scope::Local,
        };
        let columns = chosen
            .into_iter()
            .zip(names)
            .map(|((at, column), (_, name))| {
                let saved = rows.cells[at].saved.clone();
                let item = saved.unwrap_or_else(|| text(&format!("cell{}", at + 1), name));
                RowColumn { column, item }
            });
        let columns = columns.collect();
        let (target, node_id) = match picker.saved_table.clone() {
            Some(target) => (RowLoopTarget::Saved(target), None),
            None => {
                let node_id = draft.fresh_authored_id("for_each", revision);
                let target = RowLoopTarget::Insert {
                    slot: form.place.slot.clone(),
                    node_id: node_id.clone(),
                    item: text("row", number),
                };
                (target, Some(node_id))
            }
        };
        let anchor = node_id
            .is_some()
            .then(|| self.capture_insert_edit_point(&picker.target, window))
            .flatten();
        let wrong = |issue| match issue {
            RowLoopIssue::Edit(_) if node_id.is_none() => Problem::form(IN_USE, locale),
            _ => stale(),
        };
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        let known = &mut self.tabular_metadata.as_mut().ok_or_else(stale)?.attachment;
        let workflow = draft.workflow_draft_mut();
        let session = &self.document_session;
        let (visit, lease) = (&rows.table.visit, &rows.table.lease);
        let request = RowLoopStage {
            target: target.clone(),
            columns,
        };
        let staged = known.stage_row_loop(workflow, session, visit, lease, request);
        let staged = staged.map_err(wrong)?;
        known
            .apply_row_loop(workflow, session, visit, lease, &target, staged)
            .map_err(wrong)?;
        if node_id.is_some() {
            draft.selected = node_id;
            draft.additional_steps.clear();
        }
        self.table_published();
        self.close_picker(window, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The blocks of the settings, one for each of `Rows::blocks`.
    pub(super) fn row_loop_settings(
        &self,
        form: &TableForm,
        rows: &Rows,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [all, none, list] = &rows.focus;
        let source = self.source_block(form, &rows.table.source, parts, cx);
        let words = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(say(
                "Columns to use inside",
                "Cột dùng ở bên trong",
            )))
            .child(parts.note(say(
                "The steps inside run once for each row. A ticked column is a text there, with the cell of that row.",
                "Các bước bên trong chạy một lần cho mỗi hàng. Cột được chọn là một đoạn chữ, lấy từ ô của hàng đó.",
            )));
        let count = rows.chosen().count();
        let is_all = count == rows.cells.len();
        let words_all = say("All", "Tất cả");
        let all = self.choice_segment("rows-all", words_all, is_all, all, tick(true), cx);
        let words_none = say("None", "Không cột nào");
        let none = self.choice_segment("rows-none", words_none, count == 0, none, tick(false), cx);
        let name = say("Columns", "Các cột");
        let choice = self.two_choices(name, [all, none], parts.theme);
        let mut blocks = vec![
            source.into_any_element(),
            words.into_any_element(),
            choice.into_any_element(),
        ];
        debug_assert_eq!(blocks.len(), BEFORE_COLUMNS);
        let names = self.document.editable();
        let names = names.map_or_else(Vec::new, |draft| rows.names(draft, locale).1);
        blocks.extend(rows.cells.iter().enumerate().map(|(at, cell)| {
            let name = names.iter().find(|(of, _)| *of == at);
            let name = name.map(|(_, name)| name.as_str());
            self.row_cell(form, at, cell, name, parts.theme, cx)
        }));
        if rows.lists {
            let words = say("Go through a list instead", "Đi qua một danh sách");
            let button = Parts::new(parts.theme, Density::Compact)
                .button("rows-use-list", Button::Quiet, words, None)
                .debug_selector(|| "rows-use-list".into())
                .track_focus(list)
                .on_click(cx.listener(|s, _, window, cx| s.go_through_a_list(window, cx)));
            blocks.push(div().flex().flex_none().child(button).into_any_element());
        }
        blocks
    }

    fn row_cell(
        &self,
        form: &TableForm,
        at: usize,
        cell: &Cell,
        name: Option<&str>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        // Another thing in the workflow has the name of the column.
        let words = match name.filter(|name| *name != in_one_line(&cell.caption)) {
            Some(name) if cell.chosen.missing.is_none() => format!("{} → {name}", cell.caption),
            _ => cell.caption.clone(),
        };
        let problem = form.problem.as_ref();
        let problem = problem.filter(|problem| problem.at == Spot::Item(at));
        let check = Parts::new(theme, Density::Compact)
            .check(("rows-column", at), words, cell.on)
            .debug_selector(move || format!("rows-column-{at}"))
            .track_focus(&cell.focus)
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, |form, _, _| {
                    let Some(rows) = form.rows_mut() else { return };
                    if let Some(cell) = rows.cells.get_mut(at) {
                        cell.on = !cell.on;
                        rows.by_user = true;
                    }
                });
            }));
        div()
            .flex()
            .flex_none()
            .flex_col()
            // They belong together, closer than the blocks around them.
            .mt(px(4. - metrics::SPACE_14))
            .child(check)
            .children(
                problem.map(|problem| problem_line("table-form-problem", problem.words, theme)),
            )
            .into_any_element()
    }
}
