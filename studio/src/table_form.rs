//! The form of a step that works on tables, or puts a text together: a heading, the settings, the rows
//! that the step would give, and the buttons. It opens for a new step and for
//! one that is there, and the workflow changes once, when Apply is pressed.
//! What each step asks is in its own file: `filter.rs`, `sort.rs`, `group.rs`,
//! `join.rs`, `read.rs`, `shape.rs`, `compose.rs`, `formula.rs`,
//! `condition.rs`, `row_loop.rs`.
use super::*;
use crate::catalog::Msg;
use gpui::Subscription;
use lensweft_editor::{
    CatalogAction, InsertionSlot, Scalar, Scope, Variable,
    workflow::{
        WorkflowDraft,
        column_identity::{
            ColumnRef,
            authoring_provider::{
                CompareStage, StagedCompare, StagedTypedJoin, StagedTypedTable, StagedWire,
                TypedJoinStage, TypedTableApplyIssue, TypedTableStage, TypedTableTarget,
            },
        },
    },
};
use predicate_picker::Offer;
use tabular_authoring::saved::{STALE, column_label, lost_label};

#[path = "table_form/compare_preview.rs"]
mod compare_preview;
#[path = "table_form/compose.rs"]
mod compose;
#[path = "table_form/condition.rs"]
mod condition;
#[path = "table_form/effect.rs"]
mod effect;
#[path = "table_form/filter.rs"]
mod filter;
#[path = "table_form/formula.rs"]
mod formula;
#[path = "table_form/group.rs"]
mod group;
#[path = "table_form/in_words.rs"]
mod in_words;
#[path = "table_form/join.rs"]
mod join;
#[path = "table_form/leaving.rs"]
mod leaving;
#[path = "table_form/matching.rs"]
pub(super) mod matching;
#[path = "table_form/one_table.rs"]
mod one_table;
#[path = "table_form/paired_rows.rs"]
mod paired_rows;
#[path = "table_form/pairs.rs"]
mod pairs;
#[cfg(test)]
#[path = "table_form/presses.rs"]
pub(super) mod presses;
#[path = "table_form/preview.rs"]
mod preview;
#[path = "table_form/read.rs"]
mod read;
#[path = "table_form/row_loop.rs"]
mod row_loop;
#[path = "table_form/rules.rs"]
mod rules;
pub(super) use rules::reading_words;
#[path = "table_form/script.rs"]
mod script;
#[path = "table_form/shape.rs"]
mod shape;
#[path = "table_form/sort.rs"]
mod sort;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "table_form/tests.rs"]
mod tests;
#[path = "table_form/view.rs"]
mod view;
#[path = "table_form/waiting.rs"]
mod waiting;
use compose::Compose;
use condition::Condition;
use filter::Filter;
use formula::Calculation;
pub(super) use formula::holds_formula;
use group::Group;
pub(super) use in_words::in_words;
use join::Join;
pub(super) use join::{
    PairPart,
    compare::{Asked, RuleOffer},
};
use one_table::OneTable;
use preview::Preview;
use read::Read;
pub(super) use read::holds_read;
use row_loop::Rows;
use rules::{Column, ValueField};
pub(super) use rules::{Part, operator_words};
use script::Script;
pub(super) use script::{holds_script, kind_words as script_kind_words};
pub(super) use shape::Opening as ShapeOpening;
use shape::Shape;
use sort::Sort;
use view::REMOVE;

const CHOOSE_COLUMN: Msg = Msg::Source("Choose a column", "Chọn cột");
const STEP: Msg = Msg::Source("Step", "Bước");
const NAME_RESULT: Msg = Msg::Source("Give the result a name.", "Hãy đặt tên cho kết quả.");
const NAME_TAKEN: Msg = Msg::Source(
    "Something in this workflow has this name. Use another one.",
    "Quy trình này đã có tên đó. Hãy dùng tên khác.",
);
const SAME_RESULT: Msg = Msg::Source(
    "Each result needs a table of its own. Choose another one.",
    "Mỗi kết quả cần một bảng riêng. Hãy chọn bảng khác.",
);
const RESULT_GONE: Msg = Msg::Source(
    "The table for the result is gone. Choose another one.",
    "Bảng nhận kết quả không còn. Hãy chọn bảng khác.",
);

/// The one list that is open in the form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Open {
    /// The part of the rule, the sort key, the column or the calculation with
    /// this key.
    Rule(usize, Part),
    /// The part of the pair of columns with this key.
    Pair(usize, PairPart),
    /// The first or the second table that comes in.
    Source(usize),
    /// The variables for the path of the file.
    File,
    /// A file option, sort direction or other setting with a finite choice.
    Option(usize),
    /// The table for the first or the second result.
    Result(usize),
}

/// Where a problem is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Spot {
    Form,
    /// The rule, the sort key or the pair at this place. In a Group the
    /// calculations follow the columns.
    Item(usize),
    /// The columns to add.
    Columns,
    CompareSource(usize),
    CompareName(usize),
    Result(usize),
    /// The code beside the settings.
    Code,
}

/// What keeps Apply from working.
struct Problem {
    at: Spot,
    words: &'static str,
}

/// The step that the form is for, with its own settings.
enum Kind {
    Filter(Box<Filter>),
    Sort(Box<Sort>),
    Group(Box<Group>),
    Shape(Box<Shape>),
    Join(Box<Join>),
    Read(Box<Read>),
    Compose(Box<Compose>),
    Formula(Box<Calculation>),
    Script(Box<Script>),
    If(Box<Condition>),
    Rows(Box<Rows>),
}

