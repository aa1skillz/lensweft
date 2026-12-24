//! Filter and Validate: rows that pass exact text rules, and the rest.
use super::{like, position, Failure};
use crate::csv::{transform::Test, DataTable, Row};
use lensweft_editor::workflow::predicate::PredicateOperator;

pub(super) struct Rule {
    pub(super) column: String,
    pub(super) operator: PredicateOperator,
    pub(super) text: String,
}

/// Every rule must hold.
pub(super) fn passes<'r>(
    table: &DataTable,
    rules: &'r [Rule],
) -> Result<impl Fn(&Row) -> bool + use<'r>, Failure> {
    let rules = rules
        .iter()
        .map(|rule| {
            let test = match rule.operator {
                PredicateOperator::Eq => Test::Equal(&rule.text),
                PredicateOperator::Ne => Test::NotEqual(&rule.text),
                PredicateOperator::StartsWith => Test::StartsWith(&rule.text),
                PredicateOperator::Contains => Test::Contains(&rule.text),
            };
            Ok((position(table, &rule.column)?, test))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok(move |row: &Row| rules.iter().all(|(i, test)| test.matches(&row.cells[*i])))
}

/// Both parts keep the source order.
pub(super) fn split<'t>(
    table: &'t DataTable,
    first: &dyn Fn(&'t Row) -> bool,
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<(DataTable, DataTable), Failure> {
    let (mut kept, mut rest) = (Vec::new(), Vec::new());
    for row in &table.rows {
        check()?;
        if first(row) { &mut kept } else { &mut rest }.push(row.clone());
    }
    kept.shrink_to_fit();
    rest.shrink_to_fit();
    Ok((like(table, kept), like(table, rest)))
}
