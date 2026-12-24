//! The form of a step that works on a table: a heading, the settings, and the
//! buttons. It opens for a new step and for one that is there, and the workflow
//! changes once, when Apply is pressed. Filter is the first step in it.
use super::*;
use crate::catalog::Msg;
use gpui::Subscription;
use lensweft_editor::{
    CatalogAction, Scalar, Variable,
    workflow::{
        column_identity::{
            ColumnRef,
            authoring_provider::{
                StagedTypedTable, TypedTableApplyIssue, TypedTableLease, TypedTableStage,
                TypedTableTarget, TypedTableVisit,
            },
        },
        predicate::PredicateOperator,
        typed_table::{
            CellCompare, MAX_TYPED_RULES, MatchingRows, RuleMatch, RuleOperator, RuleValue,
            TypedCondition, TypedRule, TypedTableConfig, TypedTableError, TypedTableIssue,
            saved_typed_table,
        },
    },
};
use predicate_picker::Offer;
use tabular_authoring::saved::{STALE, column_label};

#[path = "table_form/presses.rs"]
#[cfg(test)]
pub(super) mod presses;
#[path = "table_form/preview.rs"]
mod preview;
#[path = "table_form/rules.rs"]
mod rules;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "table_form/tests.rs"]
mod tests;
#[path = "table_form/view.rs"]
mod view;
use preview::Preview;
use rules::{Column, RuleRow, ValueField, readings};
pub(super) use rules::{Part, operator_words};

const FILTER: &str = "data.filter";
const CHOOSE_COLUMN: Msg = Msg::Source("Choose a column", "Chọn cột");
const STEP: Msg = Msg::Source("Step", "Bước");
const NAME_RESULT: Msg = Msg::Source("Give the result a name.", "Hãy đặt tên cho kết quả.");
const NAME_TAKEN: Msg = Msg::Source(
    "Something in this workflow has this name. Use another one.",
    "Quy trình này đã có tên đó. Hãy dùng tên khác.",
);
const RESULT_GONE: Msg = Msg::Source(
    "The table for the result is gone. Choose another one.",
    "Bảng nhận kết quả không còn. Hãy chọn bảng khác.",
);

/// The one list that is open in the form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Open {
    /// The part of the rule with this key.
    Rule(usize, Part),
    Result,
}

/// What keeps Apply from working, and the rule it is about.
struct Problem {
    rule: Option<usize>,
    /// It is about the name for the result.
    result: bool,
    words: &'static str,
}

pub(super) struct TableForm {
    offer: Rc<Offer>,
    visit: TypedTableVisit,
    lease: TypedTableLease,
    source: String,
    columns: Vec<Column>,
    rule_match: RuleMatch,
    rows: MatchingRows,
    rules: Vec<RuleRow>,
    next_key: usize,
    /// The tables that can take the result in place of a new one.
    results: Vec<(Id, String)>,
    result: ValueField,
    open: Option<Open>,
    problem: Option<Problem>,
    /// All, Any, Add a rule, Keep, Remove.
    focus: [FocusHandle; 5],
    scroll: ScrollHandle,
    preview: Preview,
    /// In a small window: the rows are shown in place of the settings.
    shows_rows: bool,
    tabs: [FocusHandle; 2],
}

