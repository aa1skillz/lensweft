//! Explain a filter only when the complete input survives, every rule is local
//! and the resulting rows agree with the terminal report in order.
use super::*;
use lensweft_editor::{
    Input,
    workflow::typed_table::{
        CellCompare, ExactNumber, MatchingRows, NumberFormat, RuleMatch, RuleOperator, RuleValue,
        TypedCondition, TypedTableConfig, saved_typed_table,
    },
};
use lensweft_runtime::runtime_v1::StepRows;

pub(super) struct Check {
    pub input: usize,
    pub output: usize,
    pub group: usize,
    pub measure: Option<usize>,
    reasons: Vec<Option<String>>,
}

fn explain(input: &StepRows, condition: &TypedCondition) -> Option<Vec<Option<String>>> {
    if condition.rows != MatchingRows::Keep
        || condition.rule_match != RuleMatch::All
        || condition.rules.is_empty()
        || input
            .columns
            .iter()
            .chain(input.rows.iter().flatten())
            .any(|cell| cell.cut)
    {
        return None;
    }
    let mut reasons = vec![None; input.rows.len()];
    for rule in &condition.rules {
        let name = rule.column.saved_name()?;
        let col = input.columns.iter().position(|cell| cell.text == name)?;
        let [RuleValue::Literal(limit)] = rule.values.as_slice() else {
            return None;
        };
        if limit.chars().count() > 100 {
            return None;
        }
        for (row, reason) in input.rows.iter().zip(&mut reasons) {
            let value = &row.get(col)?.text;
            let why = match (rule.compare, rule.operator) {
                (CellCompare::Number(format), RuleOperator::Greater) => {
                    let actual = ExactNumber::parse(format, value)?;
                    let min = ExactNumber::parse(NumberFormat::PLAIN, limit)?;
                    (actual <= min).then(|| format!("{name} ≤ {limit}"))
                }
                (CellCompare::Text { ignore_case: false }, RuleOperator::IsNot) => {
                    (value == limit).then(|| format!("{name} = {limit}"))
                }
                _ => return None,
            };
            if reason.is_none() {
                *reason = why
            }
        }
    }
    Some(reasons)
}

impl Check {
    pub fn new(draft: &Draft, report: &RunReport, output: usize) -> Option<Self> {
        if report.terminal != Terminal::Succeeded
            || report.revision != draft.document().revision()
            || report.workflow_id != *draft.document().id()
        {
            return None;
        }
        let (id, Value::Table(table)) = report.outputs.get(output)? else {
            return None;
        };
        let writer = current_table(report, id)?;
        let Node::Action {
            action: Action::Catalog(action),
            ..
        } = draft.node(&writer.node)?
        else {
            return None;
        };
        let TypedTableConfig::Filter(condition) = saved_typed_table(action)? else {
            return None;
        };
        let Input::Variable(source) = action.bindings().inputs.get("table")? else {
            return None;
        };
        if action.bindings().outputs.get("table") != Some(id) || source == id {
            return None;
        }
        let input = report.tables.iter().position(|t| t.output == *source)?;
        let before = &report.tables[input];
        // Repeated writers, loops, or a later replacement make provenance ambiguous.
        if before.overwritten_in_loop
            || before.rows == 0
            || writer.source_rows != [before.rows]
            || report.tables.iter().filter(|t| t.output == *source).count() != 1
            || !report
                .tables
                .iter()
                .skip(input + 1)
                .any(|t| t.node == writer.node)
            || [source, id].iter().any(|variable| {
                report
                    .tables
                    .iter()
                    .filter(|t| t.output == **variable)
                    .any(|t| {
                        report
                            .events
                            .iter()
                            .filter(|e| e.node == t.node && e.phase == Phase::Completed)
                            .count()
                            != 1
                    })
            })
        {
            return None;
        }
        let held = report.first_rows.get(&before.node, source)?;
        if held.rows.len() != before.rows
            || held.columns.len() != before.columns
            || !held
                .columns
                .iter()
                .map(|c| c.text.as_str())
                .eq(table.columns().map(|c| c.name))
        {
            return None;
        }
        let reasons = explain(held, &condition)?;
        let kept = held
            .rows
            .iter()
            .zip(&reasons)
            .filter(|(_, why)| why.is_none())
            .map(|(row, _)| row.iter().map(|c| &c.text));
        if !kept.map(|r| r.collect::<Vec<_>>()).eq(table
            .rows()
            .iter()
            .map(|row| row.cells().iter().collect::<Vec<_>>()))
        {
            return None;
        }
        let measure = condition.rules.iter().find_map(|rule| {
            if rule.compare != CellCompare::Number(NumberFormat::PLAIN) {
                return None;
            }
            let name = rule.column.saved_name()?;
            held.columns.iter().position(|cell| cell.text == name)
        });
        Some(Self {
            measure,
            input,
            output,
            group: 2,
            reasons,
        })
    }
    pub fn counts(&self) -> [usize; 3] {
        let all = self.reasons.len();
        let left = self.reasons.iter().flatten().count();
        [all, all - left, left]
    }
    pub fn cells(&self, report: &RunReport, locale: Locale) -> Option<Cells> {
        let Cells::Few { mut names, rows } = few_cells(report, &report.tables[self.input])? else {
            return None;
        };
        names.push(
            locale
                .label(Msg::Source("Rule check", "Kiểm tra quy tắc"))
                .into(),
        );
        let rows = rows
            .into_iter()
            .zip(&self.reasons)
            .filter_map(|(mut row, why)| {
                if self.group != 0 && self.group != 1 + usize::from(why.is_some()) {
                    return None;
                }
                row.push(
                    why.clone()
                        .unwrap_or_else(|| locale.label(Msg::Source("Matches", "Đạt")).to_owned()),
                );
                Some(row)
            })
            .collect();
        Some(Cells::Few { names, rows })
    }
}