/// What the form was opened for. Apply does nothing once it is another.
struct Place {
    pin: DraftPin,
    slot: InsertionSlot,
    locale: Locale,
    /// The table that comes in, and what is known of its columns. A step that
    /// reads a file has none.
    known: Option<(Id, Rc<()>)>,
}

impl Place {
    fn of(offer: &Rc<Offer>) -> Self {
        Self {
            pin: offer.pin.clone(),
            slot: offer.slot.clone(),
            locale: offer.locale,
            known: Some((offer.table.clone(), offer.lease.clone())),
        }
    }
}

/// One thing that the step gives, and the name it has when nobody names it.
struct Gives {
    label: Msg,
    name: Msg,
}

pub(super) struct TableForm {
    /// Where the canvas was. Closing without changes goes back there.
    pub(super) canvas_before: Point<Pixels>,
    place: Place,
    kind: Kind,
    /// The tables that can take a result in place of a new one.
    results: Vec<(Id, String)>,
    /// The tables that a step with one table can read, the field for it, and
    /// the one that the user just chose. It is read right after the change.
    sources: Vec<(Id, String)>,
    source: FocusHandle,
    wanted: Option<Id>,
    result: Vec<ValueField>,
    open: Option<Open>,
    problem: Option<Problem>,
    scroll: ScrollHandle,
    preview: Preview,
    /// In a small window: the rows are shown in place of the settings.
    shows_rows: bool,
    /// There was something to show beside the fields. The room for it stays, so
    /// that nothing jumps while the settings change.
    grew: std::cell::Cell<bool>,
    tabs: [FocusHandle; 2],
    before: leaving::Before,
}

impl TableForm {
    pub(super) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// The tables or the file that the step reads, for the card of a new step.
    pub(super) fn given_words(&self, studio: &Studio, cx: &App) -> Option<String> {
        if let Kind::Read(read) = &self.kind {
            let path = match read.typed_path(cx) {
                Some(path) => path,
                None => match read.path.value(cx) {
                    lensweft_editor::workflow::typed_table::RuleValue::Literal(path) => path,
                    lensweft_editor::workflow::typed_table::RuleValue::Variable(id) => {
                        return studio.value_name(&id);
                    }
                },
            };
            return Some(file_form::file_name(&path).to_owned());
        }
        let tables = match self.join() {
            Some(join) => join.sources().map(Id::clone).to_vec(),
            None => self.place.known.iter().map(|(id, _)| id.clone()).collect(),
        };
        let names: Vec<_> = tables
            .iter()
            .filter_map(|id| studio.value_name(id))
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    pub(super) fn made_words(&self, cx: &App) -> Option<String> {
        let first = self.result.first()?;
        Some(first.input.read(cx).value().to_owned())
    }

    /// Two tables side by side.
    pub(super) fn compares_two(&self) -> bool {
        matches!(&self.kind, Kind::Join(join) if join.comparison.is_some())
    }

    /// Rows, code or a text to look at beside the fields. Before there is
    /// anything the fields stand alone.
    pub(super) fn shows_more(&self) -> bool {
        self.grew.get()
    }

    pub(super) fn settle_room(&self, _cx: &App) {
        let now = match &self.kind {
            Kind::Script(_) => true,
            Kind::If(_) | Kind::Compose(_) => false,
            Kind::Formula(formula) => formula.has_answer(),
            _ => self.preview.shown.is_some(),
        };
        if now {
            self.grew.set(true);
        }
    }

    /// Rows come from files that Studio opens only when the user says so.
    fn has_rows(&self) -> bool {
        !matches!(
            self.kind,
            Kind::Script(_) | Kind::If(_) | Kind::Compose(_) | Kind::Formula(_)
        )
    }
}

/// The settings as the program takes them.
#[derive(PartialEq)]
enum Config {
    Table(lensweft_editor::workflow::typed_table::TypedTableConfig),
    Join(lensweft_editor::workflow::typed_join::TypedJoin),
    Compare(lensweft_editor::workflow::typed_join::CompareTables),
    /// The inputs of the step.
    Read(Vec<(String, lensweft_editor::Input)>),
    Text(lensweft_editor::recipe::Pieces),
    Formula(lensweft_editor::formula::Formula),
    /// The step keeps its settings its own way.
    Script(lensweft_editor::script::ScriptSetting),
    Condition(lensweft_editor::IfV2Condition),
    /// The chosen columns of a loop, by their place in the form.
    Rows(Vec<(usize, ColumnRef)>),
}

/// A checked edit that is not made yet.
enum Staged {
    Table(StagedTypedTable),
    Join(StagedTypedJoin),
    Compare(StagedCompare),
    /// The step, and the table to declare with it.
    Read(Action, Option<Variable>),
}

impl Kind {
    fn action(&self) -> &'static str {
        match self {
            Self::Filter(_) => "data.filter",
            Self::Sort(_) => "data.sort",
            Self::Group(_) => "data.group",
            Self::Shape(_) => "data.map_columns",
            Self::Join(_) => "data.join",
            Self::Read(_) => read::ID,
            Self::Compose(_) => compose::ID,
            Self::Formula(_) => formula::ID,
            Self::Script(script) => script.entry.id,
            Self::If(_) => condition::ID,
            Self::Rows(_) => row_loop::ID,
        }
    }

