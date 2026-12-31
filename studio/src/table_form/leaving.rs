//! Whether a form on a table still says what it said when it opened.
use super::{rules::RuleRow, *};
use lensweft_editor::recipe::Piece;
use lensweft_editor::workflow::{
    typed_join::JoinCompare,
    typed_table::{CellCompare, MatchingRows, RuleMatch, RuleOperator, RuleValue},
};

/// Compare the settings used by Apply, excluding focus, preview and file
/// inspection state. Invalid settings still need protection after user input.
#[derive(PartialEq)]
struct Settings {
    input: DraftInput,
    sources: Vec<Id>,
}

#[derive(PartialEq)]
enum DraftInput {
    Script(script::DraftInputs),
    Formula(RuleValue),
    Read(RuleValue, [Option<usize>; 2]),
    Filter(RuleMatch, MatchingRows, Vec<FilterRule>),
    Compare(
        join::compare::DraftInputs,
        Vec<([Option<ColumnRef>; 2], JoinCompare)>,
    ),
    Compose(Vec<(usize, Option<Piece>)>),
    If(RuleMatch, Vec<(Option<condition::Source>, FilterRule)>),
    /// The columns that are ticked.
    Rows(Vec<usize>),
    Other(Option<Config>),
}

#[derive(PartialEq)]
struct FilterRule {
    column: Option<ColumnRef>,
    compare: CellCompare,
    operator: RuleOperator,
    values: Vec<RuleValue>,
}

impl FilterRule {
    fn of(rule: &RuleRow, cx: &App) -> Self {
        Self {
            column: rule.chosen.column.clone(),
            compare: rule.compare,
            operator: rule.operator,
            values: rule.values.iter().map(|field| field.value(cx)).collect(),
        }
    }
}

impl Settings {
    fn of(form: &TableForm, cx: &App) -> Self {
        let sources = if let Some(join) = form.join() {
            join.sources().into_iter().cloned().collect()
        } else {
            form.place.known.iter().map(|(id, _)| id.clone()).collect()
        };
        let input = match &form.kind {
            Kind::Script(script) => DraftInput::Script(script.draft_inputs(cx)),
            Kind::Formula(formula) => DraftInput::Formula(formula.text.value(cx)),
            Kind::Read(read) => DraftInput::Read(
                match read.typed_path(cx) {
                    Some(path) => RuleValue::Literal(path),
                    None => read.path.value(cx),
                },
                read.explicit_options(),
            ),
            Kind::Filter(filter) => DraftInput::Filter(
                filter.rule_match,
                filter.rows,
                { filter.rules.iter() }
                    .map(|rule| FilterRule::of(rule, cx))
                    .collect(),
            ),
            Kind::Compose(compose) => DraftInput::Compose(compose.pieces(cx).collect()),
            Kind::If(condition) => {
                let (rule_match, rows) = condition.draft_inputs();
                let rows = rows.map(|(source, rule)| (source.clone(), FilterRule::of(rule, cx)));
                DraftInput::If(rule_match, rows.collect())
            }
            Kind::Rows(rows) => DraftInput::Rows(rows.ticked()),
            Kind::Join(join) if join.comparison.is_some() => {
                let compare = join.comparison.as_ref().expect("the form compares tables");
                let keys = join
                    .pairs
                    .iter()
                    .map(|pair| (pair.columns.clone(), pair.compare))
                    .collect();
                DraftInput::Compare(compare.draft_inputs(cx), keys)
            }
            kind => DraftInput::Other(kind.config(form.place.locale, cx).ok()),
        };
        Self { input, sources }
    }
}

#[derive(Default)]
pub(super) struct Before {
    settings: Option<Settings>,
    results: Vec<RuleValue>,
    pub(super) edited: bool,
}

impl Before {
    pub(super) fn of(form: &TableForm, cx: &App) -> Self {
        Self {
            settings: Some(Settings::of(form, cx)),
            results: results(&form.result, cx),
            edited: false,
        }
    }

    pub(super) fn result_changed(&self, fields: &[ValueField], cx: &App) -> bool {
        self.results != results(fields, cx)
    }
}

impl TableForm {
    pub(in crate::studio) fn changed(&self, cx: &App) -> bool {
        let before = &self.before;
        if self.is_composing(cx) || before.result_changed(&self.result, cx) {
            return true;
        }
        let now = Settings::of(self, cx);
        before.settings.as_ref() != Some(&now)
            || matches!(now.input, DraftInput::Other(None)) && before.edited
    }
}

fn results(fields: &[ValueField], cx: &App) -> Vec<RuleValue> {
    fields
        .iter()
        .map(|field| match field.value(cx) {
            RuleValue::Literal(text) => RuleValue::Literal(text.trim().to_owned()),
            value => value,
        })
        .collect()
}