impl TableForm {
    pub(super) fn menu_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let values = self.rules.iter().flat_map(|rule| &rule.values);
        let mut values = values.chain([&self.result]);
        values.any(|value| value.input.read(cx).is_composing())
    }

    /// Everything that takes the keyboard, from the top to the end.
    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let [all, any, add, keep, remove] = self.focus.clone();
        let tabs = self.tabs.iter().cloned();
        tabs.chain([all, any])
            .chain(self.rules.iter().flat_map(|rule| rule.stops(cx)))
            .chain([add, keep, remove])
            .chain(self.result.stops(cx))
            .chain(self.preview.stops(cx))
            .collect()
    }

    fn rule_mut(&mut self, key: usize) -> Option<&mut RuleRow> {
        self.rules.iter_mut().find(|rule| rule.key == key)
    }

    fn add_rule(&mut self, locale: Locale, cx: &mut Context<Studio>) -> FocusHandle {
        let rule = RuleRow::new(self.next_key, locale, cx);
        let first = rule.focus[0].clone();
        self.next_key += 1;
        self.rules.push(rule);
        first
    }

    /// What the form says now, or the first place that is not finished.
    fn config(&self, locale: Locale, cx: &App) -> Result<TypedTableConfig, Problem> {
        let mut rules = Vec::with_capacity(self.rules.len());
        for (at, row) in self.rules.iter().enumerate() {
            let wrong = |words: Msg| Problem {
                rule: Some(at),
                result: false,
                words: locale.label(words),
            };
            let offered = |column: &ColumnRef| {
                let mut columns = self.columns.iter();
                columns.any(|offered| offered.reference.same_column(column))
            };
            let rule = row.rule(cx).ok_or_else(|| wrong(CHOOSE_COLUMN))?;
            if !offered(&rule.column) {
                return Err(wrong(CHOOSE_COLUMN));
            }
            rules.push(rule);
        }
        Ok(TypedTableConfig::Filter(TypedCondition {
            rule_match: self.rule_match,
            rows: self.rows,
            rules,
        }))
    }
}

/// Every value of a rule of version 1 is a text that is compared as it is.
fn first_version(rules: Vec<(ColumnRef, PredicateOperator, String)>) -> TypedCondition {
    let rules = rules.into_iter().map(|(column, operator, text)| TypedRule {
        column,
        compare: CellCompare::Text { ignore_case: false },
        operator: match operator {
            PredicateOperator::Eq => RuleOperator::Is,
            PredicateOperator::Ne => RuleOperator::IsNot,
            PredicateOperator::StartsWith => RuleOperator::StartsWith,
            PredicateOperator::Contains => RuleOperator::Contains,
        },
        values: vec![RuleValue::Literal(text)],
    });
    TypedCondition {
        rule_match: RuleMatch::All,
        rows: MatchingRows::Keep,
        rules: rules.collect(),
    }
}

fn saved_condition(node: &CatalogAction, table: &Id) -> Option<TypedCondition> {
    if let Some(TypedTableConfig::Filter(condition)) = saved_typed_table(node) {
        return Some(condition);
    }
    let Some(lensweft_editor::Input::Json(literal)) = node.bindings().inputs.get("condition")
    else {
        return None;
    };
    lensweft_editor::workflow::predicate::saved_predicate_rules(literal, table).map(first_version)
}

/// What the program found, in words that say what to do.
fn config_problem(error: TypedTableError, rules: &[RuleRow], locale: Locale) -> Problem {
    use TypedTableIssue as E;

    let compare = error
        .at
        .and_then(|at| rules.get(at))
        .map(|rule| rule.compare);
    let words = match error.issue {
        E::Value => match compare {
            Some(CellCompare::Number(_)) => Msg::Source(
                "Type a number, like 1234.5 or as the column writes it.",
                "Nhập một số, như 1234.5 hoặc như cột viết.",
            ),
            Some(CellCompare::Date(_)) => Msg::Source(
                "Type a day, like 2026-12-31 or as the column writes it.",
                "Nhập một ngày, như 2026-12-31 hoặc như cột viết.",
            ),
            _ => Msg::Source("Type the text to look for.", "Nhập văn bản cần tìm."),
        },
        E::ValueCount => Msg::Source("Type at least one value.", "Nhập ít nhất một giá trị."),
        E::Range => Msg::Source(
            "The first value is larger than the last one.",
            "Giá trị đầu lớn hơn giá trị cuối.",
        ),
        E::Variable => Msg::Source(
            "This variable is gone or holds something else. Choose another one.",
            "Biến này không còn hoặc chứa kiểu khác. Hãy chọn biến khác.",
        ),
        E::Column(_) | E::MixedSnapshot | E::Operator => Msg::Source(
            "This column cannot be read like that. Choose the column again.",
            "Không đọc được cột theo cách này. Hãy chọn lại cột.",
        ),
        E::Count => Msg::Source("Add at least one rule.", "Thêm ít nhất một quy tắc."),
        E::TooLarge => Msg::Source(
            "These rules are too long to save. Take out some values.",
            "Các quy tắc quá dài để lưu. Hãy bớt giá trị.",
        ),
        E::Destination => RESULT_GONE,
        _ => STALE,
    };
    Problem {
        rule: error.at,
        result: error.issue == E::Destination,
        words: locale.label(words),
    }
}