    fn name(&self) -> Msg {
        match self {
            Self::Filter(_) => Msg::Source("Filter rows", "Lọc hàng"),
            Self::Sort(_) => sort::NAME,
            Self::Group(_) => group::NAME,
            Self::Shape(_) => shape::NAME,
            Self::Join(join) if join.comparison.is_some() => join::compare::NAME,
            Self::Join(_) => join::NAME,
            Self::Read(_) => read::NAME,
            Self::Compose(_) => compose::NAME,
            Self::Formula(_) => formula::NAME,
            Self::Script(script) => script.entry.title,
            Self::If(_) => condition::NAME,
            Self::Rows(_) => row_loop::NAME,
        }
    }

    fn gives(&self) -> &'static [Gives] {
        match self {
            Self::Filter(_) => &filter::GIVES,
            Self::Sort(_) => &sort::GIVES,
            Self::Group(_) => &group::GIVES,
            Self::Shape(_) => &shape::GIVES,
            Self::Join(join) if join.comparison.is_some() => &join::compare::GIVES,
            Self::Join(_) => &join::GIVES,
            Self::Read(_) => &read::GIVES,
            Self::Compose(_) => &compose::GIVES,
            Self::Formula(_) => &formula::GIVES,
            // Its results are part of its settings.
            Self::Script(_) | Self::If(_) | Self::Rows(_) => &[],
        }
    }

    fn file_table_stage(&self) -> bool {
        matches!(
            self,
            Self::Read(_)
                | Self::Filter(_)
                | Self::Sort(_)
                | Self::Group(_)
                | Self::Shape(_)
                | Self::Join(_)
        )
    }

    fn result_label(&self, at: usize, locale: Locale) -> &'static str {
        let gives = self.gives();
        locale.label(if self.file_table_stage() && gives.len() == 1 {
            crate::ui::form_controls::save_as::TITLE
        } else {
            gives[at].label
        })
    }

    /// What a result is.
    fn gives_a(&self) -> Scalar {
        match self {
            Self::Compose(_) => Scalar::Text,
            Self::Formula(formula) => formula.ty(),
            _ => Scalar::DataTable,
        }
    }

    /// Everything that takes the keyboard, for each block of the settings.
    fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        match self {
            Self::Filter(filter) => filter.blocks(cx),
            Self::Sort(sort) => sort.blocks(),
            Self::Group(group) => group.blocks(cx),
            Self::Shape(shape) => shape.blocks(cx),
            Self::Join(join) => join.blocks(cx),
            Self::Read(read) => read.blocks(cx),
            Self::Compose(compose) => compose.blocks(cx),
            Self::Formula(formula) => formula.blocks(cx),
            Self::Script(script) => script.blocks(cx),
            Self::If(condition) => condition.blocks(cx),
            Self::Rows(rows) => rows.blocks(),
        }
    }

    fn is_composing(&self, cx: &App) -> bool {
        match self {
            Self::Filter(filter) => filter.is_composing(cx),
            Self::Group(group) => group.is_composing(cx),
            Self::Shape(shape) => shape.is_composing(cx),
            Self::Read(read) => read.path.input.read(cx).is_composing(),
            Self::Compose(compose) => compose.is_composing(cx),
            Self::Formula(formula) => formula.is_composing(cx),
            Self::Script(script) => script.is_composing(cx),
            Self::If(condition) => condition.is_composing(cx),
            Self::Join(join) => join
                .comparison
                .as_ref()
                .is_some_and(|compare| compare.is_composing(cx)),
            Self::Sort(_) | Self::Rows(_) => false,
        }
    }

    /// What the form says now, or the first place that is not finished.
    fn config(&self, locale: Locale, cx: &App) -> Result<Config, Problem> {
        match self {
            Self::Filter(filter) => filter.config(locale, cx).map(Config::Table),
            Self::Sort(sort) => sort.config(locale).map(Config::Table),
            Self::Group(group) => group.config(locale, cx).map(Config::Table),
            Self::Shape(shape) => shape.config(locale, cx).map(Config::Table),
            Self::Join(join) => match &join.comparison {
                Some(compare) => compare.draft(join, locale, cx).map(Config::Compare),
                None => join.config(locale).map(Config::Join),
            },
            Self::Read(read) => read.config(locale, cx).map(Config::Read),
            Self::Compose(compose) => compose.config(locale, cx).map(Config::Text),
            Self::Formula(formula) => formula.config(locale).map(Config::Formula),
            Self::Script(script) => script.config(locale, cx).map(Config::Script),
            Self::If(condition) => condition.config(locale, cx).map(Config::Condition),
            Self::Rows(rows) => rows.config(locale).map(Config::Rows),
        }
    }

    /// The control to start with when the item at this place is wrong.
    fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        match self {
            Self::Filter(filter) => filter.wrong_part(at, cx),
            Self::Sort(sort) => sort.wrong_part(at),
            Self::Group(group) => group.wrong_part(at, cx),
            Self::Shape(shape) => shape.wrong_part(at, cx),
            Self::Join(join) => join.wrong_part(at),
            Self::Read(read) => Some(read.first_focus(cx)),
            Self::Compose(compose) => compose.wrong_part(at, cx),
            Self::Formula(formula) => Some(formula.line_focus(cx)),
            Self::Script(script) => script.wrong_part(at, cx),
            Self::If(condition) => condition.wrong_part(at, cx),
            Self::Rows(rows) => rows.wrong_part(at),
        }
    }

    /// The table of a step that reads only one.
    fn one_table(&self) -> Option<&OneTable> {
        match self {
            Self::Filter(filter) => Some(&filter.table),
            Self::Sort(sort) => Some(&sort.table),
            Self::Group(group) => Some(&group.table),
            Self::Shape(shape) => Some(&shape.table),
            Self::Rows(rows) => Some(&rows.table),
            Self::Join(_)
            | Self::Read(_)
            | Self::Compose(_)
            | Self::Formula(_)
            | Self::Script(_)
            | Self::If(_) => None,
        }
    }

    /// Why the program did not take the settings.
    fn refused(&self, issue: TypedTableApplyIssue, locale: Locale) -> Problem {
        match self {
            Self::Filter(filter) => filter.refused(issue, locale),
            Self::Sort(sort) => sort.refused(issue, locale),
            Self::Group(group) => group.refused(issue, locale),
            Self::Shape(shape) => shape.refused(issue, locale),
            Self::Rows(rows) => rows.refused(issue, locale),
            Self::Join(_)
            | Self::Read(_)
            | Self::Compose(_)
            | Self::Formula(_)
            | Self::Script(_)
            | Self::If(_) => Problem::form(STALE, locale),
        }
    }
}

