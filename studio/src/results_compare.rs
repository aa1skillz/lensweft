//! Run-owned comparison facts. Capture once against the final table writer.
use super::{
    Action, Draft, Node,
    results::{Item, Page, Results},
};
use lensweft_editor::{
    Id, Input,
    workflow::typed_join::{self, CompareRows, CompareTables, JoinCompare},
};
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{CompareSummary, ComparedRows, RunReport, Terminal, Value, suggest::Partners},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RowState {
    Different,
    OnlyFirst,
    OnlySecond,
    Same,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CompareRow {
    pub state: RowState,
    pub changed: u16,
}

/// A row of the first table, the one of the second that belongs to it, or one
/// of them alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Strand {
    pub rows: [Option<usize>; 2],
    pub state: RowState,
}

pub(super) struct ComparePair {
    pub first: usize,
    pub second: usize,
    pub name: String,
    pub compare: JoinCompare,
    differing_rows: usize,
}

/// Contains indices and metadata, with no copies of the source cells.
pub(super) struct ResultsCompare {
    /// The step that compared.
    pub step: Id,
    pub tables: [String; 2],
    pub keys: Vec<usize>,
    pub pairs: Vec<ComparePair>,
    pub status: Option<usize>,
    pub same: usize,
    pub different: usize,
    pub only_first: usize,
    pub only_second: usize,
    pub equal_rows_omitted: bool,
    rows: Vec<CompareRow>,
    /// Every row of both tables, in the order of the engine.
    pub strands: Strands,
}

/// Every row of both tables in the order of the engine, or only the rows of the
/// result when the run has no pairs: too many of them, or an earlier run.
#[derive(Clone)]
pub(super) enum Strands {
    Pairs(Arc<[ComparedRows]>),
    /// Before a run: which rows find each other, and no word about the rest.
    Partners(Arc<[Partners]>),
    Rows(Arc<[RowState]>),
}

impl Strands {
    /// The places have to go with the result row by row. Without that nothing
    /// is known of the rows that the step left out.
    fn new(summary: &CompareSummary, rows: &[CompareRow], omitted: bool) -> Self {
        let known = summary.pairs.as_ref().filter(|pairs| {
            let shown = { pairs.iter().map(|pair| state(*pair)) }
                .filter(|state| !(omitted && *state == RowState::Same));
            shown.eq(rows.iter().map(|row| row.state))
        });
        match known {
            Some(pairs) => Self::Pairs(Arc::clone(pairs)),
            None => Self::Rows(rows.iter().map(|row| row.state).collect()),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Pairs(pairs) => pairs.len(),
            Self::Partners(pairs) => pairs.len(),
            Self::Rows(rows) => rows.len(),
        }
    }

    pub fn get(&self, at: usize) -> Option<Strand> {
        match self {
            Self::Pairs(pairs) => pairs.get(at).map(|pair| Strand {
                rows: [pair.left(), pair.right()],
                state: state(*pair),
            }),
            Self::Partners(pairs) => pairs.get(at).map(|pair| Strand {
                rows: pair.map(|row| row.map(|row| row as usize)),
                state: match pair {
                    [Some(_), Some(_)] => RowState::Same,
                    [Some(_), None] => RowState::OnlyFirst,
                    [None, _] => RowState::OnlySecond,
                },
            }),
            Self::Rows(rows) => rows.get(at).map(|state| Strand {
                rows: [
                    (*state != RowState::OnlySecond).then_some(at),
                    (*state != RowState::OnlyFirst).then_some(at),
                ],
                state: *state,
            }),
        }
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = Strand> + ExactSizeIterator + '_ {
        (0..self.len()).map(|at| self.get(at).expect("within its length"))
    }
}

fn state(pair: ComparedRows) -> RowState {
    match (pair.left(), pair.right()) {
        (Some(_), Some(_)) if pair.differs() => RowState::Different,
        (Some(_), Some(_)) => RowState::Same,
        (Some(_), None) => RowState::OnlyFirst,
        (None, _) => RowState::OnlySecond,
    }
}

impl ResultsCompare {
    /// O(1), including for a virtualized 50,000-row table.
    pub fn row(&self, row: usize) -> Option<CompareRow> {
        self.rows.get(row).copied()
    }

    /// Precomputed once when the report arrives. One-sided rows do not differ.
    pub fn differing_rows(&self, pair: usize) -> Option<usize> {
        self.pairs.get(pair).map(|pair| pair.differing_rows)
    }

