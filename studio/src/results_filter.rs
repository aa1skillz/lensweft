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
