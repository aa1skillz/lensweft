//! The first rows of each table that a step gave, cut short and copied, so that
//! no large table stays in memory for them. Only tables come here: the runtime
//! has no secret values, and a type for them must never be added to this.
use crate::csv::DataTable;
use lensweft_editor::workflow::typed_table::CellCompare;
use lensweft_editor::{Id, Variable, WorkflowDocument};

/// A screen of rows to look through, while the run has used little of its room.
pub(super) const ROWS: usize = 50;
/// After that only enough to know the table, so that every step still has some.
const FEW_ROWS: usize = 5;
const COLUMNS: usize = 20;
const CHARACTERS: usize = 100;

/// The most memory for the first rows of one run, as estimated.
pub const MAX_FIRST_ROWS_BYTES: usize = 4_000_000;

/// The start of a column name or a cell.
#[derive(Clone, Eq, PartialEq)]
pub struct ShortText {
    pub text: String,
    /// The table holds more than this.
    pub cut: bool,
}

impl ShortText {
    fn new(text: &str) -> Self {
        match text.char_indices().nth(CHARACTERS) {
            Some((end, _)) => Self {
                text: text[..end].to_owned(),
                cut: true,
            },
            None => Self {
                text: text.to_owned(),
                cut: false,
            },
        }
    }

    fn bytes(&self) -> usize {
        // What an allocator adds for a small text is counted too.
        size_of::<Self>() + self.text.capacity() + 16
    }
}

/// Workflow data, intentionally without Debug. `StepTable` has the whole size.
#[derive(Clone, Eq, PartialEq)]
pub struct StepRows {
    pub node: Id,
    pub output: Id,
    /// The first columns of the table.
    pub columns: Vec<ShortText>,
    /// The first rows, each with a cell for each of `columns`.
    pub rows: Vec<Vec<ShortText>>,
    bytes: usize,
}

impl StepRows {
    pub(super) fn new(node: &Id, output: &Id, table: &DataTable, most: usize) -> Self {
        let short = |cells: &[String]| -> Vec<ShortText> {
            let cells = cells.iter().take(COLUMNS);
            cells.map(|cell| ShortText::new(cell)).collect()
        };
        let columns = short(&table.columns);
        let rows = table.rows.iter().take(most);
        let rows: Vec<_> = rows.map(|row| short(&row.cells)).collect();
        let line = |cells: &Vec<ShortText>| {
            size_of::<Vec<ShortText>>() + cells.iter().map(ShortText::bytes).sum::<usize>()
        };
        // Twice the size: the list of steps can have as much room again.
        let step = 2 * size_of::<Self>() + node.as_str().len() + output.as_str().len() + 32;
        let bytes = step + line(&columns) + rows.iter().map(line).sum::<usize>();
        Self {
            node: node.clone(),
            output: output.clone(),
            columns,
            rows,
            bytes,
        }
    }
}

/// In execution order. A table that no longer fits is left out, and later
/// smaller ones can still follow: look for the step and its output.
#[derive(Default)]
pub struct FirstRows {
    rows: Vec<StepRows>,
    duplicate: Option<(Id, DuplicateKeyRows)>,
    compare_column_problem: Option<(Variable, bool, CompareColumnProblem)>,
    pub(super) compare_column_place: Option<CompareColumnPlace>,
}

/// The two source records that produced the same Compare key.
pub struct DuplicateKeyRows {
    pub right: bool,
    pub lines: [usize; 2],
    pub keys: [Vec<String>; 2],
}

/// A reference in the authored Compare tables step. No workflow or table data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompareColumnPlace {
    pub kind: CompareColumnKind,
    pub side: CompareSide,
    /// Zero-based within the match or value pairs, in authoring order.
    pub index: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareColumnKind {
    Match = 0,
    Value = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareSide {
    Left = 0,
    Right = 1,
}

/// Why Compare tables could not use a column. For display only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareColumnProblem {
    Missing,
    Ambiguous,
    Format(CellCompare),
}

impl FirstRows {
    /// The table of an unusable Compare column, whether its name is shared
    /// by another data item, and why the comparison could not use it.
    pub fn compare_column_problem(&self) -> Option<(&Variable, bool, CompareColumnProblem)> {
        self.compare_column_problem
            .as_ref()
            .map(|(table, shared, problem)| (table, *shared, *problem))
    }

    pub(super) fn set_compare_column_problem(
        &mut self,
        document: &WorkflowDocument,
        table: &Id,
        problem: CompareColumnProblem,
    ) {
        let mut variables = std::iter::once(document.variables()).chain(
            document
                .subflows()
                .iter()
                .map(|subflow| subflow.document.variables()),
        );
        self.compare_column_problem = variables.find_map(|vars| {
            let table = vars.iter().find(|var| &var.id == table)?;
            let shared = vars
                .iter()
                .any(|var| var.id != table.id && var.name == table.name);
            Some((table.clone(), shared, problem))
        });
    }