    fn capture(
        table: &DataTable,
        writer: &Id,
        step: &CompareTables,
        summary: &CompareSummary,
        tables: [String; 2],
    ) -> Option<Self> {
        step.check().ok()?;
        let keys = step
            .pairs
            .iter()
            .map(|pair| pair.left.saved_name())
            .collect::<Option<Vec<_>>>()?;
        let expected: Vec<_> = step.result_names(keys.into_iter()).collect();
        let columns: Vec<_> = table.columns().map(|column| column.name).collect();
        if columns != expected
            || columns.iter().collect::<HashSet<_>>().len() != columns.len()
            || summary.changed.len() != table.rows().len()
        {
            return None;
        }
        let n = step.pairs.len();
        let status = columns.len().checked_sub(1)?;
        let mut pairs: Vec<_> = step
            .values
            .iter()
            .enumerate()
            .map(|(i, value)| ComparePair {
                first: n + 2 * i,
                second: n + 2 * i + 1,
                name: value.label.clone(),
                compare: value.compare,
                differing_rows: 0,
            })
            .collect();
        let mut rows = Vec::with_capacity(table.rows().len());
        let mut counts = [0; 4];
        let allowed = (1_u32 << pairs.len()) - 1;
        for (row, &changed) in table.rows().iter().zip(&summary.changed) {
            if row.cells().len() != columns.len() || u32::from(changed) & !allowed != 0 {
                return None;
            }
            let label = row.cells().get(status)?;
            // These labels and this index are from the exact admitted v3 contract.
            let (state, index) = if changed != 0 {
                (RowState::Different, 0)
            } else if label == &step.status.only_left {
                (RowState::OnlyFirst, 1)
            } else if label == &step.status.only_right {
                (RowState::OnlySecond, 2)
            } else if label == &step.status.same {
                (RowState::Same, 3)
            } else {
                return None;
            };
            counts[index] += 1;
            for (i, pair) in pairs.iter_mut().enumerate() {
                pair.differing_rows += usize::from(changed & (1 << i) != 0);
            }
            rows.push(CompareRow { state, changed });
        }
        let equal_rows_omitted = step.rows == CompareRows::Different;
        if counts
            != [
                summary.different,
                summary.only_left,
                summary.only_right,
                if equal_rows_omitted { 0 } else { summary.same },
            ]
        {
            return None;
        }
        let strands = Strands::new(summary, &rows, equal_rows_omitted);
        Some(Self {
            strands,
            step: writer.clone(),
            tables,
            keys: (0..n).collect(),
            pairs,
            status: Some(status),
            same: summary.same,
            different: summary.different,
            only_first: summary.only_left,
            only_second: summary.only_right,
            equal_rows_omitted,
            rows,
        })
    }
}

/// A full output is eligible only with the live run's exact draft and writer.
/// Prefixes and saved history have no complete matching receipt.
pub(super) fn capture(draft: &Draft, report: &RunReport) -> HashMap<usize, ResultsCompare> {
    if report.terminal != Terminal::Succeeded
        || report.workflow_id != *draft.document().id()
        || report.revision != draft.document().revision()
    {
        return HashMap::new();
    }
    let names = super::results::names(draft);
    report
        .outputs
        .iter()
        .enumerate()
        .filter_map(|(at, (id, value))| {
            let Value::Table(table) = value else {
                return None;
            };
            let writer = super::results::current_table(report, id)?;
            if writer.rows != table.rows().len() || writer.columns != table.columns().len() {
                return None;
            }
            let Node::Action {
                action: Action::Catalog(action),
                ..
            } = draft.node(&writer.node)?
            else {
                return None;
            };
            if action.bindings().outputs.get("table") != Some(id) {
                return None;
            }
            let step = typed_join::saved_compare(action)?;
            let table_name = |side| {
                let Input::Variable(id) = action.bindings().inputs.get(side)? else {
                    return None;
                };
                names.get(id).cloned()
            };
            let tables = [table_name("left")?, table_name("right")?];
            let summary = report
                .cells
                .iter()
                .find(|cells| cells.node == writer.node)?
                .compare
                .as_ref()?;
            Some((
                at,
                ResultsCompare::capture(table, &writer.node, &step, summary, tables)?,
            ))
        })
        .collect()
}

impl Results {
    /// Facts for the currently displayed full output of this run.
    pub(super) fn comparison(&self) -> Option<&ResultsCompare> {
        self.compared().filter(|_| self.page == Page::Results)
    }

    /// The same, also while another page lies in front of it.
    pub(super) fn compared(&self) -> Option<&ResultsCompare> {
        match self.item? {
            Item::Output(at) if !self.older => self.comparisons.get(&at),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "results_compare_test.rs"]
pub(super) mod tests;
