//! Group: one row and a row count for each distinct key.
use super::{fits, key, positions, text, Failure};
use crate::csv::{DataTable, Row};
use lensweft_editor::Scalar;
use std::collections::HashMap;

/// One row per distinct key, in the order the keys first appear.
pub(super) fn group(
    table: &DataTable,
    names: &[String],
    count: &str,
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<DataTable, Failure> {
    if names.iter().any(|name| name == count) {
        return Err(Failure::ColumnCollision);
    }
    let columns = positions(table, names)?;
    let mut order: Vec<(&Row, usize)> = Vec::new();
    let mut index = HashMap::new();
    for row in &table.rows {
        check()?;
        let at = *index.entry(key(row, &columns)).or_insert_with(|| {
            order.push((row, 0));
            order.len() - 1
        });
        order[at].1 += 1;
    }
    let mut size = text(names) + count.len();
    for (row, total) in &order {
        check()?;
        size += columns.iter().map(|&i| row.cells[i].len()).sum::<usize>();
        size += total.to_string().len();
    }
    fits(names.len() + 1, order.len(), size)?;
    let mut rows = Vec::with_capacity(order.len());
    for (row, total) in order {
        check()?;
        let cells = columns.iter().map(|&i| row.cells[i].clone());
        rows.push(Row {
            line: row.line,
            cells: cells.chain([total.to_string()]).collect(),
        });
    }
    Ok(DataTable {
        columns: names.iter().cloned().chain([count.to_owned()]).collect(),
        kinds: columns
            .iter()
            .map(|&i| table.kinds[i])
            .chain([Scalar::Integer])
            .collect(),
        rows,
    })
}
