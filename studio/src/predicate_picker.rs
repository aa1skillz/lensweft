//! Native authoring-only Picker for the two installed-issuer predicate operations.
//! This path neither publishes a schema nor interprets a row or executes a rule.
use super::*;
use crate::catalog::{Group, fold_search};
use gpui::Subscription;
use lensweft_editor::{
    InsertionSlot, Scalar, Scope,
    workflow::{
        column_identity::{
            ColumnRef,
            authoring_provider::{
                MetadataError, NativePredicateOperation, PredicateApplyIssue,
                PredicateConsumerVisit, PredicateSavedStage, PredicateSchemaLease, PredicateStage,
                PredicateTargets, StagedPredicate, StagedSavedPredicate, TableMetadata,
            },
            definable_table,
        },
        predicate::{
            PredicateAdvice, PredicateColumnClause, PredicateOperator, filter_authoring_fields,
            validate_authoring_fields,
        },
    },
};

#[path = "predicate_picker/view.rs"]
mod view;

/// The steps that this list offers, in the order it shows them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Offered {
    Filter,
    Sort,
    Group,
    MapColumns,
    ChooseColumns,
    RenameColumns,
    AddColumn,
    Compare,
    Join,
    Validate,
}

pub(super) const NATIVE_OFFER_COUNT: usize = 10;
const OFFERED: [Offered; NATIVE_OFFER_COUNT] = [
    Offered::Filter,
    Offered::Sort,
    Offered::Group,
    Offered::MapColumns,
    Offered::ChooseColumns,
    Offered::RenameColumns,
    Offered::AddColumn,
    Offered::Compare,
    Offered::Join,
    Offered::Validate,
];
use tabular_authoring::saved::{RESELECT, STALE, all_offered, column_label};
use variables::DEFINE_COLUMNS;
const INCOMPLETE: Msg = Msg::Source(
    "Add at least one rule and choose each result table.",
    "Thêm ít nhất một quy tắc và chọn từng bảng kết quả.",
);
const UNADDED: Msg = Msg::Source(
    "Add the text as a rule before staging.",
    "Thêm văn bản thành quy tắc trước khi duyệt.",
);
const EMPTY_CONTAINS: Msg = Msg::Source(
    "Enter text for a Contains rule.",
    "Nhập văn bản cho quy tắc Chứa.",
);
const REFUSED: Msg = Msg::Source(
    "The action could not be added with these rules and destinations. No change was saved.",
    "Không thể thêm thao tác với các quy tắc và đích này. Không lưu thay đổi.",
);
const COMPARE_NEEDS_TABLES: Msg = Msg::Source(
    "Add two tables first. Use Read CSV or Read Excel file.",
    "Thêm hai bảng trước. Dùng Đọc CSV hoặc Đọc tệp Excel.",
);
pub(super) const OUTPUT_COLUMNS_ROUTE: Msg = Msg::Source(
    "Manage data → Output tables → Define columns",
    "Quản lý dữ liệu → Bảng đầu ra → Định nghĩa cột",
);
// Exact lower also checks structural/escaped bytes during Stage.
const MAX_RULE_TEXT_BYTES: usize = 4096;
const MAX_RULES: usize = 32;

impl Offered {
    // These captions are for the gated native surface, not a catalog enrollment.
    fn title(self) -> Msg {
        match self {
            Self::Filter => Msg::Source("Filter rows", "Lọc hàng"),
            Self::Sort => Msg::Source("Sort rows", "Sắp xếp hàng"),
            Self::Group => Msg::Source("Group rows", "Nhóm hàng"),
            Self::MapColumns => Msg::Source("Change columns", "Đổi các cột"),
            Self::ChooseColumns => Msg::Source("Choose columns", "Chọn cột"),
            Self::RenameColumns => Msg::Source("Rename columns", "Đổi tên cột"),
            Self::AddColumn => Msg::Source("Add a column", "Thêm cột"),
            Self::Compare => Msg::Source("Compare tables", "So sánh bảng"),
            Self::Join => Msg::Source("Join tables", "Nối bảng"),
            Self::Validate => Msg::Source("Validate rows", "Kiểm tra hàng"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Filter => "data.filter",
            Self::Sort => "data.sort",
            Self::Group => "data.group",
            Self::MapColumns | Self::ChooseColumns | Self::RenameColumns | Self::AddColumn => {
                "data.map_columns"
            }
            Self::Join | Self::Compare => "data.join",
            Self::Validate => "data.validate",
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::Filter => "picker-filter-authorized",
            Self::Sort => "picker-sort-authorized",
            Self::Group => "picker-group-authorized",
            Self::MapColumns => "picker-map-columns-authorized",
            Self::ChooseColumns => "picker-choose-columns-authorized",
            Self::RenameColumns => "picker-rename-columns-authorized",
            Self::AddColumn => "picker-add-column-authorized",
            Self::Compare => "picker-compare-authorized",
            Self::Join => "picker-join-authorized",
            Self::Validate => "picker-validate-authorized",
        }
    }

    /// Whether the step says itself how it reads a cell. Its form reads whole
    /// numbers as well, and it can make the table for its result.
    fn is_typed(self) -> bool {
        self != Self::Validate
    }

    fn has_readable_column(self, schema: &TableMetadata) -> bool {
        schema.columns().iter().any(|column| {
            let spec = column.spec();
            spec.available
                && !spec.nullable
                && (spec.kind == Scalar::Text || (self.is_typed() && spec.kind == Scalar::Integer))
        })
    }

    /// Whether the search is for this step: its name, its ID or a word that the
    /// catalog knows it by.
    fn found_by(self, query: &str, locale: Locale) -> bool {
        if matches!(
            self,
            Self::ChooseColumns | Self::RenameColumns | Self::AddColumn
        ) {
            let query = fold_search(query);
            return !query.is_empty()
                && fold_search(locale.label(self.title())).starts_with(&query);
        }
        if self == Self::Compare {
            let version = lensweft_catalog::COMPARE_VERSION;
            return crate::catalog::registered_entry(self.id(), version).is_some_and(|entry| {
                query.split_once('@').map_or_else(
                    || entry.matches(&fold_search(query)),
                    |(id, typed)| {
                        typed.parse() == Ok(version) && id.eq_ignore_ascii_case(self.id())
                    },
                )
            });
        }
        if let Some((id, version)) = query.split_once('@') {
            // Versioned IDs are an exact lookup even for actions offered
            // outside the general Studio Catalog. Never fall back by title.
            return version == "1" && id.eq_ignore_ascii_case(self.id());
        }
        let query = fold_search(query);
        let known = lensweft_catalog::lookup(self.id());
        let names = known
            .iter()
            .flat_map(|entry| [entry.title.en, entry.title.vi]);
        let aliases = known.iter().flat_map(|entry| entry.aliases.iter().copied());
        let mut words = names.chain(aliases).map(fold_search);
        query.is_empty()
            || fold_search(locale.label(self.title())).contains(query.as_str())
            || self.id().contains(query.as_str())
            || words.any(|word| word.starts_with(query.as_str()))
    }
}

fn operation_index(operation: NativePredicateOperation) -> usize {
    usize::from(operation == NativePredicateOperation::Validate)
}

pub(super) struct Offer {
    pub(super) pin: DraftPin,
    pub(super) slot: InsertionSlot,
    pub(super) lease: Rc<()>,
    pub(super) table: Id,
    step: Offered,
    picker: FocusHandle,
    search: FocusHandle,
    query: String,
    group: Option<Group>,
    pub(super) locale: Locale,
}

impl Offer {
    fn same_paint(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.lease, &other.lease)
            && self.pin.revision == other.pin.revision
            && self.slot == other.slot
            && self.table == other.table
            && self.step == other.step
            && self.picker == other.picker
            && self.search == other.search
            && self.query == other.query
            && self.group == other.group
            && self.locale == other.locale
    }
}

