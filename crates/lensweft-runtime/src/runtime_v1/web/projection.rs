//! Project one bounded JSON page at a time. No runtime output exists until
//! every page has arrived and an allowed end has been observed.
use super::{Failure, StepNotes, Value, WebProblem};
use crate::{
    csv::{DataTable, Row},
    limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_TEXT},
    runtime_v1::KeyCells,
};
use lensweft_editor::{
    web_table::{CellType, Projection},
    workflow::{
        typed_table::{CellCompare, DatePattern, ExactNumber, NumberFormat},
        JsonValue,
    },
    Date,
};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) struct Table<'a> {
    projection: &'a Projection,
    rows: Vec<Row>,
    counts: Vec<KeyCells>,
    text_bytes: usize,
    seen: HashSet<[u8; 32]>,
}

impl<'a> Table<'a> {
    pub(super) fn new(projection: &'a Projection) -> Self {
        let counts = projection
            .columns
            .iter()
            .map(|column| KeyCells {
                column: column.name.clone(),
                compare: match column.kind {
                    CellType::Integer | CellType::Decimal => {
                        CellCompare::Number(NumberFormat::PLAIN)
                    }
                    CellType::UnixDate(_) => {
                        CellCompare::Date(DatePattern::new("yyyy-MM-dd").expect("wire date"))
                    }
                    _ => CellCompare::Text { ignore_case: false },
                },
                empty: 0,
                unfit: 0,
            })
            .collect();
        let text_bytes = projection
            .columns
            .iter()
            .map(|column| column.name.len())
            .sum();
        Self {
            projection,
            rows: Vec::new(),
            counts,
            text_bytes,
            seen: HashSet::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn add(
        &mut self,
        text: &str,
        check: impl Fn() -> Result<(), Failure>,
    ) -> Result<usize, Failure> {
        check()?;
        let page = JsonValue::parse_web_page(text).map_err(|_| WebProblem::JsonList)?;
        check()?;
        let rows = self
            .projection
            .list
            .resolve(page.as_value())
            .ok()
            .and_then(Json::as_array)
            .ok_or(WebProblem::JsonList)?;
        let total = self.rows.len() + rows.len();
        if total > self.projection.max_rows {
            return Err(WebProblem::RowLimit.into());
        }
        Quantity::TableCells.within((total * self.counts.len()) as u64, MAX_TABLE_CELLS)?;
        if self.projection.pages.is_some() && !rows.is_empty() {
            let mut hash = Sha256::new();
            // Frame each complete JSON row. The parser already normalizes object
            // key order, so formatting differences cannot disguise a repeat.
            for row in rows {
                check()?;
                let row = row.to_string();
                hash.update(row.len().to_le_bytes());
                hash.update(row.as_bytes());
            }
            if !self.seen.insert(hash.finalize().into()) {
                return Err(WebProblem::RepeatedPage.into());
            }
        }
        for row in rows {
            check()?;
            let mut cells = Vec::with_capacity(self.counts.len());
            for (column, count) in self.projection.columns.iter().zip(&mut self.counts) {
                check()?;
                let cell = match column.pointer.resolve(row) {
                    Err(_) | Ok(Json::Null) => {
                        count.empty += 1;
                        None
                    }
                    Ok(raw) => match convert(column.kind, raw) {
                        Some(value) => Some(value),
                        None => {
                            count.unfit += 1;
                            None
                        }
                    },
                };
                let cell = cell.unwrap_or_default();
                self.text_bytes += cell.len();
                Quantity::TableText.within(self.text_bytes as u64, MAX_TABLE_TEXT)?;
                cells.push(cell);
            }
            self.rows.push(Row {
                line: self.rows.len() + 1,
                cells: cells.into(),
            });
        }
        Ok(rows.len())
    }

    pub(super) fn finish(self, notes: &mut StepNotes) -> (Vec<Value>, usize) {
        let columns = self
            .projection
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        let kinds = self
            .projection
            .columns
            .iter()
            .map(|column| column.kind.scalar())
            .collect();
        let bytes = self.text_bytes
            + self.rows.len()
                * (std::mem::size_of::<Row>() + self.counts.len() * std::mem::size_of::<String>());
        notes.cells = self.counts;
        (
            vec![Value::Table(DataTable {
                columns,
                kinds,
                rows: self.rows,
            })],
            bytes,
        )
    }
}

fn integer(raw: &Json) -> Option<i64> {
    match raw {
        Json::String(value) => {
            let digits = value.strip_prefix('-').unwrap_or(value);
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            value.parse().ok()
        }
        Json::Number(value) => value.as_i64(),
        _ => None,
    }
}

fn convert(kind: CellType, raw: &Json) -> Option<String> {
    match kind {
        CellType::Text => raw.as_str().map(str::to_owned),
        CellType::Integer => integer(raw).map(|value| value.to_string()),
        CellType::Decimal => {
            let text = match raw {
                Json::Number(value) => value.to_string(),
                Json::String(value) => value.clone(),
                _ => return None,
            };
            ExactNumber::parse(NumberFormat::PLAIN, &text)?;
            Some(text)
        }
        CellType::Boolean => raw.as_bool().map(|value| value.to_string()),
        CellType::Json => Some(raw.to_string()),
        CellType::UnixDate(offset) => {
            let seconds = integer(raw)?.checked_add(offset * 60)?;
            let date = Date::new(1970, 1, 1)?.checked_add_days(seconds.div_euclid(86_400))?;
            Some(date.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unix_dates_are_constant_over_each_local_day_including_before_epoch() {
        let epoch = Date::new(1970, 1, 1).unwrap();
        for offset in [-840, -61, 0, 345, 420, 840] {
            for day in -400..400 {
                let midnight = day * 86_400 - offset * 60;
                let expected = epoch.checked_add_days(day).unwrap().to_string();
                for seconds in [midnight, midnight + 1, midnight + 86_399] {
                    let kind = CellType::UnixDate(offset);
                    assert_eq!(
                        convert(kind, &json!(seconds)).as_deref(),
                        Some(expected.as_str())
                    );
                    assert_eq!(
                        convert(kind, &json!(seconds.to_string())).as_deref(),
                        Some(expected.as_str())
                    );
                }
            }
        }
    }

    #[test]
    fn arbitrary_field_names_round_trip_through_json_pointer() {
        for prefix in ["", "/", "~", "~1", "đơn/", "012", "keys~"] {
            for suffix in ["", "/", "~", "~0", "é", "01"] {
                let key = format!("{prefix}{suffix}");
                let path = format!("/{}", key.replace('~', "~0").replace('/', "~1"));
                let ptr =
                    lensweft_editor::workflow::json_pointer::JsonPointer::parse(&path).unwrap();
                let raw = json!({(&key): "expected"});
                assert_eq!(ptr.resolve(&raw).ok(), Some(&json!("expected")));
            }
        }
    }
}