    /// A duplicate key for display only, with each cell shortened to 100
    /// characters. True for the second table. Never included in events or logs.
    pub fn duplicate_key(&self, node: &Id) -> Option<(bool, &[String])> {
        self.duplicate_keys(node)
            .map(|(right, [_, second])| (right, second))
    }

    /// The original spellings of both conflicting keys, in source order.
    pub fn duplicate_keys(&self, node: &Id) -> Option<(bool, [&[String]; 2])> {
        let rows = self.duplicate_key_rows(node)?;
        Some((rows.right, rows.keys.each_ref().map(Vec::as_slice)))
    }

    pub fn duplicate_key_rows(&self, node: &Id) -> Option<&DuplicateKeyRows> {
        let (step, rows) = self.duplicate.as_ref()?;
        (node == step).then_some(rows)
    }

    pub(super) fn clear_duplicate(&mut self) {
        self.duplicate = None;
    }

    pub(super) fn set_duplicate(&mut self, node: &Id, rows: DuplicateKeyRows) {
        self.duplicate = Some((node.clone(), rows));
    }

    pub fn get(&self, node: &Id, output: &Id) -> Option<&StepRows> {
        let mut steps = self.rows.iter();
        steps.find(|step| step.node == *node && step.output == *output)
    }

    pub(super) fn add(&mut self, node: &Id, output: &Id, table: &DataTable) {
        let used = self.bytes();
        for (most, room) in [
            (ROWS, MAX_FIRST_ROWS_BYTES / 2),
            (FEW_ROWS, MAX_FIRST_ROWS_BYTES),
        ] {
            let step = StepRows::new(node, output, table, most);
            if used + step.bytes <= room {
                self.rows.push(step);
                return;
            }
        }
    }

    fn bytes(&self) -> usize {
        self.rows.iter().map(|step| step.bytes).sum()
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.clear_duplicate();
        self.rows.truncate(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csv::Row;
    use lensweft_editor::Scalar;

    fn id(text: &str) -> Id {
        Id::new(text).unwrap()
    }

    fn table(columns: usize, rows: usize, cell: &str) -> DataTable {
        DataTable {
            columns: vec![cell.to_owned(); columns],
            kinds: vec![Scalar::Text; columns],
            rows: (0..rows)
                .map(|line| Row {
                    line,
                    cells: vec![cell.to_owned(); columns].into(),
                })
                .collect(),
        }
    }

    #[test]
    fn only_the_start_of_a_table_is_kept() {
        let mut kept = FirstRows::default();
        let exact = "đ".repeat(CHARACTERS);
        kept.add(&id("a"), &id("t"), &table(21, 51, &format!("{exact}x")));
        kept.add(&id("b"), &id("t"), &table(2, 1, &exact));
        kept.add(&id("c"), &id("t"), &table(2, 0, ""));
        let step = |node: &str| kept.get(&id(node), &id("t")).unwrap();
        let sizes = |node: &str| (step(node).columns.len(), step(node).rows.len());
        assert_eq!(
            [sizes("a"), sizes("b"), sizes("c")],
            [(20, 50), (2, 1), (2, 0)]
        );
        for (node, cut) in [("a", true), ("b", false)] {
            let cells = step(node).rows.iter().flatten().chain(&step(node).columns);
            assert!(cells.into_iter().all(|c| c.text == exact && c.cut == cut));
        }
        assert!(kept.get(&id("a"), &id("other")).is_none());
    }

    #[test]
    fn a_run_keeps_no_more_than_its_limit() {
        let mut kept = FirstRows::default();
        let wide = table(20, 60, &"\u{1F426}".repeat(4000));
        for n in 0..512 {
            kept.add(&id(&format!("n{n}")), &id("t"), &wide);
        }
        let held = kept.len();
        // Even the widest cells leave room for this many steps.
        assert!((40..512).contains(&held), "{held}");
        assert!(kept.bytes() <= MAX_FIRST_ROWS_BYTES);
        assert!(kept.get(&id("n511"), &id("t")).is_none());
        // The first ones have a screen of rows, the later ones a few.
        assert_eq!(kept.rows[0].rows.len(), ROWS);
        assert_eq!(kept.rows[held - 1].rows.len(), FEW_ROWS);
        // A new round frees its place.
        kept.truncate(held - 1);
        kept.add(&id("again"), &id("t"), &wide);
        assert!(kept.get(&id("again"), &id("t")).is_some());
        // One that finds no room does not keep a smaller one out.
        kept.truncate(held - 1);
        let half = table(10, FEW_ROWS, &"\u{1F426}".repeat(4000));
        kept.add(&id("half"), &id("t"), &half);
        kept.add(&id("refused"), &id("t"), &wide);
        kept.add(&id("small"), &id("t"), &table(1, 1, "x"));
        assert!(kept.get(&id("refused"), &id("t")).is_none());
        assert!(kept.get(&id("small"), &id("t")).is_some());
    }
}