impl Problem {
    fn form(words: Msg, locale: Locale) -> Self {
        Self {
            at: Spot::Form,
            words: locale.label(words),
        }
    }
}

impl TableForm {
    pub(super) fn menu_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let mut names = self.result.iter();
        self.kind.is_composing(cx) || names.any(|name| name.input.read(cx).is_composing())
    }

    /// The blocks of the part that scrolls: the settings, then each result.
    fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let mut blocks = self.kind.blocks(cx);
        if self.preview.compare_left_out().is_none()
            && let Kind::Join(join) = &self.kind
            && let Some(unavailable) = join.unaccepted_columns()
        {
            for block in &mut blocks {
                block.retain(|focus| focus != unavailable);
            }
        }
        if self.chooses_source() {
            blocks[0].push(self.source.clone());
        }
        blocks.extend(self.result.iter().map(|name| name.stops(cx).collect()));
        blocks
    }

    pub(super) fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        self.blocks(cx).into_iter().flatten().next()
    }

    /// Everything that takes the keyboard, from the top to the end.
    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let tabs = self.tabs.iter().cloned();
        tabs.chain(self.blocks(cx).into_iter().flatten())
            .chain(self.script().into_iter().flat_map(|one| one.side_stops(cx)))
            .chain({ self.formula().into_iter() }.flat_map(|one| one.side_stops(cx)))
            .chain(self.preview.stops(cx))
            .collect()
    }

    /// Bring the part with the keyboard into view.
    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        let blocks = self.blocks(cx);
        let mut blocks = blocks.iter();
        let held = blocks.position(|stops| stops.iter().any(|stop| stop.is_focused(window)));
        // The button for the rows follows the last field.
        let last = self.blocks(cx).len();
        let held = held.or_else(|| self.preview.see.is_focused(window).then_some(last));
        if let Some(at) = held {
            self.scroll.scroll_to_item(at);
        }
    }

    pub(super) fn navigated(&self, window: &Window, cx: &mut Context<Studio>) {
        let values = self
            .filter()
            .into_iter()
            .flat_map(|filter| filter.rules.iter().flat_map(|rule| &rule.values));
        if let Some(field) = self
            .result
            .iter()
            .chain(values)
            .find(|field| field.input.focus_handle(cx).is_focused(window))
        {
            field.input.update(cx, |input, cx| input.navigated(cx));
        }
    }

    /// Whether there is another table that the step can read.
    fn chooses_source(&self) -> bool {
        self.kind.one_table().is_some() && self.sources.len() > 1
    }

    fn filter(&self) -> Option<&Filter> {
        match &self.kind {
            Kind::Filter(filter) => Some(filter),
            _ => None,
        }
    }

    fn filter_mut(&mut self) -> Option<&mut Filter> {
        match &mut self.kind {
            Kind::Filter(filter) => Some(filter),
            _ => None,
        }
    }

    /// The rule of a filter or of an If.
    fn rule_mut(&mut self, key: usize) -> Option<&mut rules::RuleRow> {
        match &mut self.kind {
            Kind::Filter(filter) => filter.rule_mut(key),
            Kind::If(condition) => condition.rule_mut(key),
            _ => None,
        }
    }

    fn remove_rule(&mut self, key: usize) -> Option<FocusHandle> {
        match &mut self.kind {
            Kind::Filter(filter) => filter.remove_rule(key),
            Kind::If(condition) => condition.remove_rule(key),
            _ => None,
        }
    }

    fn sort_mut(&mut self) -> Option<&mut Sort> {
        match &mut self.kind {
            Kind::Sort(sort) => Some(sort),
            _ => None,
        }
    }

    fn group_mut(&mut self) -> Option<&mut Group> {
        match &mut self.kind {
            Kind::Group(group) => Some(group),
            _ => None,
        }
    }

    fn shape_mut(&mut self) -> Option<&mut Shape> {
        match &mut self.kind {
            Kind::Shape(shape) => Some(shape),
            _ => None,
        }
    }

    fn join(&self) -> Option<&Join> {
        match &self.kind {
            Kind::Join(join) => Some(join),
            _ => None,
        }
    }

    fn join_mut(&mut self) -> Option<&mut Join> {
        match &mut self.kind {
            Kind::Join(join) => Some(join),
            _ => None,
        }
    }

    /// The field that a list belongs to.
    fn field_focus(&self, place: Open) -> Option<FocusHandle> {
        match place {
            Open::Rule(key, part) => match &self.kind {
                Kind::Filter(filter) => filter.part_focus(key, part),
                Kind::Sort(sort) => sort.part_focus(key, part),
                Kind::Group(group) => group.part_focus(key, part),
                Kind::Shape(shape) => shape.part_focus(key, part),
                Kind::Compose(compose) => compose.part_focus(key, part),
                Kind::Script(script) => script.part_focus(place),
                Kind::If(condition) => condition.part_focus(key, part),
                Kind::Join(_) | Kind::Read(_) | Kind::Formula(_) | Kind::Rows(_) => None,
            },
            Open::File | Open::Option(_) => match &self.kind {
                Kind::Read(read) => read.part_focus(place),
                Kind::Sort(sort) => match place {
                    Open::Option(key) => sort.direction_focus(key),
                    _ => None,
                },
                Kind::Formula(formula) => formula.part_focus(place),
                Kind::Script(script) => script.part_focus(place),
                _ => None,
            },
            Open::Pair(key, part) => self.join()?.part_focus(key, part),
            Open::Source(at) => match self.join() {
                Some(join) => join.source_focus(at),
                None => Some(self.source.clone()),
            },
            Open::Result(at) => Some(self.result.get(at)?.focus.clone()),
        }
    }
}