pub(super) struct ColumnsOffer {
    pin: DraftPin,
    lease: Option<Rc<()>>,
    table: Id,
    slot: InsertionSlot,
    search: FocusHandle,
    query: String,
    group: Option<Group>,
    locale: Locale,
    issue: OutputColumnsIssue,
    selected: Option<Id>,
}

impl ColumnsOffer {
    fn same_paint(&self, other: &Self) -> bool {
        self.pin.revision == other.pin.revision
            && self.pin.orientation == other.pin.orientation
            && Rc::ptr_eq(&self.pin.session, &other.pin.session)
            && match (&self.lease, &other.lease) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.table == other.table
            && self.slot == other.slot
            && self.search == other.search
            && self.query == other.query
            && self.group == other.group
            && self.locale == other.locale
            && self.issue == other.issue
            && self.selected == other.selected
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputColumnsIssue {
    Undefined,
    SortKey,
}

enum OutputColumnsRepair<'a> {
    One(&'a Id, OutputColumnsIssue),
    Several { includes_defined: bool },
}

#[derive(Clone, Copy)]
enum Adjust {
    Column,
    Operator,
    AddRule,
    RemoveRule,
    Destination,
    Errors,
}

#[derive(Clone, Copy)]
enum DestinationStep {
    Next,
    Previous,
    First,
    Last,
}

struct RuleDraft {
    column: ColumnRef,
    caption: String,
    operator: PredicateOperator,
    text: String,
    remove_focus: FocusHandle,
}

enum Staged {
    Insert { receipt: StagedPredicate, node: Id },
    Saved(StagedSavedPredicate),
}

pub(super) struct PredicatePicker {
    offer: Rc<Offer>,
    operation: NativePredicateOperation,
    visit: PredicateConsumerVisit,
    lease: PredicateSchemaLease,
    token: Rc<()>,
    paint: u64,
    source_caption: String,
    columns: Vec<(ColumnRef, String)>,
    column: usize,
    operator: PredicateOperator,
    text: Entity<TextInput>,
    observed_text: String,
    rule_drafts: Vec<RuleDraft>,
    destinations: [Vec<(Id, String)>; 2],
    destination: [Option<usize>; 2],
    staged: Option<Staged>,
    focus: [FocusHandle; 6],
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl PredicatePicker {
    #[cfg(test)]
    pub(super) fn draft_choices_for_test(&self) -> ([Option<usize>; 2], usize) {
        (self.destination, self.rule_drafts.len())
    }

    /// What the step would hold, to tell whether the form changed.
    pub(super) fn answers(&self, cx: &App) -> Vec<String> {
        let rules = self.rule_drafts.iter().map(|rule| {
            let column = self.columns.iter().position(|(one, _)| *one == rule.column);
            format!("{column:?} {:?} {}", rule.operator, rule.text)
        });
        let typed = self.text.read(cx).value().to_owned();
        let places = format!("{:?}", self.destination);
        rules.chain([typed, places]).collect()
    }

    pub(super) fn focus_controls(&self, cx: &App) -> Vec<FocusHandle> {
        self.focus[..2]
            .iter()
            .cloned()
            .chain(std::iter::once(self.text.focus_handle(cx)))
            .chain(
                self.focus[2..5 + operation_index(self.operation)]
                    .iter()
                    .cloned(),
            )
            .chain(
                self.rule_drafts
                    .iter()
                    .map(|rule| rule.remove_focus.clone()),
            )
            .collect()
    }

    pub(super) fn reveal_focus(&self, w: &Window, cx: &App) {
        if let Some(index) = self
            .focus_controls(cx)
            .iter()
            .position(|focus| focus.is_focused(w))
        {
            let fields = 6 + operation_index(self.operation);
            // The source precedes the fields and the rule count precedes the
            // rule controls. Reveal the actual painted row, never its neighbor.
            self.scroll
                .scroll_to_item(index + 1 + usize::from(index >= fields));
        }
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        self.text.read(cx).is_composing()
    }

    fn enabled(&self, what: Adjust, cx: &App) -> bool {
        !self.is_composing(cx)
            && match what {
                Adjust::Column => self.columns.len() > 1,
                Adjust::AddRule => self.rule_drafts.len() < MAX_RULES,
                Adjust::RemoveRule => !self.rule_drafts.is_empty(),
                Adjust::Errors => self.operation == NativePredicateOperation::Validate,
                _ => true,
            }
    }

    fn target(&self, i: usize) -> Option<&Id> {
        self.destination[i].map(|index| &self.destinations[i][index].0)
    }

    fn step_destination(&self, i: usize, step: DestinationStep) -> Option<usize> {
        let choices = &self.destinations[i];
        let eligible = |index: &usize| Some(&choices[*index].0) != self.target(1 - i);
        // Both directions can release a chosen output before swapping.
        match step {
            DestinationStep::Next => {
                let start = self.destination[i].map_or(0, |index| index + 1);
                (start..choices.len()).find(eligible)
            }
            DestinationStep::Previous => (0..self.destination[i].unwrap_or(choices.len()))
                .rev()
                .find(eligible),
            DestinationStep::First => (0..choices.len()).find(eligible),
            DestinationStep::Last => (0..choices.len()).rev().find(eligible),
        }
    }
}

fn eligible_destinations(
    draft: &Draft,
    source: &Id,
    operation: NativePredicateOperation,
) -> Option<[Vec<(Id, String)>; 2]> {
    let fields = match operation {
        NativePredicateOperation::Filter => [Some(filter_authoring_fields()?[2]), None],
        NativePredicateOperation::Validate => {
            let [_, _, valid, errors] = validate_authoring_fields()?;
            [Some(valid), Some(errors)]
        }
    };
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let eligible = fields.map(|field| {
        draft
            .document()
            .destinations()
            .filter(|var| {
                &var.id != source && field.is_some_and(|f| var.validate_reference(f).is_ok())
            })
            .map(|var| (var.id.clone(), file_form::variable_label(var, &names)))
            .collect::<Vec<_>>()
    });
    match operation {
        NativePredicateOperation::Filter => (!eligible[0].is_empty()).then_some(eligible),
        NativePredicateOperation::Validate => eligible[0]
            .iter()
            .any(|(valid, _)| eligible[1].iter().any(|(errors, _)| errors != valid))
            .then_some(eligible),
    }
}

/// The tables that can take the result of a step that reads `sources`, which a
/// step that reads a file has none of.
pub(super) fn result_tables(draft: &Draft, sources: &[Id]) -> Vec<(Id, String)> {
    let Some([_, _, field]) = filter_authoring_fields() else {
        return Vec::new();
    };
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let tables = draft.document().destinations().filter(|variable| {
        !sources.contains(&variable.id) && variable.validate_reference(field).is_ok()
    });
    let label = |variable: &lensweft_editor::Variable| file_form::variable_label(variable, &names);
    tables.map(|one| (one.id.clone(), label(one))).collect()
}

pub(super) fn source_caption(draft: &Draft, source: &Id) -> Option<String> {
    let variables = draft.document().variables();
    let mut matching = variables.iter().filter(|variable| &variable.id == source);
    let variable = matching.next()?;
    (matching.next().is_none() && variable.ty == Scalar::DataTable)
        .then(|| file_form::variable_label(variable, &file_form::name_counts(variables)))
}

fn error_advice(error: PredicateApplyIssue) -> Msg {
    match error {
        PredicateApplyIssue::Authority(_) | PredicateApplyIssue::TargetChanged => STALE,
        PredicateApplyIssue::Binding(feedback) => match feedback.advice {
            PredicateAdvice::EnterContainsText => EMPTY_CONTAINS,
            PredicateAdvice::PredicateTooLarge => Msg::Source(
                "These rules exceed the authoring size limit. Shorten the text or remove a rule.",
                "Các quy tắc vượt giới hạn soạn thảo. Hãy rút ngắn văn bản hoặc bỏ một quy tắc.",
            ),
            PredicateAdvice::CheckColumnPin | PredicateAdvice::SourceUnavailable => STALE,
            _ => REFUSED,
        },
        _ => REFUSED,
    }
}

impl Studio {
    pub(super) fn predicate_search_available(&self, picker: &Picker, cx: &App) -> bool {
        picker.searching()
            && picker.action_preview.is_none()
            && !picker.family_menu_open
            && !picker.is_composing(cx)
            && !self.file_busy
            && self.settings.is_none()
            && self.palette.is_none()
            && self.property.is_none()
            && self.typed_json_edit.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && picker.filter.group.is_none_or(|group| group == Group::Data)
    }

    fn predicate_offer(&self, step: Offered, picker: &Picker, cx: &App) -> Option<Rc<Offer>> {
        if !self.predicate_search_available(picker, cx) {
            return None;
        }
        let locale = picker.filter.locale;
        let query = picker.value(cx);
        let query_key = query.trim();
        if picker.saved_table.is_none() && !step.found_by(query_key, locale) {
            return None;
        }
        let draft = self.document.editable()?;
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self))?;
        // Present an offer only for a table with live authored columns. This
        // read does not issue proof and cannot use a same-caption sibling.
        if step == Offered::Compare {
            let tables = self.comparison_tables(picker);
            let [_, (left, _)] = tables.first_chunk()?;
            return self.table_offer(step, left.clone(), picker, cx);
        }
        if step == Offered::Join {
            let tables = picker.join_tables(draft, attached, &self.document_session);
            let [left, _] = tables.first_chunk()?;
            return self.table_offer(step, left.clone(), picker, cx);
        }
        let source = picker.table_source(draft, attached, &self.document_session)?;
        let schema = attached
            .attachment
            .describe_schema(draft.document(), &self.document_session, source)
            .ok()?;
        if !step.has_readable_column(schema) {
            return None;
        }
        if !step.is_typed() {
            eligible_destinations(draft, source, NativePredicateOperation::Validate)?;
        }
        self.table_offer(step, source.clone(), picker, cx)
    }

    fn output_columns_repair<'a>(
        &'a self,
        picker: &Picker,
        cx: &App,
    ) -> Option<OutputColumnsRepair<'a>> {
        if picker.saved_table.is_some()
            || self.open_file_request.is_some()
            || !self.predicate_search_available(picker, cx)
        {
            return None;
        }
        let locale = picker.filter.locale;
        let value = picker.value(cx);
        let query = value.trim();
        if fold_search(query).is_empty() || !OFFERED.iter().any(|step| step.found_by(query, locale))
        {
            return None;
        }
        let for_sort = Offered::Sort.found_by(query, locale);
        let draft = self.document.editable()?;
        let document = draft.document();
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self));
        if !for_sort
            && (OFFERED
                .iter()
                .any(|&step| self.predicate_offer(step, picker, cx).is_some())
                || (attached.is_some() && self.readable_tables(picker).len() >= 2))
        {
            return None;
        }
        let prior = draft.editor().prior_tables(&picker.target.slot).ok()?;
        let mut repairs = prior.into_iter().filter_map(|id| {
            if !document
                .variables()
                .iter()
                .any(|variable| &variable.id == id && variable.scope == Scope::Output)
                || !definable_table(document, id)
            {
                return None;
            }
            let schema = attached.map_or(Err(MetadataError::SchemaUnavailable), |a| {
                a.attachment
                    .describe_schema(document, &self.document_session, id)
            });
            let issue = match schema {
                Err(MetadataError::SchemaUnavailable) => OutputColumnsIssue::Undefined,
                Ok(schema) if for_sort && !Offered::Sort.has_readable_column(schema) => {
                    OutputColumnsIssue::SortKey
                }
                _ => return None,
            };
            Some((id, issue))
        });
        let (first, issue) = repairs.next()?;
        Some(if let Some((_, second)) = repairs.next() {
            OutputColumnsRepair::Several {
                includes_defined: issue == OutputColumnsIssue::SortKey
                    || second == OutputColumnsIssue::SortKey
                    || repairs.any(|(_, issue)| issue == OutputColumnsIssue::SortKey),
            }
        } else {
            OutputColumnsRepair::One(first, issue)
        })
    }

    pub(super) fn sort_source_ready(&self, table: &Id) -> bool {
        self.tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self))
            .zip(self.document.editable())
            .and_then(|(a, draft)| {
                a.attachment
                    .describe_schema(draft.document(), &self.document_session, table)
                    .ok()
            })
            .is_some_and(|schema| Offered::Sort.has_readable_column(schema))
    }

    fn columns_offer(
        &self,
        picker: &Picker,
        table: &Id,
        issue: OutputColumnsIssue,
        cx: &App,
    ) -> Option<ColumnsOffer> {
        Some(ColumnsOffer {
            pin: DraftPin::current(self)?,
            lease: self
                .tabular_metadata
                .as_ref()
                .map(|attached| attached.lease.clone()),
            table: table.clone(),
            slot: picker.target.slot.clone(),
            search: picker.phase.focus_handle(cx),
            query: picker.value(cx).to_string(),
            group: picker.filter.group,
            locale: picker.filter.locale,
            issue,
            selected: picker.table_choice.clone(),
        })
    }

    fn predicate_columns_needed(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let locale = picker.filter.locale;
        let mut cache = picker.columns_offer_epoch.borrow_mut();
        let (words, current, sort_key) = match self.output_columns_repair(picker, cx) {
            Some(OutputColumnsRepair::One(table, issue)) => {
                let name = source_caption(self.document.editable()?, table)?;
                let words = match (issue, locale) {
                    (OutputColumnsIssue::Undefined, Locale::En) => {
                        format!("No columns defined for “{name}”.")
                    }
                    (OutputColumnsIssue::Undefined, Locale::Vi) => {
                        format!("Chưa định nghĩa cột cho “{name}”.")
                    }
                    (OutputColumnsIssue::SortKey, Locale::En) => {
                        format!(
                            "Sort rows needs a Text or Integer column in “{name}” with Allow null off."
                        )
                    }
                    (OutputColumnsIssue::SortKey, Locale::Vi) => {
                        format!(
                            "Sắp xếp hàng cần cột Text hoặc Integer trong “{name}” đã tắt Cho phép null."
                        )
                    }
                };
                (
                    words,
                    self.columns_offer(picker, table, issue, cx),
                    issue == OutputColumnsIssue::SortKey,
                )
            }
            Some(OutputColumnsRepair::Several { includes_defined }) => {
                let route = locale.label(OUTPUT_COLUMNS_ROUTE);
                let need = locale.label(if includes_defined {
                    Msg::Source(
                        "Several tables need sortable columns.",
                        "Nhiều bảng cần cột có thể sắp xếp.",
                    )
                } else {
                    Msg::Source(
                        "Several tables need columns.",
                        "Nhiều bảng cần định nghĩa cột.",
                    )
                });
                let words = match locale {
                    Locale::En => {
                        format!("{need} Choose a table in Data → {route}.")
                    }
                    Locale::Vi => {
                        format!("{need} Chọn bảng trong Dữ liệu → {route}.")
                    }
                };
                (words, None, includes_defined)
            }
            None => {
                *cache = None;
                return None;
            }
        };
        if cache
            .as_deref()
            .zip(current.as_ref())
            .is_none_or(|(painted, current)| !painted.same_paint(current))
        {
            *cache = current.map(Rc::new);
        }
        let action = cache.as_ref().map(|offer| {
            let click = Rc::clone(offer);
            let key = Rc::clone(offer);
            let label = locale.label(DEFINE_COLUMNS);
            let control = button(theme, ("picker-define-columns", Rc::as_ptr(offer) as usize))
                .debug_selector(|| "picker-define-columns".into())
                .track_focus(&picker.columns_offer_focus)
                .key_context("ActivateChoice")
                .aria_label(label)
                .aria_description(words.clone())
                .child(label)
                .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, c| {
                    if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }))
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                    if s.picker
                        .as_ref()
                        .is_some_and(|p| p.columns_offer_focus.is_focused(w))
                    {
                        s.begin_picker_columns(&key, w, c);
                    }
                }))
                .on_click(cx.listener(move |s, _, w, c| s.begin_picker_columns(&click, w, c)));
            div()
                .flex()
                .px_1()
                .pb_1()
                .child(crate::ui::dialog::secondary(theme, control))
        });
        let title = locale.label(if sort_key {
            Msg::Source("Sortable column needed", "Cần cột có thể sắp xếp")
        } else {
            Msg::Source("Columns needed", "Cần định nghĩa cột")
        });
        Some(
            div()
                .id("picker-columns-repair")
                .px_1()
                .pb_1()
                .child(
                    div()
                        .id("picker-columns-needed")
                        .debug_selector(|| "picker-columns-needed".into())
                        .role(Role::Status)
                        .aria_label(format!("{title}. {words}"))
                        .px_1()
                        .py_1()
                        .whitespace_normal()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .id("picker-columns-detail")
                                .min_w_0()
                                .text_color(rgb(theme.muted))
                                .when(action.is_some(), |detail| {
                                    detail
                                        .line_clamp(if sort_key { 3 } else { 2 })
                                        .tooltip(commands::tip(theme, &words))
                                })
                                .child(words),
                        ),
                )
                .children(action),
        )
    }

    pub(super) fn begin_picker_columns(
        &mut self,
        offer: &Rc<ColumnsOffer>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        if !w.is_window_active()
            || !offer.pin.matches(self)
            || !offer.search.is_rendered(w)
            || !picker.columns_offer_focus.is_rendered(w)
            || picker
                .columns_offer_epoch
                .borrow()
                .as_ref()
                .is_none_or(|paint| !Rc::ptr_eq(paint, offer))
            || !matches!(self.output_columns_repair(picker, cx), Some(OutputColumnsRepair::One(id, issue)) if id == &offer.table && issue == offer.issue)
            || self
                .columns_offer(picker, &offer.table, offer.issue, cx)
                .is_none_or(|current| !offer.same_paint(&current))
        {
            return;
        }
        let for_sort = Offered::Sort.found_by(offer.query.trim(), offer.locale);
        let current_sort_source = for_sort
            .then(|| self.predicate_offer(Offered::Sort, picker, cx))
            .flatten()
            .map(|current| current.table.clone());
        self.open_picker_columns(
            &offer.table,
            &offer.pin,
            for_sort,
            current_sort_source,
            w,
            cx,
        );
    }

    fn table_offer(
        &self,
        step: Offered,
        table: Id,
        picker: &Picker,
        cx: &App,
    ) -> Option<Rc<Offer>> {
        Some(Rc::new(Offer {
            pin: DraftPin::current(self)?,
            slot: picker.target.slot.clone(),
            lease: self.tabular_metadata.as_ref()?.lease.clone(),
            table,
            step,
            picker: picker.cancel.clone(),
            search: picker.phase.focus_handle(cx),
            query: picker.value(cx).to_string(),
            group: picker.filter.group,
            locale: picker.filter.locale,
        }))
    }

    /// The place and the draft that a form for a saved Join speaks of.
    pub(super) fn join_offer_for(&self, left: Id, picker: &Picker, cx: &App) -> Option<Rc<Offer>> {
        self.table_offer(Offered::Join, left, picker, cx)
    }

    /// The two closest compatible tables, keeping workflow order in the form.
    pub(super) fn begin_compare(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_ref().filter(|picker| picker.searching()) else {
            return;
        };
        let tables = self.comparison_tables(picker);
        let Some([(right, _), (left, _)]) = tables.first_chunk() else {
            if let Some(picker) = self.picker.as_mut() {
                picker.error = Some(picker.filter.locale.label(Msg::Source(
                    "Compare tables needs two tables with known columns. Check the files or define their columns in Data.",
                    "Cần hai bảng đã biết cột để so sánh. Hãy kiểm tra tệp hoặc khai báo cột trong Dữ liệu.",
                )));
                cx.notify();
            }
            return;
        };
        let Some(offer) = self.table_offer(Offered::Compare, left.clone(), picker, cx) else {
            return;
        };
        self.open_compare_form(&offer, [left.clone(), right.clone()], tables, w, cx);
    }

    pub(super) fn comparison_tables(&self, picker: &Picker) -> Vec<(Id, String)> {
        let Some((draft, attached)) = self.document.editable().zip(self.tabular_metadata.as_ref())
        else {
            return Vec::new();
        };
        self.readable_tables(picker)
            .into_iter()
            .filter(|(id, _)| {
                attached
                    .attachment
                    .describe_schema(draft.document(), &self.document_session, id)
                    .is_ok_and(|schema| Offered::Compare.has_readable_column(schema))
            })
            .collect()
    }

    fn compare_unavailable_advice(&self, picker: &Picker) -> String {
        let locale = picker.filter.locale;
        if let Some(draft) = self.document.editable()
            && let Ok(prior) = draft.editor().prior_tables(&picker.target.slot)
        {
            let issue = prior
                .iter()
                .find_map(|table| self.file_columns_issue(draft, table, locale));
            if let Some(issue) = issue {
                let fix = locale.label(Msg::Source(
                    "Fix the columns before comparing.",
                    "Sửa các cột trước khi so sánh.",
                ));
                return format!("{fix} {issue}");
            }
            if prior.len() >= 2 {
                let available = self.comparison_tables(picker);
                let table = prior
                    .iter()
                    .find(|&&table| available.iter().all(|(id, _)| id != table));
                if let Some(table) = table.and_then(|id| source_caption(draft, id)) {
                    let table = run_results::excerpt(&table, false);
                    return match locale {
                        Locale::En => format!(
                            "The columns in “{table}” are still unknown. Choose its file again or define its columns in Data."
                        ),
                        Locale::Vi => format!(
                            "Chưa biết các cột trong bảng “{table}”. Hãy chọn lại tệp hoặc khai báo cột trong Dữ liệu."
                        ),
                    };
                }
                return locale.label(Msg::Source(
                    "Compare tables needs two tables with known columns. Choose their files again or define their columns in Data.",
                    "Cần hai bảng đã biết cột để so sánh. Hãy chọn lại tệp hoặc khai báo cột trong Dữ liệu.",
                )).into();
            }
        }
        locale.label(COMPARE_NEEDS_TABLES).into()
    }

    /// A search result that explains what to fix, with no offer or activation.
    fn unavailable_compare_row(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &App,
    ) -> Option<Stateful<Div>> {
        let step = Offered::Compare;
        let locale = picker.filter.locale;
        let value = picker.value(cx);
        let query = value.trim();
        if query.is_empty()
            || picker.saved_table.is_some()
            || !self.predicate_search_available(picker, cx)
            || !step.found_by(query, locale)
        {
            return None;
        }
        let title = locale.label(step.title());
        let status = locale.label(Msg::Source("Not ready", "Chưa dùng được"));
        let advice = self.compare_unavailable_advice(picker);
        let entry = crate::catalog::registered_entry(step.id(), lensweft_catalog::COMPARE_VERSION);
        let heading = picker_list::offer_row_with_tile(
            div().id("picker-compare-title").flex().items_center(),
            step.id(),
            title,
            entry,
            theme,
        );
        Some(
            div()
                .id("picker-compare-unavailable")
                .debug_selector(|| "picker-compare-unavailable".into())
                .role(Role::Note)
                .aria_label(format!("{title} · {status}. {advice}"))
                .flex()
                .flex_col()
                .flex_none()
                .rounded(px(metrics::CARD_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .child(heading.child(div().px_2().text_color(rgb(theme.muted)).child(status)))
                .child(
                    div()
                        .px_2()
                        .pb_2()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .whitespace_normal()
                        .child(advice),
                ),
        )
    }

    /// The table that was read first gives the rows, the closest one matches.
    fn begin_join(&mut self, offer: &Rc<Offer>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(((picker, draft), attached)) = self
            .picker
            .as_ref()
            .zip(self.document.editable())
            .zip(self.tabular_metadata.as_ref())
        else {
            return;
        };
        let tables = picker.join_tables(draft, attached, &self.document_session);
        let Some([left, right]) = tables.first_chunk().cloned() else {
            return;
        };
        let named = tables.into_iter().filter_map(|id| {
            let name = source_caption(draft, &id)?;
            Some((id, name))
        });
        let named = named.collect();
        self.open_join_form(offer, [left, right], named, w, cx);
    }

    pub(super) fn native_predicate_offer_buttons(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let mut buttons: Vec<_> = OFFERED
            .into_iter()
            .enumerate()
            .filter_map(|(index, step)| {
                let offer = {
                    let mut cache = picker.predicate_offer_epoch.borrow_mut();
                    let current = self.predicate_offer(step, picker, cx);
                    if cache[index]
                        .as_ref()
                        .zip(current.as_ref())
                        .is_none_or(|(previous, current)| !previous.same_paint(current))
                    {
                        cache[index] = current;
                    }
                    cache[index].clone()
                };
                let Some(offer) = offer else {
                    return (step == Offered::Compare)
                        .then(|| self.unavailable_compare_row(picker, theme, cx))
                        .flatten();
                };
                let key = offer.clone();
                let selector = step.selector();
                let label = offer.locale.label(step.title());
                // The visit epoch, not a query string or display caption,
                // owns the painted element that can deliver this click.
                let paint = (selector, Rc::as_ptr(&offer) as usize);
                Some(
                    button(theme, paint)
                        .debug_selector(move || selector.into())
                        .track_focus(&picker.predicate_offer_focus[index])
                        .key_context("ActivateChoice")
                        .aria_label(label)
                        .aria_description(offer.locale.label(match step {
                            Offered::Group => Msg::Source(
                                "One row for each value, with counts and totals. The workflow changes when you apply.",
                                "Một hàng cho mỗi giá trị, kèm số đếm và tổng. Quy trình chỉ đổi khi bạn áp dụng.",
                            ),
                            Offered::MapColumns | Offered::ChooseColumns | Offered::RenameColumns | Offered::AddColumn => Msg::Source(
                                "Add calculated columns, put texts together, rename or leave out columns. The workflow changes when you apply.",
                                "Thêm cột tính, ghép chữ, đổi tên hoặc bỏ cột. Quy trình chỉ đổi khi bạn áp dụng.",
                            ),
                            Offered::Compare => Msg::Source(
                                "Find changed values and rows that appear in only one table.",
                                "Tìm giá trị thay đổi và các hàng chỉ có trong một bảng.",
                            ),
                            Offered::Join => Msg::Source(
                                "Add the columns of a second table where the rows match. The workflow changes when you apply.",
                                "Thêm cột của bảng thứ hai ở những hàng khớp. Quy trình chỉ đổi khi bạn áp dụng.",
                            ),
                            Offered::Sort => Msg::Source(
                                "Put the rows of this table in order. The workflow changes when you apply.",
                                "Sắp xếp các hàng của bảng này. Quy trình chỉ đổi khi bạn áp dụng.",
                            ),
                            _ => Msg::Source(
                                "Set rules for the columns of this table.",
                                "Đặt quy tắc cho các cột của bảng này.",
                            ),
                        }))
                        .map(|row| {
                            let compare = (step == Offered::Compare).then(|| {
                                crate::catalog::registered_entry(step.id(), lensweft_catalog::COMPARE_VERSION)
                            }).flatten();
                            picker_list::offer_row_with_tile(row, step.id(), label, compare, theme)
                        })
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.begin_native_predicate(&offer, w, c);
                        }))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.begin_native_predicate(&key, w, c);
                        })),
                )
            })
            .collect();
        buttons.extend(self.predicate_columns_needed(picker, theme, cx));
        buttons
    }

    pub(super) fn pick_searched_compare(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self
            .picker
            .as_ref()
            .filter(|picker| !picker.value(cx).trim().is_empty())
        else {
            return;
        };
        let Some(at) = OFFERED.iter().position(|step| *step == Offered::Compare) else {
            return;
        };
        let offer = picker.predicate_offer_epoch.borrow()[at].clone();
        if let Some(offer) = offer {
            self.begin_native_predicate(&offer, w, cx);
        }
    }

    fn begin_native_predicate(
        &mut self,
        offer: &Rc<Offer>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let mut steps = OFFERED.iter();
        let Some(index) = steps.position(|step| *step == offer.step) else {
            return;
        };
        if !w.is_window_active()
            || !offer.pin.matches(self)
            || !picker.predicate_offer_focus[index].is_rendered(w)
            || !offer.search.is_rendered(w)
            || picker.predicate_offer_epoch.borrow()[index]
                .as_ref()
                .is_none_or(|paint| !Rc::ptr_eq(paint, offer))
            || self
                .predicate_offer(offer.step, picker, cx)
                .is_none_or(|current| !offer.same_paint(&current))
        {
            return;
        }
        match offer.step {
            Offered::Filter => self.open_filter_form(offer, None, w, cx),
            Offered::Sort => self.open_sort_form(offer, None, w, cx),
            Offered::Group => self.open_group_form(offer, None, w, cx),
            Offered::MapColumns | Offered::ChooseColumns => {
                self.open_shape_form(offer, None, table_form::ShapeOpening::Choose, w, cx)
            }
            Offered::RenameColumns => {
                self.open_shape_form(offer, None, table_form::ShapeOpening::Rename, w, cx)
            }
            Offered::AddColumn => {
                self.open_shape_form(offer, None, table_form::ShapeOpening::Add, w, cx)
            }
            Offered::Compare => self.begin_compare(w, cx),
            Offered::Join => self.begin_join(offer, w, cx),
            Offered::Validate => self.start_predicate_form(offer, w, cx),
        }
    }

    pub(super) fn reopen_predicate(
        &mut self,
        id: &str,
        node: &lensweft_editor::CatalogAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = match id {
            "data.filter" => Offered::Filter,
            "data.sort" => Offered::Sort,
            "data.group" => Offered::Group,
            "data.map_columns" => Offered::MapColumns,
            _ => Offered::Validate,
        };
        let Some(offer) = self.predicate_offer(step, self.picker.as_ref().unwrap(), cx) else {
            return;
        };
        match step {
            Offered::Filter => return self.open_filter_form(&offer, Some(node), w, cx),
            Offered::Sort => return self.open_sort_form(&offer, Some(node), w, cx),
            Offered::Group => return self.open_group_form(&offer, Some(node), w, cx),
            Offered::MapColumns => {
                return self.open_shape_form(
                    &offer,
                    Some(node),
                    table_form::ShapeOpening::Choose,
                    w,
                    cx,
                );
            }
            Offered::Compare
            | Offered::Join
            | Offered::Validate
            | Offered::ChooseColumns
            | Offered::RenameColumns
            | Offered::AddColumn => {}
        }
        let (input, outputs) = ("schema", ["valid", "errors"]);
        let Some(lensweft_editor::Input::Json(literal)) = node.bindings().inputs.get(input) else {
            return;
        };
        let Some(rules) =
            lensweft_editor::workflow::predicate::saved_predicate_rules(literal, &offer.table)
        else {
            return;
        };
        self.start_predicate_form(&offer, w, cx);
        let (columns, ambiguous) =
            self.present_columns(rules.iter().map(|(column, _, _)| column.clone()).collect());
        let picker = self.picker.as_mut().unwrap();
        let Some(state) = picker.predicate.as_mut() else {
            return;
        };
        for (i, output) in outputs.iter().enumerate() {
            state.destination[i] = state.destinations[i]
                .iter()
                .position(|(id, _)| Some(id) == node.bindings().outputs.get(*output));
        }
        if !all_offered(&state.columns, &columns) {
            picker.error = Some(offer.locale.label(RESELECT));
        }
        for ((_, operator, text), column) in rules.into_iter().zip(columns) {
            let caption = column_label(&state.columns, &ambiguous, &column, offer.locale);
            state.rule_drafts.push(RuleDraft {
                column,
                caption,
                operator,
                text,
                remove_focus: cx.focus_handle().tab_stop(true),
            });
        }
    }

    fn start_predicate_form(&mut self, offer: &Rc<Offer>, w: &mut Window, cx: &mut Context<Self>) {
        let operation = NativePredicateOperation::Validate;
        let draft = self.document.editable().unwrap();
        let Some(source_caption) = source_caption(draft, &offer.table) else {
            return;
        };
        let Some(destinations) = eligible_destinations(draft, &offer.table, operation) else {
            return;
        };
        let attached = self.tabular_metadata.as_mut().unwrap();
        let prepared = (|| {
            let draft = draft.workflow_draft();
            let session = &self.document_session;
            let visit = attached
                .attachment
                .begin_predicate_visit(draft, session, operation, &offer.table)
                .ok()?;
            let lease = attached
                .attachment
                .predicate_lease(draft, session, &visit)
                .ok()?;
            let columns = {
                let proof = attached
                    .attachment
                    .predicate_schema(draft, session, &visit, &lease)
                    .ok()?;
                tabular_authoring::text_choices(&proof, offer.locale)?
            };
            (!columns.is_empty()).then_some((visit, lease, columns))
        })();
        let Some((visit, lease, columns)) = prepared else {
            self.picker.as_mut().unwrap().error = Some(offer.locale.label(STALE));
            cx.notify();
            return;
        };
        let theme = self.theme();
        let label = offer.locale.label(Msg::Source(
            "Single-line rule text",
            "Văn bản quy tắc một dòng",
        ));
        let text = cx.new(|c| TextInput::single_line(theme, "", label, c));
        let watch = cx.observe(&text, |s, text, c| {
            let input = text.read(c);
            let value = input.value().to_owned();
            let composing = input.is_composing();
            if let Some(picker) = s.picker.as_mut()
                && let Some(state) = picker.predicate.as_mut()
                && state.text == text
                && (state.observed_text != value || (composing && state.staged.is_some()))
            {
                state.observed_text = value;
                state.staged = None;
                state.paint = state.paint.wrapping_add(1);
                picker.error = None;
                c.notify();
            }
        });
        let state = PredicatePicker {
            offer: offer.clone(),
            operation,
            visit,
            lease,
            token: Rc::new(()),
            paint: 0,
            source_caption,
            columns,
            column: 0,
            operator: PredicateOperator::Eq,
            text,
            observed_text: String::new(),
            rule_drafts: Vec::new(),
            destinations,
            destination: [None, None],
            staged: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: ScrollHandle::new(),
            _watch: watch,
        };
        w.focus(&state.focus[0], cx);
        let picker = self.picker.as_mut().unwrap();
        picker.predicate_offer_epoch.take();
        picker.error = None;
        picker.predicate = Some(state);
        cx.notify();
    }

    fn native_predicate_current(&self, state: &PredicatePicker, w: &Window, cx: &App) -> bool {
        w.is_window_active()
            && !self.file_busy
            && self.settings.is_none()
            && self.palette.is_none()
            && self.property.is_none()
            && self.typed_json_edit.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.in_memory.is_none()
            && !state.is_composing(cx)
            && self.picker.as_ref().is_some_and(|p| {
                p.action_preview.is_none()
                    && !p.family_menu_open
                    && !p.is_composing(cx)
                    && p.cancel == state.offer.picker
                    && self.form_is_drawn(p, w)
                    && p.target.slot == state.offer.slot
                    && p.phase.focus_handle(cx) == state.offer.search
                    && p.value(cx) == state.offer.query
                    && p.filter.group == state.offer.group
                    && p.filter.locale == state.offer.locale
            })
            && self.table_selection_current()
            && state.offer.pin.matches(self)
            && self.tabular_metadata.as_ref().is_some_and(|attached| {
                attached.pin.matches(self)
                    && Rc::ptr_eq(&attached.lease, &state.offer.lease)
                    && self.document.editable().is_some_and(|d| {
                        self.picker
                            .as_ref()
                            .and_then(|p| p.table_source(d, attached, &self.document_session))
                            == Some(&state.offer.table)
                            && attached
                                .attachment
                                .predicate_schema(
                                    d.workflow_draft(),
                                    &self.document_session,
                                    &state.visit,
                                    &state.lease,
                                )
                                .is_ok()
                    })
            })
    }

    pub(super) fn retire_native_predicate(&mut self, state: &PredicatePicker) {
        if let Some(attached) = &mut self.tabular_metadata
            && Rc::ptr_eq(&attached.lease, &state.offer.lease)
        {
            attached.attachment.revoke_predicate_visit(&state.visit);
        }
    }

    fn adjust_native_predicate(
        &mut self,
        (what, step): (Adjust, Option<DestinationStep>),
        token: &Rc<()>,
        paint: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.picker.as_ref().and_then(|p| p.predicate.as_ref()) else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !state.enabled(what, cx)
            || !state.focus[what as usize].is_rendered(w)
            || (step.is_some() && !state.focus[what as usize].is_focused(w))
            || !self.native_predicate_current(state, w, cx)
        {
            return;
        }
        let picker = self.picker.as_mut().unwrap();
        let state = picker.predicate.as_mut().unwrap();
        match what {
            Adjust::Column => state.column = (state.column + 1) % state.columns.len(),
            Adjust::Operator => {
                state.operator = match state.operator {
                    PredicateOperator::Eq => PredicateOperator::Ne,
                    PredicateOperator::Ne => PredicateOperator::StartsWith,
                    PredicateOperator::StartsWith => PredicateOperator::Contains,
                    PredicateOperator::Contains => PredicateOperator::Eq,
                };
            }
            Adjust::AddRule => {
                let text = state.text.read(cx).value();
                let prior: usize = state.rule_drafts.iter().map(|rule| rule.text.len()).sum();
                if text.len() > MAX_RULE_TEXT_BYTES - prior {
                    picker.error = Some(state.offer.locale.label(Msg::Source(
                        "Rule text exceeds the authoring size limit.",
                        "Văn bản quy tắc vượt giới hạn soạn thảo.",
                    )));
                    cx.notify();
                    return;
                }
                if state.operator == PredicateOperator::Contains && text.is_empty() {
                    picker.error = Some(state.offer.locale.label(EMPTY_CONTAINS));
                    cx.notify();
                    return;
                }
                let text = text.to_owned();
                let (column, caption) = &state.columns[state.column];
                state.rule_drafts.push(RuleDraft {
                    column: column.clone(),
                    caption: caption.clone(),
                    operator: state.operator,
                    text: text.clone(),
                    remove_focus: cx.focus_handle().tab_stop(true),
                });
                state
                    .text
                    .update(cx, |input, c| input.clear_if_current(&text, w, c));
                state.observed_text.clear();
                w.focus(&state.text.focus_handle(cx), cx);
            }
            Adjust::RemoveRule => {
                state.rule_drafts.pop();
            }
            Adjust::Destination | Adjust::Errors => {
                let i = usize::from(matches!(what, Adjust::Errors));
                let next = state.step_destination(i, step.unwrap_or(DestinationStep::Next));
                if next == state.destination[i] {
                    return;
                }
                state.destination[i] = next;
            }
        }
        state.paint = state.paint.wrapping_add(1);
        state.staged = None;
        picker.error = None;
        state.reveal_focus(w, cx);
        cx.notify();
    }

    fn remove_native_predicate_rule(
        &mut self,
        index: usize,
        from: &FocusHandle,
        token: &Rc<()>,
        paint: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.picker.as_ref().and_then(|p| p.predicate.as_ref()) else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !from.is_rendered(w)
            || !state
                .rule_drafts
                .get(index)
                .is_some_and(|rule| &rule.remove_focus == from)
            || !self.native_predicate_current(state, w, cx)
        {
            return;
        }
        let picker = self.picker.as_mut().unwrap();
        let state = picker.predicate.as_mut().unwrap();
        state.rule_drafts.remove(index);
        state.paint = state.paint.wrapping_add(1);
        state.staged = None;
        picker.error = None;
        let focus = state
            .rule_drafts
            .get(index)
            .or_else(|| state.rule_drafts.last())
            .map_or_else(
                || state.text.focus_handle(cx),
                |rule| rule.remove_focus.clone(),
            );
        w.focus(&focus, cx);
        state.reveal_focus(w, cx);
        cx.notify();
    }

    fn stage_native_predicate(&self, state: &PredicatePicker) -> Result<Staged, Msg> {
        if !all_offered(
            &state.columns,
            state.rule_drafts.iter().map(|rule| &rule.column),
        ) {
            return Err(RESELECT);
        }
        let draft = self.document.editable().ok_or(STALE)?;
        let attachment = &self.tabular_metadata.as_ref().ok_or(STALE)?.attachment;
        let prefix = match state.operation {
            NativePredicateOperation::Filter => "filter",
            NativePredicateOperation::Validate => "validate_rows",
        };
        let node = draft.fresh_authored_id(prefix, draft.document().revision());
        let targets = match state.operation {
            NativePredicateOperation::Filter => PredicateTargets::Filter {
                fields: filter_authoring_fields().ok_or(REFUSED)?,
                destination: state.target(0).ok_or(INCOMPLETE)?,
            },
            NativePredicateOperation::Validate => PredicateTargets::Validate {
                fields: validate_authoring_fields().ok_or(REFUSED)?,
                destinations: [
                    state.target(0).ok_or(INCOMPLETE)?,
                    state.target(1).ok_or(INCOMPLETE)?,
                ],
            },
        };
        let clauses = state
            .rule_drafts
            .iter()
            .map(|rule| PredicateColumnClause {
                column: &rule.column,
                operator: rule.operator,
                text: &rule.text,
            })
            .collect::<Vec<_>>();
        if let Some(target) = self.picker.as_ref().and_then(|p| p.saved_table.as_ref()) {
            return attachment
                .stage_saved_predicate_controls(
                    draft.workflow_draft(),
                    &self.document_session,
                    &state.visit,
                    &state.lease,
                    PredicateSavedStage {
                        target: target.clone(),
                        targets,
                        clauses: &clauses,
                    },
                )
                .map(Staged::Saved)
                .map_err(error_advice);
        }
        let receipt = attachment
            .stage_predicate(
                draft.workflow_draft(),
                &self.document_session,
                &state.visit,
                &state.lease,
                PredicateStage {
                    slot: state.offer.slot.clone(),
                    node_id: node.clone(),
                    targets,
                    clauses: &clauses,
                },
            )
            .map_err(error_advice)?;
        Ok(Staged::Insert { receipt, node })
    }

    fn submit_native_predicate(
        &mut self,
        token: &Rc<()>,
        paint: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Some(state) = &picker.predicate else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !picker.submit.is_rendered(w)
            || state.is_composing(cx)
        {
            return;
        }
        let locale = picker.filter.locale;
        let result = if !self.native_predicate_current(state, w, cx) {
            Err(STALE)
        } else if !state.text.read(cx).value().is_empty() {
            Err(UNADDED)
        } else if state.rule_drafts.is_empty() {
            Err(INCOMPLETE)
        } else if state.staged.is_some() {
            let target = picker.saved_table.clone();
            let anchor = if target.is_none() {
                self.capture_insert_edit_point(&picker.target, w)
            } else {
                None
            };
            let state = self.picker.as_mut().unwrap().predicate.as_mut().unwrap();
            let staged = state.staged.take().unwrap();
            // Staged receipts are one-shot. A refused Add never leaves a
            // reusable painted Add and cannot alter the current transaction.
            state.paint = state.paint.wrapping_add(1);
            let draft = self.document.editable_mut().unwrap();
            let attached = self.tabular_metadata.as_mut().unwrap();
            let result = match (target.as_ref(), staged) {
                (None, Staged::Insert { receipt, node }) => attached
                    .attachment
                    .apply_predicate(
                        draft.workflow_draft_mut(),
                        &self.document_session,
                        &state.visit,
                        &state.lease,
                        &state.offer.slot,
                        receipt,
                    )
                    .map(|()| draft.selected = Some(node)),
                (Some(target), Staged::Saved(receipt)) => {
                    attached.attachment.apply_saved_predicate_controls(
                        draft.workflow_draft_mut(),
                        &self.document_session,
                        &state.visit,
                        &state.lease,
                        target,
                        receipt,
                    )
                }
                _ => Err(PredicateApplyIssue::TargetChanged),
            };
            match result {
                Ok(()) => {
                    self.set_heard(crate::model::STEP_ADDED);
                    self.table_published();
                    self.close_picker(w, cx);
                    if let Some(anchor) = anchor {
                        self.finish_insert_edit_point(anchor, w, cx);
                    }
                    return;
                }
                Err(error) => Err(error_advice(error)),
            }
        } else {
            self.stage_native_predicate(state).map(|staged| {
                let state = self.picker.as_mut().unwrap().predicate.as_mut().unwrap();
                state.paint = state.paint.wrapping_add(1);
                state.staged = Some(staged);
                // A fresh activation must follow Stage. Keyboard repeat can
                // neither add a second rule nor commit the new focused visit.
                w.focus(&state.focus[0], cx);
                state.reveal_focus(w, cx);
            })
        };
        self.picker.as_mut().unwrap().error = result.err().map(|message| locale.label(message));
        cx.notify();
    }

    pub(super) fn native_predicate_submit_button(
        &self,
        picker: &Picker,
        state: &PredicatePicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let token = state.token.clone();
        let key = token.clone();
        let paint = state.paint;
        let title = picker.filter.locale.label(if state.staged.is_some() {
            if picker.saved_table.is_some() {
                Msg::Apply
            } else {
                Msg::AddAction
            }
        } else {
            Msg::Source("Stage rules", "Duyệt quy tắc")
        });
        button(
            theme,
            format!("native-predicate-submit-{:p}-{paint}", Rc::as_ptr(&token)),
        )
        .debug_selector(|| "native-predicate-submit".into())
        .track_focus(&picker.submit)
        .key_context("ActivateChoice")
        .aria_label(title)
        .px_2()
        .child(title)
        .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, c| {
            if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                w.prevent_default();
                c.stop_propagation();
            }
        }))
        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
            s.submit_native_predicate(&key, paint, w, c);
        }))
        .on_click(cx.listener(move |s, _, w, c| {
            s.submit_native_predicate(&token, paint, w, c);
        }))
    }
}
