//! In-memory evidence of a completed comparison, shared with the export worker.
use crate::csv::{DataTable, Row};
use lensweft_editor::{workflow::typed_join::JoinCompare, Scalar};

/// Bound the source rows kept for export across all steps of one run.
pub(super) const MAX_SOURCE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct ComparisonSnapshot {
    pub(crate) sources: [Source; 2],
    pub(crate) pairs: Vec<ColumnPair>,
    pub(crate) keys: usize,
    pub(crate) bytes: usize,
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct Source {
    pub(crate) columns: Vec<String>,
    pub(crate) kinds: Vec<Scalar>,
    pub(crate) alone: Option<Vec<Row>>,
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct ColumnPair {
    pub(crate) columns: [usize; 2],
    pub(crate) rule: JoinCompare,
    pub(crate) label: String,
}

impl ComparisonSnapshot {
    pub(super) fn new(
        tables: [&DataTable; 2],
        pairs: impl Iterator<Item = (String, JoinCompare, [usize; 2])>,
        keys: usize,
    ) -> Self {
        Self {
            sources: tables.map(|table| Source {
                columns: table.columns.clone(),
                kinds: table.kinds.clone(),
                alone: Some(Vec::new()),
            }),
            pairs: pairs
                .map(|(label, rule, columns)| ColumnPair {
                    columns,
                    rule,
                    label,
                })
                .collect(),
            keys,
            bytes: 0,
        }
    }

    pub(super) fn add_alone(&mut self, side: usize, row: &Row) {
        let Some(rows) = &mut self.sources[side].alone else {
            return;
        };
        let size = row
            .cells
            .iter()
            .map(|text| text.len() + size_of::<String>())
            .sum::<usize>();
        self.bytes += size + size_of::<Row>();
        if self.bytes > MAX_SOURCE_BYTES {
            self.cut();
        } else {
            rows.push(row.clone());
        }
    }

    pub(super) fn cut(&mut self) {
        self.bytes = 0;
        for source in &mut self.sources {
            source.alone = None;
        }
    }
}