fn name_is_taken(draft: &Draft, name: &str) -> bool {
    let name = name.to_lowercase();
    let mut variables = draft.document().variables().iter();
    variables.any(|variable| variable.name.trim().to_lowercase() == name)
}

/// A new variable for the result at this place. It is not in the workflow yet.
fn new_result(draft: &Draft, at: usize, name: String, ty: Scalar) -> Variable {
    let prefix = if at == 0 { "result" } else { "rest" };
    Variable {
        id: draft.fresh_authored_id(prefix, draft.document().revision()),
        name,
        ty,
        scope: Scope::Local,
    }
}

impl Studio {
    fn value_name(&self, id: &Id) -> Option<String> {
        let variables = self.document.editable()?.document().variables();
        let value = variables.iter().find(|value| &value.id == id)?;
        Some(value.name.clone())
    }

    /// Show the form with these settings: for a step at the place of the popup,
    /// or for the saved step that the popup was opened for.
    fn show_table_form(
        &mut self,
        place: Place,
        kind: Kind,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let locale = place.locale;
        let sources = match &kind {
            Kind::Join(join) => join.sources().map(Clone::clone).to_vec(),
            _ => place.known.iter().map(|(table, _)| table.clone()).collect(),
        };
        let results = match &kind {
            Kind::Compose(_) => compose::results(draft),
            Kind::Formula(_) => formula::results(draft),
            Kind::Script(_) | Kind::If(_) | Kind::Rows(_) => Vec::new(),
            _ => predicate_picker::result_tables(draft, &sources),
        };
        let names: Vec<_> = kind
            .gives()
            .iter()
            .map(|one| draft.free_name(locale.label(one.name), &[]))
            .collect();
        let saved = saved.map(|node| {
            let keys = match &kind {
                Kind::Compose(_) => ["text", ""],
                Kind::Formula(_) => ["value", ""],
                _ => ["table", "unmatched"],
            };
            let keys = keys.into_iter().take(names.len());
            let outputs = &node.bindings().outputs;
            keys.map(|key| outputs.get(key).cloned())
                .collect::<Vec<_>>()
        });
        // The code is what the user came for.
        let shows_rows = matches!(kind, Kind::Script(_));
        let mut preview = Preview::new(window, cx);
        preview.script = matches!(&kind, Kind::Script(script) if script.is_javascript());
        let source = cx.focus_handle().tab_stop(true);
        let result = names.iter().enumerate().map(|(at, name)| {
            let table = saved.as_ref().and_then(|tables| tables.get(at)?.clone());
            let label = kind.result_label(at, locale);
            let field = ValueField::result(table, name, label, kind.file_table_stage(), cx);
            if matches!(kind, Kind::Compose(_)) {
                field.input.update(cx, |input, _| {
                    input.set_result_name(crate::style::Family::Text)
                });
            }
            field
        });
        let sources = match (kind.one_table(), self.picker.as_ref()) {
            (Some(_), Some(picker)) => self.readable_tables(picker),
            _ => Vec::new(),
        };
        let mut form = TableForm {
            canvas_before: self.scroll.offset(),
            sources,
            source,
            wanted: None,
            place,
            result: result.collect(),
            kind,
            results,
            open: None,
            problem: None,
            scroll: ScrollHandle::new(),
            preview,
            shows_rows,
            grew: std::cell::Cell::default(),
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            before: leaving::Before::default(),
        };
        form.before = leaving::Before::of(&form, cx);
        // The first thing that has to be chosen.
        let first = match &form.kind {
            Kind::Join(join) => join.first_focus(),
            Kind::Shape(shape) if saved.is_none() => shape.opening_focus(cx),
            Kind::Script(script) => Some(script.editor_focus(cx)),
            _ => form.kind.wrong_part(0, cx),
        };
        let first = first.or_else(|| form.stops(cx).into_iter().nth(2));
        if let Some(first) = first {
            window.focus(&first, cx);
        }
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        picker.error = None;
        picker.table_form = Some(form);
        // A new step shows its own place.
        if !picker.adds() {
            self.show_chosen_step(window, cx);
        }
        self.refresh_preview(cx);
        cx.notify();
    }