/// An offer is about one failed run and one saved rule. The column reference
/// itself must come from a fresh editor lease, never from the displayed text.
#[derive(Clone, PartialEq)]
pub(super) struct Repair {
    identity: RunIdentity,
    step: Id,
    source: Id,
    destination: Id,
    pub name: String,
}

impl Studio {
    pub(super) fn filter_repair(&self, cx: &App) -> Option<Repair> {
        let results = self.current_results()?;
        let report = &results.report;
        if report.terminal != Terminal::Failed(lensweft_runtime::runtime_v1::Failure::MissingColumn)
            || results.older
            || results.stopped
            || results.inside.is_some()
            || results.item != Some(Item::Problem)
            || results.page != Page::Results
            || self.blocked(cx)
            || self.step_form_changed(cx)
        {
            return None;
        }
        let step = results.failed_step()?;
        let draft = self.document.editable()?;
        if draft.selected.as_ref() != Some(step) || !draft.additional_steps.is_empty() {
            return None;
        }
        let Node::Action {
            action: Action::Catalog(action),
            ..
        } = draft.node(step)?
        else {
            return None;
        };
        let TypedTableConfig::Filter(condition) = saved_typed_table(action)? else {
            return None;
        };
        let [rule] = condition.rules.as_slice() else {
            return None;
        };
        let missing = rule.column.saved_name()?;
        if report.refused_column.as_deref() != Some(missing) {
            return None;
        }
        let Input::Variable(source) = action.bindings().inputs.get("table")? else {
            return None;
        };
        let destination = action.bindings().outputs.get("table")?;
        let table = current_table(report, source)?;
        if source == destination
            || report.tables.iter().filter(|t| t.output == *source).count() != 1
        {
            return None;
        }
        let rows = report.first_rows.get(&table.node, source)?;
        let names = all_column_names(report, source)?;
        if names.contains(&missing)
            || names.len() > 128
            || rows.columns.iter().any(|c| c.cut)
            || !names
                .iter()
                .copied()
                .eq(rows.columns.iter().map(|c| c.text.as_str()))
        {
            return None;
        }
        let mut choices = names.iter().enumerate().filter(|(i, name)| {
            if name.trim().is_empty()
                || name.chars().any(char::is_control)
                || name.chars().count() > 48
            {
                return false;
            }
            if name.eq_ignore_ascii_case(missing) {
                return true;
            }
            if names.len() > 6 {
                return false;
            }
            match rule.compare {
                CellCompare::Number(format) => {
                    !rows.rows.is_empty()
                        && rows.rows.iter().all(|row| {
                            row.get(*i).is_some_and(|c| {
                                !c.cut && ExactNumber::parse(format, &c.text).is_some()
                            })
                        })
                }
                _ => names.len() == 1,
            }
        });
        let (_, name) = choices.next()?;
        choices.next().is_none().then(|| Repair {
            identity: results.identity,
            step: step.clone(),
            source: source.clone(),
            destination: destination.clone(),
            name: (*name).to_owned(),
        })
    }