fn name_is_taken(draft: &Draft, name: &str) -> bool {
    let name = name.to_lowercase();
    let mut variables = draft.document().variables().iter();
    variables.any(|variable| variable.name.trim().to_lowercase() == name)
}

/// A name that nothing in the workflow has yet.
fn new_table_name(draft: &Draft, locale: Locale) -> String {
    let base = locale.label(Msg::Source("Filtered rows", "Hàng đã lọc"));
    let numbered = (2..).map(|n| format!("{base} {n}"));
    std::iter::once(base.to_owned())
        .chain(numbered)
        .find(|name| !name_is_taken(draft, name))
        .unwrap_or_default()
}

impl Studio {
    /// Open the form for a step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(super) fn open_table_form(
        &mut self,
        offer: &Rc<Offer>,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = offer.locale;
        let table = &offer.table;
        let condition = saved.and_then(|node| saved_condition(node, table));
        if saved.is_some() && condition.is_none() {
            return;
        }
        let Some(source) = self
            .document
            .editable()
            .and_then(|draft| predicate_picker::source_caption(draft, table))
        else {
            return;
        };
        let draft = self.document.editable();
        let results = draft.map(|draft| predicate_picker::result_tables(draft, table));
        let name = draft.map_or_else(String::new, |draft| new_table_name(draft, locale));
        let Some((visit, lease, columns)) = self.visit_table(table) else {
            if let Some(picker) = self.picker.as_mut() {
                picker.error = Some(locale.label(STALE));
            }
            cx.notify();
            return;
        };
        let mut form = TableForm {
            offer: offer.clone(),
            visit,
            lease,
            source,
            columns,
            rule_match: RuleMatch::All,
            rows: MatchingRows::Keep,
            rules: Vec::new(),
            next_key: 0,
            results: results.unwrap_or_default(),
            result: ValueField::result(None, &name, cx),
            open: None,
            problem: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: ScrollHandle::new(),
            preview: Preview::new(window, cx),
            shows_rows: false,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        };
        if let Some(condition) = condition {
            form.rule_match = condition.rule_match;
            form.rows = condition.rows;
            self.show_saved_rules(&mut form, condition.rules, cx);
            let result = saved.and_then(|node| node.bindings().outputs.get("table"));
            form.result = ValueField::result(result.cloned(), "", cx);
        } else {
            form.add_rule(locale, cx);
        }
        let first = form
            .rules
            .first()
            .map_or(&form.focus[2], |rule| &rule.focus[0]);
        window.focus(first, cx);
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        picker.error = None;
        picker.table_form = Some(form);
        self.refresh_preview(cx);
        cx.notify();
    }

    /// The live columns of the table, with the right to use them in one edit.
    fn visit_table(
        &mut self,
        table: &Id,
    ) -> Option<(TypedTableVisit, TypedTableLease, Vec<Column>)> {
        let draft = self.document.editable()?.workflow_draft();
        let attached = self.tabular_metadata.as_mut()?;
        let session = &self.document_session;
        let known = &mut attached.attachment;
        let visit = known.begin_typed_table_visit(draft, session, table).ok()?;
        let lease = known.typed_table_lease(draft, session, &visit).ok()?;
        let schema = known
            .typed_table_schema(draft, session, &visit, &lease)
            .ok()?;
        let columns = schema.typed_column_choices().ok()?;
        let columns = columns.iter().map(|column| Column {
            reference: column.reference().clone(),
            caption: column.caption().to_owned(),
            kind: column.kind(),
        });
        let columns = columns.collect();
        Some((visit, lease, columns))
    }

    /// The rules as they were saved. A column that is not there any more keeps
    /// its old name, and nothing else is put in its place.
    fn show_saved_rules(
        &self,
        form: &mut TableForm,
        rules: Vec<TypedRule>,
        cx: &mut Context<Self>,
    ) {
        let locale = form.offer.locale;
        let columns = rules.iter().map(|rule| rule.column.clone()).collect();
        let (columns, ambiguous) = self.present_columns(columns);
        let offered: Vec<_> = form
            .columns
            .iter()
            .map(|column| (column.reference.clone(), column.caption.clone()))
            .collect();
        for (mut rule, column) in rules.into_iter().zip(columns) {
            let found = offered.iter().any(|(live, _)| live.same_column(&column));
            let missing = (!found).then(|| column_label(&offered, &ambiguous, &column, locale));
            rule.column = column;
            let mut row = RuleRow::saved(form.next_key, rule, locale, cx);
            row.missing = missing;
            form.next_key += 1;
            form.rules.push(row);
        }
    }

    fn table_form(&self) -> Option<&TableForm> {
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
            && picker.cancel.is_rendered(window)
            && picker.target.slot == form.offer.slot
            && self.table_selection_current()
            && form.offer.pin.matches(self)
            && self.tabular_metadata.as_ref().is_some_and(|attached| {
                attached.pin.matches(self)
                    && Rc::ptr_eq(&attached.lease, &form.offer.lease)
                    && self.document.editable().is_some_and(|draft| {
                        let draft = draft.workflow_draft();
                        let session = &self.document_session;
                        let known = &attached.attachment;
                        known
                            .typed_table_schema(draft, session, &form.visit, &form.lease)
                            .is_ok()
                    })
            })
    }

    /// One change by the user. What was wrong before may be right now.
    pub(super) fn table_form_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.problem = None;
            self.refresh_preview(cx);
            cx.notify();
        }
    }

    fn change_table_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TableForm, &mut Window, &mut Context<Self>),
    ) {
        if !self.table_form_current(window, cx) {
            return;
        }
        let Some(mut form) = self.picker.as_mut().and_then(|p| p.table_form.take()) else {
            return;
        };
        form.problem = None;
        let before = form.open;
        change(&mut form, window, cx);
        // Opening a list changes no setting.
        let same = form.open != before && form.open.is_some();
        if let Some(picker) = self.picker.as_mut() {
            picker.table_form = Some(form);
        }
        if !same {
            self.refresh_preview(cx);
        }
        cx.notify();
    }

    pub(super) fn retire_table_form(&mut self, form: &TableForm) {
        if let Some(attached) = &mut self.tabular_metadata
            && Rc::ptr_eq(&attached.lease, &form.offer.lease)
        {
            attached.attachment.revoke_typed_table_visit(&form.visit);
        }
    }

    /// Put the step into the workflow as one edit, or say what is missing.
    fn apply_table_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.table_form() else {
            return;
        };
        let locale = form.offer.locale;
        let result = if self.table_form_current(window, cx) {
            self.edit_with_table_form(window, cx)
        } else if form.is_composing(cx) {
            return;
        } else {
            Err(Problem {
                rule: None,
                result: false,
                words: locale.label(STALE),
            })
        };
        let Err(problem) = result else {
            return;
        };
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        // The keyboard goes to the rule that has to change.
        if let Some(rule) = problem.rule.and_then(|at| form.rules.get(at)) {
            let stops = rule.stops(cx);
            let at = match (&rule.column, &rule.missing) {
                (Some(_), None) => stops.get(4).or(stops.first()),
                _ => stops.first(),
            };
            if let Some(stop) = at {
                window.focus(stop, cx);
            }
            form.scroll
                .scroll_to_item(problem.rule.unwrap_or(0) + view::BEFORE_RULES);
        }
        if problem.result {
            let mut stops = form.result.stops(cx);
            if let Some(stop) = stops.find(|stop| stop.is_rendered(window)) {
                window.focus(&stop, cx);
            }
        }
        form.problem = Some(problem);
        cx.notify();
    }

    /// The table for the result, and the one to declare when it is new.
    fn table_form_result(
        &self,
        form: &TableForm,
        cx: &App,
    ) -> Result<(Id, Option<Variable>), Problem> {
        let wrong = |words: Msg| Problem {
            rule: None,
            result: true,
            words: form.offer.locale.label(words),
        };
        if let Some(id) = &form.result.variable {
            return Ok((id.clone(), None));
        }
        let name = form.result.input.read(cx).value().trim().to_owned();
        let draft = self.document.editable().ok_or_else(|| wrong(STALE))?;
        if name.is_empty() {
            return Err(wrong(NAME_RESULT));
        }
        if name_is_taken(draft, &name) {
            return Err(wrong(NAME_TAKEN));
        }
        let table = draft.local_variable(draft.document().revision(), &name, Scalar::DataTable);
        Ok((table.id.clone(), Some(table)))
    }

    /// The step with these settings, checked against the columns of its table.
    /// Nothing changes until it is applied.
    fn stage_table_form(
        &self,
        form: &TableForm,
        destination: &Id,
        new_table: Option<Variable>,
        config: TypedTableConfig,
    ) -> Result<(TypedTableTarget, StagedTypedTable), TypedTableApplyIssue> {
        let picker = self.picker.as_ref();
        let attached = self.tabular_metadata.as_ref();
        let (Some(draft), Some(picker), Some(attached)) =
            (self.document.editable(), picker, attached)
        else {
            return Err(TypedTableApplyIssue::TargetChanged);
        };
        let target = picker.saved_table.clone().map_or_else(
            || TypedTableTarget::Insert {
                slot: form.offer.slot.clone(),
                node_id: draft.fresh_authored_id("filter", draft.document().revision()),
            },
            TypedTableTarget::Saved,
        );
        let request = TypedTableStage {
            target: target.clone(),
            destination: destination.clone(),
            declare: new_table.into_iter().collect(),
            config,
        };
        let staged = attached.attachment.stage_typed_table(
            draft.workflow_draft(),
            &self.document_session,
            &form.visit,
            &form.lease,
            request,
        )?;
        Ok((target, staged))
    }

    fn edit_with_table_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.offer.locale;
        let stale = || Problem {
            rule: None,
            result: false,
            words: locale.label(STALE),
        };
        let config = form.config(locale, cx)?;
        let (destination, new_table) = self.table_form_result(form, cx)?;
        let refused = |issue| match issue {
            TypedTableApplyIssue::Config(error) => config_problem(error, &form.rules, locale),
            _ => stale(),
        };
        let (target, staged) = self
            .stage_table_form(form, &destination, new_table, config)
            .map_err(refused)?;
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
        known
            .apply_typed_table(
                draft.workflow_draft_mut(),
                &self.document_session,
                &form.visit,
                &form.lease,
                &target,
                staged,
            )
            .map_err(refused)?;
        if node_id.is_some() {
            draft.selected = node_id;
        }
        self.table_published();
        self.close_picker(window, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The step of the form in its own words, for the first line of the form.
    fn table_form_heading(&self, picker: &Picker, locale: Locale) -> (String, String) {
        let name = locale.label(Msg::Source("Filter rows", "Lọc hàng"));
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

    /// The variables of one type, for a value that comes from the run.
    fn variables_for(&self, compare: CellCompare) -> Vec<(Id, String)> {
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let kind = compare.variable_type();
        variables
            .iter()
            .filter(|variable| variable.ty == kind)
            .map(|variable| {
                (
                    variable.id.clone(),
                    file_form::variable_label(variable, &names),
                )
            })
            .collect()
    }
}