    /// Escape and Tab close an open list first. The settings stay.
    pub(super) fn dismiss_table_form_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
        let Some((form, place)) = form.and_then(|form| {
            let place = form.open.take()?;
            Some((form, place))
        }) else {
            return false;
        };
        if let Some(field) = form.field_focus(place) {
            window.focus(&field, cx);
        }
        cx.notify();
        true
    }

    /// The columns that the form was made for are not there any more.
    fn table_form_refused(&mut self, locale: Locale, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.as_mut() {
            picker.error = Some(locale.label(STALE));
            if let Some(form) = picker.table_form.as_mut() {
                form.problem = Some(Problem::form(STALE, locale));
            }
        }
        cx.notify();
    }

    pub(super) fn table_form(&self) -> Option<&TableForm> {
        self.picker.as_ref()?.table_form.as_ref()
    }

    /// Whether the open form still speaks of this draft, this place and these
    /// columns.
    fn table_form_current(&self, window: &Window, cx: &App) -> bool {
        let Some((picker, form)) = self
            .picker
            .as_ref()
            .and_then(|picker| Some((picker, picker.table_form.as_ref()?)))
        else {
            return false;
        };
        window.is_window_active()
            && !self.file_busy
            && self.in_memory.is_none()
            && !form.is_composing(cx)
            && self.form_is_drawn(picker, window)
            && picker.target.slot == form.place.slot
            && self.table_selection_current()
            && form.place.pin.matches(self)
            && form.place.known.as_ref().is_none_or(|(_, lease)| {
                self.tabular_metadata.as_ref().is_some_and(|attached| {
                    attached.pin.matches(self)
                        && Rc::ptr_eq(&attached.lease, lease)
                        && self.document.editable().is_some_and(|draft| {
                            let draft = draft.workflow_draft();
                            let session = &self.document_session;
                            let one = form.kind.one_table();
                            let one = one.is_none_or(|table| table.holds(attached, draft, session));
                            let two = form.join();
                            one && two.is_none_or(|join| join.holds(attached, draft, session))
                        })
                })
            })
    }

    /// One change by the user. What was wrong before may be right now.
    pub(super) fn table_form_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.problem = None;
            form.before.edited = true;
            self.refresh_preview(cx);
            cx.notify();
        }
    }

    /// Another name for the result, or what Studio found in a file. The user asked
    /// for no rows with it, so those that were stopped do not start again.
    pub(super) fn table_form_settled(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.before.edited |= form.before.result_changed(&form.result, cx);
            form.problem = None;
            if !matches!(form.preview.state, preview::State::Stopped(_)) {
                self.refresh_preview(cx);
            }
            cx.notify();
        }
    }

    fn change_table_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TableForm, &mut Window, &mut Context<Self>),
    ) {
        self.update_table_form(window, cx, true, change);
    }

    fn update_table_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        setting: bool,
        change: impl FnOnce(&mut TableForm, &mut Window, &mut Context<Self>),
    ) {
        if !self.table_form_current(window, cx) {
            return;
        }
        let Some(mut form) = self.picker.as_mut().and_then(|p| p.table_form.take()) else {
            return;
        };
        let problem = form.problem.take();
        let before = form.open;
        change(&mut form, window, cx);
        form.before.edited |= setting;
        // Opening a list changes no setting.
        let same = form.open != before && form.open.is_some();
        if same {
            form.problem = problem;
        }
        if let Some(picker) = self.picker.as_mut() {
            picker.table_form = Some(form);
        }
        self.read_wanted_tables(cx);
        self.read_wanted_table(cx);
        if !same {
            self.refresh_preview(cx);
        }
        cx.notify();
    }

    pub(super) fn retire_table_form(&mut self, form: &TableForm) {
        if let Some(attached) = &mut self.tabular_metadata
            && let Some((_, lease)) = &form.place.known
            && Rc::ptr_eq(&attached.lease, lease)
        {
            if let Some(table) = form.kind.one_table() {
                table.retire(attached);
            }
            if let Some(join) = form.join() {
                join.retire(attached);
            }
        }
    }

    /// Put the step into the workflow as one edit, or say what is missing.
    fn apply_table_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.table_form() else {
            return;
        };
        let locale = form.place.locale;
        let destination = self.picker.as_ref().and_then(|p| p.leaving.pending.clone());
        let result = if self.table_form_current(window, cx) {
            if form.preview.duplicate.is_some() {
                if let Some(join) = form.join() {
                    window.focus(&join.add_focus, cx);
                    form.reveal_focus(window, cx);
                }
                if destination.is_some() {
                    self.table_form_apply_notice(
                        Msg::Source(
                            "Fix the repeated key before applying.",
                            "Sửa khóa bị trùng trước khi áp dụng.",
                        ),
                        cx,
                    );
                }
                return;
            }
            if form.join().is_some_and(Join::awaiting_column_omissions) {
                self.table_form_apply_notice(
                    Msg::Source(
                        "Choose which columns to compare first.",
                        "Chọn các cột cần so sánh trước.",
                    ),
                    cx,
                );
                return;
            }
            if let Some(stop) = form.join().and_then(Join::unaccepted_columns) {
                if form.preview.compare_left_out().is_some() {
                    window.focus(stop, cx);
                    form.reveal_focus(window, cx);
                }
                if destination.is_some() {
                    self.table_form_apply_notice(
                        Msg::Source(
                            "Choose which columns to compare first.",
                            "Chọn các cột cần so sánh trước.",
                        ),
                        cx,
                    );
                }
                return;
            }
            match form.kind {
                Kind::Read(_) => self.edit_with_read_form(window, cx),
                Kind::Compose(_) => self.edit_with_compose_form(window, cx),
                Kind::Formula(_) => self.edit_with_formula_form(window, cx),
                Kind::Script(_) => self.edit_with_script_form(window, cx),
                Kind::If(_) => self.edit_with_condition_form(window, cx),
                Kind::Rows(_) => self.edit_with_row_loop_form(window, cx),
                _ => self.edit_with_table_form(window, cx),
            }
        } else if form.is_composing(cx) {
            if destination.is_some() {
                self.table_form_apply_notice(
                    Msg::Source("Finish typing before applying.", "Nhập xong rồi áp dụng."),
                    cx,
                );
            }
            return;
        } else {
            Err(Problem::form(STALE, locale))
        };
        if let Err(problem) = result {
            self.show_form_problem(problem, window, cx);
        } else if let Some(destination) = destination {
            self.finish_form_leave(destination, window, cx);
        }
    }

    fn table_form_apply_notice(&mut self, words: Msg, cx: &mut Context<Self>) {
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.problem = Some(Problem::form(words, form.place.locale));
            cx.notify();
        }
    }

    /// Say it, and give the keyboard to what has to change.
    fn show_form_problem(&mut self, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        form.shows_rows = problem.at == Spot::Code;
        let stop = match problem.at {
            Spot::Form => None,
            Spot::Item(at) => form.kind.wrong_part(at, cx),
            Spot::Columns => form.join().map(Join::columns_focus),
            Spot::CompareSource(side) => form.join().and_then(|join| join.source_focus(side)),
            Spot::CompareName(at) => form
                .join_mut()
                .and_then(|join| join.comparison.as_mut()?.name_focus(at, cx)),
            Spot::Result(at) => form.result[at].stops(cx).next(),
            Spot::Code => form.script().map(|script| script.editor_focus(cx)),
        };
        if let Some(stop) = stop {
            window.focus(&stop, cx);
            form.reveal_focus(window, cx);
        }
        form.problem = Some(problem);
        cx.notify();
    }

    /// The tables for the results, and those to declare because they are new.
    fn table_form_results(
        &self,
        form: &TableForm,
        cx: &App,
    ) -> Result<(Vec<Id>, Vec<Variable>), Problem> {
        let locale = form.place.locale;
        let draft = self
            .document
            .editable()
            .ok_or_else(|| Problem::form(STALE, locale))?;
        let mut tables = Vec::with_capacity(form.result.len());
        let mut declare: Vec<Variable> = Vec::new();
        for (at, field) in form.result.iter().enumerate() {
            let wrong = |words: Msg| Problem {
                at: Spot::Result(at),
                words: locale.label(words),
            };
            if let Some(id) = &field.variable {
                if tables.contains(id) {
                    return Err(wrong(SAME_RESULT));
                }
                tables.push(id.clone());
                continue;
            }
            let name = field.input.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return Err(wrong(NAME_RESULT));
            }
            let folded = name.to_lowercase();
            let mut before = declare.iter();
            if name_is_taken(draft, &name) || before.any(|t| t.name.to_lowercase() == folded) {
                return Err(wrong(NAME_TAKEN));
            }
            let table = new_result(draft, at, name, form.kind.gives_a());
            tables.push(table.id.clone());
            declare.push(table);
        }
        Ok((tables, declare))
    }

    /// The step with these settings, checked against the columns of its tables.
    /// Nothing changes until it is applied.
    fn stage_table_form(
        &self,
        form: &TableForm,
        tables: &[Id],
        declare: Vec<Variable>,
        config: Config,
    ) -> Result<(TypedTableTarget, Staged), Problem> {
        let locale = form.place.locale;
        let picker = self.picker.as_ref();
        let (Some(draft), Some(picker)) = (self.document.editable(), picker) else {
            return Err(Problem::form(STALE, locale));
        };
        let prefix = form.kind.action().rsplit('.').next().unwrap_or("step");
        // The rows of a loop are looked at before it, never in its place.
        let saved = picker.saved_table.clone();
        let saved = saved.filter(|_| !matches!(form.kind, Kind::Rows(_)));
        let target = saved.map_or_else(
            || TypedTableTarget::Insert {
                slot: form.place.slot.clone(),
                node_id: draft.fresh_authored_id(prefix, draft.document().revision()),
            },
            TypedTableTarget::Saved,
        );
        if let Config::Read(inputs) = config {
            let (action, table) = read::read_action(inputs, tables, declare)
                .ok_or_else(|| Problem::form(STALE, locale))?;
            return Ok((target, Staged::Read(action, table)));
        }
        let Some(attached) = self.tabular_metadata.as_ref() else {
            return Err(Problem::form(STALE, locale));
        };
        let known = &attached.attachment;
        let workflow = draft.workflow_draft();
        let session = &self.document_session;
        let staged = match (&form.kind, config, tables) {
            (kind, Config::Table(config), [table]) => {
                let request = TypedTableStage {
                    target: target.clone(),
                    destination: table.clone(),
                    declare,
                    config,
                };
                let of = kind
                    .one_table()
                    .ok_or_else(|| Problem::form(STALE, locale))?;
                known
                    .stage_typed_table(workflow, session, &of.visit, &of.lease, request)
                    .map(Staged::Table)
                    .map_err(|issue| kind.refused(issue, locale))?
            }
            (Kind::Join(join), Config::Join(config), [table, alone]) => {
                let request = TypedJoinStage {
                    target: target.clone(),
                    destinations: [table.clone(), alone.clone()],
                    declare,
                    join: config,
                };
                let (visit, lease) = join
                    .authority()
                    .ok_or_else(|| Problem::form(STALE, locale))?;
                known
                    .stage_typed_join(workflow, session, visit, lease, request)
                    .map(Staged::Join)
                    .map_err(|issue| join.refused(issue, locale))?
            }
            (Kind::Join(join), Config::Compare(config), [table]) => {
                let compare = join
                    .comparison
                    .as_ref()
                    .ok_or_else(|| Problem::form(STALE, locale))?;
                let (visit, lease) = join
                    .authority()
                    .ok_or_else(|| Problem::form(STALE, locale))?;
                let request = CompareStage {
                    target: target.clone(),
                    destination: table.clone(),
                    declare,
                    compare: config,
                };
                known
                    .stage_compare(workflow, session, visit, lease, request)
                    .map(Staged::Compare)
                    .map_err(|issue| compare.refused(join, issue, locale))?
            }
            _ => return Err(Problem::form(STALE, locale)),
        };
        Ok((target, staged))
    }

    /// The workflow with this edit in it. Nothing changes.
    fn table_form_wire(&self, form: &TableForm, staged: &Staged) -> Option<StagedWire> {
        let known = &self.tabular_metadata.as_ref()?.attachment;
        let draft = self.document.editable()?.workflow_draft();
        let session = &self.document_session;
        match (&form.kind, staged) {
            (kind, Staged::Table(staged)) => {
                let of = kind.one_table()?;
                known
                    .typed_table_wire(draft, session, &of.visit, &of.lease, staged)
                    .ok()
            }
            (Kind::Join(join), Staged::Join(staged)) => {
                let (visit, lease) = join.authority()?;
                known
                    .typed_join_wire(draft, session, visit, lease, staged)
                    .ok()
            }
            (Kind::Join(join), Staged::Compare(staged)) => {
                let (visit, lease) = join.authority()?;
                known
                    .compare_wire(draft, session, visit, lease, staged)
                    .ok()
            }
            _ => None,
        }
    }

    fn edit_with_table_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let config = form.kind.config(locale, cx)?;
        let (tables, declare) = self.table_form_results(form, cx)?;
        let (target, staged) = self.stage_table_form(form, &tables, declare, config)?;
        let node_id = match &target {
            TypedTableTarget::Insert { node_id, .. } => Some(node_id.clone()),
            TypedTableTarget::Saved(_) => None,
        };
        let anchor = node_id
            .is_some()
            .then(|| self.capture_insert_edit_point(&picker.target, window))
            .flatten();
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        let known = &mut self.tabular_metadata.as_mut().ok_or_else(stale)?.attachment;
        let workflow = draft.workflow_draft_mut();
        let session = &self.document_session;
        match (&form.kind, staged) {
            (kind, Staged::Table(staged)) => {
                let of = kind.one_table().ok_or_else(stale)?;
                known
                    .apply_typed_table(workflow, session, &of.visit, &of.lease, &target, staged)
                    .map_err(|issue| kind.refused(issue, locale))?;
            }
            (Kind::Join(join), Staged::Join(staged)) => {
                let (visit, lease) = join.authority().ok_or_else(stale)?;
                known
                    .apply_typed_join(workflow, session, visit, lease, &target, staged)
                    .map_err(|issue| join.refused(issue, locale))?;
            }
            (Kind::Join(join), Staged::Compare(staged)) => {
                let compare = join.comparison.as_ref().ok_or_else(stale)?;
                let (visit, lease) = join.authority().ok_or_else(stale)?;
                known
                    .apply_compare(workflow, session, visit, lease, &target, staged)
                    .map_err(|issue| compare.refused(join, issue, locale))?;
            }
            _ => return Err(stale()),
        }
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

    /// The step of the form in its own words, for the first line of the form.
    pub(super) fn table_form_heading(&self, picker: &Picker, form: &TableForm) -> (String, String) {
        let locale = form.place.locale;
        let name = locale.label(form.kind.name());
        let saved = picker.saved_table.as_ref().and_then(|target| {
            let draft = self.document.editable()?;
            let title = draft.localized_title(draft.node(&target.node_id)?, locale);
            let step = Self::step_number(draft, &target.node_id)?;
            let place = match locale {
                _ if title != name => format!("{} {step}, {name}", locale.label(STEP)),
                _ => format!("{} {step}", locale.label(STEP)),
            };
            Some((title.to_owned(), place))
        });
        saved.unwrap_or_else(|| (name.to_owned(), self.picker_place(&picker.target, locale)))
    }
}