    pub(super) fn accept_filter_repair(
        &mut self,
        offered: &Repair,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.filter_repair(cx).as_ref() != Some(offered) || self.saved_value_holds(w, cx) {
            return;
        }
        // An unchanged auto-opened form may hold a temporary recalled schema.
        if self.shows_step_form() {
            self.close_picker(w, cx);
        }
        if self.apply_filter_repair(offered).is_some() {
            self.table_published();
            self.set_heard(Msg::ActionUpdated);
        } else {
            self.set_notice(
                Msg::Source("Check the columns in the step.", "Kiểm tra cột trong bước."),
                false,
            );
        }
        cx.notify();
    }

    fn apply_filter_repair(&mut self, offer: &Repair) -> Option<()> {
        use lensweft_editor::{
            Scalar,
            workflow::column_identity::authoring_provider::{
                ColumnSpec, SavedTableTarget, TypedTableStage, TypedTableTarget,
            },
        };
        let report = &self.current_results()?.report;
        let names = all_column_names(report, &offer.source)?;
        let columns = names
            .into_iter()
            .map(|name| ColumnSpec {
                caption: name.to_owned(),
                kind: Scalar::Text,
                nullable: false,
                available: true,
            })
            .collect::<Vec<_>>();
        if self
            .tabular_metadata
            .as_ref()
            .is_some_and(|m| !m.pin.matches(self))
        {
            return None;
        }
        let draft = self.document.editable_mut()?;
        let Node::Action {
            action: Action::Catalog(action),
            ..
        } = draft.node(&offer.step)?
        else {
            return None;
        };
        let TypedTableConfig::Filter(mut condition) = saved_typed_table(action)? else {
            return None;
        };
        let target = TypedTableTarget::Saved(SavedTableTarget {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: offer.step.clone(),
        });
        let workflow = draft.workflow_draft_mut();
        let session = &self.document_session;
        // Reuse a live definition. Otherwise constrain a temporary schema to
        // the complete header already read by this run. No file is reopened.
        let mut temporary;
        let known = if let Some(live) = &mut self.tabular_metadata {
            &mut live.attachment
        } else {
            temporary =
                workflow.define_columns_again(session, [(&offer.source, columns.as_slice())])?;
            &mut temporary
        };
        let visit = known
            .begin_typed_table_visit(workflow, session, &offer.source)
            .ok()?;
        let lease = known.typed_table_lease(workflow, session, &visit).ok()?;
        let schema = known
            .typed_table_schema(workflow, session, &visit, &lease)
            .ok()?;
        let choices = schema.typed_column_choices().ok()?;
        let mut matches = choices.iter().filter(|c| c.caption() == offer.name);
        condition.rules.first_mut()?.column = matches.next()?.reference().clone();
        if matches.next().is_some() {
            return None;
        }
        let request = TypedTableStage {
            target: target.clone(),
            destination: offer.destination.clone(),
            declare: Vec::new(),
            config: TypedTableConfig::Filter(condition),
        };
        let staged = known
            .stage_typed_table(workflow, session, &visit, &lease, request)
            .ok()?;
        known
            .apply_typed_table(workflow, session, &visit, &lease, &target, staged)
            .ok()
    }
}
