//! Display projection of an already-authorized, redacted csv.read v1 result.
//! Never resolve a workflow path, parse CSV, or retain an unbounded table here.
use lensweft_editor::{Id, Scalar};

const ROWS: usize = 8;
const COLUMNS: usize = 4;
const CHARS: usize = 64;

/// The host must also deliver to the originating open draft only. IDs and
/// revisions can recur after reopening the same workflow.
#[derive(PartialEq, Eq)]
pub struct Scope {
    pub workflow: Id,
    pub revision: u64,
    pub node: Id,
    pub destination: Id,
}

pub struct Preview {
    scope: Scope,
    sample: Option<Sample>,
}

pub(crate) struct Sample {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_columns: usize,
    pub total_rows: usize,
}

impl Preview {
    /// Borrow DataTable::columns and DataTable::rows through their iterators.
    /// The producer validates the whole table and supplies display permission by
    /// snapshot position. Never infer permission from untrusted column names.
    pub fn from_visible_table<'a>(
        scope: Scope,
        columns: impl ExactSizeIterator<Item = (&'a str, Scalar, bool)>,
        rows: impl ExactSizeIterator<Item = &'a [String]>,
        display: &[bool],
    ) -> Self {
        let total_columns = columns.len();
        let total_rows = rows.len();
        if total_columns == 0 {
            return Self::failed(scope);
        }
        let mut headers = Vec::new();
        let render = |index, text: &str| {
            if display.get(index) == Some(&true) {
                literal(text)
            } else {
                "•••".into()
            }
        };
        for (index, (name, ty, nullable)) in columns.take(COLUMNS).enumerate() {
            if ty != Scalar::Text || nullable || name.is_empty() {
                return Self::failed(scope);
            }
            headers.push(render(index, name));
        }
        let mut visible = Vec::new();
        for row in rows.take(ROWS) {
            if row.len() != total_columns {
                return Self::failed(scope);
            }
            visible.push(
                row.iter()
                    .take(COLUMNS)
                    .enumerate()
                    .map(|(index, cell)| render(index, cell))
                    .collect(),
            );
        }
        Self {
            scope,
            sample: Some(Sample {
                headers,
                rows: visible,
                total_columns,
                total_rows,
            }),
        }
    }

    /// A rejected result replaces the previous preview without carrying paths,
    /// raw diagnostics or partially parsed records into the UI.
    pub fn failed(scope: Scope) -> Self {
        Self {
            scope,
            sample: None,
        }
    }

    pub(crate) fn for_scope(&self, scope: &Scope) -> Option<Result<&Sample, ()>> {
        (&self.scope == scope).then(|| self.sample.as_ref().ok_or(()))
    }
}

// Quote Text to distinguish an empty string from absent data. Escape newlines,
// controls and quotes without scanning the tail or interpreting formulas.
fn literal(value: &str) -> String {
    let mut out = String::from("\"");
    let mut chars = value.chars();
    for ch in chars.by_ref().take(CHARS) {
        out.extend(ch.escape_debug());
    }
    out.push('"');
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> Scope {
        Scope {
            workflow: Id::new("workflow").unwrap(),
            revision: 3,
            node: Id::new("read").unwrap(),
            destination: Id::new("rows").unwrap(),
        }
    }

    #[test]
    fn bounded_prefix_preserves_text_and_position() {
        let row = ["007", "", "=1+1", "Việt\r\n\"", "hidden"].map(String::from);
        let columns = ["id", "empty", "formula", "text", "tail"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                assert!(i < COLUMNS);
                (name, Scalar::Text, false)
            });
        let rows = (0..1000).map(|i| {
            assert!(i < ROWS);
            row.as_slice()
        });
        let preview = Preview::from_visible_table(scope(), columns, rows, &[true; COLUMNS]);
        let sample = preview.for_scope(&scope()).unwrap().unwrap();
        assert_eq!((sample.total_rows, sample.total_columns), (1000, 5));
        assert_eq!(
            sample.headers,
            ["\"id\"", "\"empty\"", "\"formula\"", "\"text\""]
        );
        assert_eq!(sample.rows.len(), ROWS);
        for cells in &sample.rows {
            assert_eq!(
                cells,
                &["\"007\"", "\"\"", "\"=1+1\"", "\"Việt\\r\\n\\\"\""]
            );
        }
        let prefix = "ộ".repeat(CHARS);
        assert_eq!(literal(&prefix), format!("\"{prefix}\""));
        assert_eq!(literal(&(prefix.clone() + "x")), format!("\"{prefix}\"…"));
    }

    #[test]
    fn headers_only_are_valid_and_rejection_never_shows_partial_rows() {
        let column = ("id", Scalar::Text, false);
        let preview = Preview::from_visible_table(
            scope(),
            [column].into_iter(),
            std::iter::empty(),
            &[true; COLUMNS],
        );
        let sample = preview.for_scope(&scope()).unwrap().unwrap();
        assert!(sample.rows.is_empty());
        assert_eq!(sample.headers, ["\"id\""]);
        let good = [String::from("private")];
        for rejected in [
            Preview::failed(scope()),
            Preview::from_visible_table(
                scope(),
                std::iter::empty(),
                std::iter::empty(),
                &[true; COLUMNS],
            ),
            Preview::from_visible_table(
                scope(),
                [column].into_iter(),
                [good.as_slice(), &[]].into_iter(),
                &[true; COLUMNS],
            ),
            Preview::from_visible_table(
                scope(),
                [("id", Scalar::DataTable, false)].into_iter(),
                std::iter::empty(),
                &[true; COLUMNS],
            ),
            Preview::from_visible_table(
                scope(),
                [("id", Scalar::Text, true)].into_iter(),
                std::iter::empty(),
                &[true; COLUMNS],
            ),
        ] {
            assert!(matches!(rejected.for_scope(&scope()), Some(Err(()))));
        }
    }

    #[test]
    fn stale_results_are_hidden() {
        let preview = Preview::failed(scope());
        let other = || Id::new("other").unwrap();
        for stale in [
            Scope {
                workflow: other(),
                ..scope()
            },
            Scope {
                node: other(),
                ..scope()
            },
            Scope {
                destination: other(),
                ..scope()
            },
            Scope {
                revision: 4,
                ..scope()
            },
        ] {
            assert!(preview.for_scope(&stale).is_none());
        }
    }
}
