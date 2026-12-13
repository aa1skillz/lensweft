//! Synthetic, already-visible Text output only. No source resolution or publication.
use crate::read::{DataTable, Row};

impl DataTable {
    /// Borrow a bounded window of source rows. Filter *within* the window so a
    /// sparse match cannot force a scan of the rest of the snapshot. Each ID is
    /// the original zero-based position, scoped to this table (not a CSV line).
    pub(crate) fn inspect_page<'a>(
        &'a self,
        offset: usize,
        size: usize,
        filter: Option<(usize, &'a str)>,
    ) -> Option<impl Iterator<Item = (usize, &'a Row)> + 'a> {
        if let Some((column, _)) = filter {
            self.columns.get(column)?;
        }
        let page = self.rows.iter().enumerate().skip(offset).take(size);
        Some(page.filter(move |(_, row)| {
            filter.is_none_or(|(column, text)| row.cells[column].contains(text))
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::read::execute_v1;

    #[test]
    fn positions_survive_page_filter_and_selection_without_copying_cells() {
        let input = "\u{feff}z,id,note\r\n1,007,\"Đỗ\r\nA\"\r\n2,007,\r\n2,007,\r\n3,007,=1+2";
        let table = execute_v1(input.as_bytes(), || Ok(())).unwrap().unwrap();
        assert_eq!(table.columns, ["z", "id", "note"]);
        assert_eq!(table.rows.len(), 4);
        let mut matches = table.inspect_page(1, 2, Some((1, "007"))).unwrap();
        for id in [1, 2] {
            let (position, selected) = matches.next().unwrap();
            assert_eq!(position, id);
            assert!(std::ptr::eq(selected, &table.rows[id]));
            assert_eq!(selected.cells, ["2", "007", ""]);
            assert_eq!(selected.line, id + 3);
        }
        assert!(matches.next().is_none());
        assert_eq!(table.inspect_page(0, 3, Some((2, "="))).unwrap().count(), 0);
        assert_eq!(
            table.inspect_page(0, 1, Some((2, "Đỗ"))).unwrap().count(),
            1
        );
        assert!(table.inspect_page(0, 1, Some((3, ""))).is_none());
        assert_eq!(table.inspect_page(0, 0, None).unwrap().count(), 0);
        assert_eq!(table.inspect_page(usize::MAX, 1, None).unwrap().count(), 0);
        let mut all = table.inspect_page(0, 5, None).unwrap();
        assert_eq!(all.next().unwrap().1.cells, ["1", "007", "Đỗ\r\nA"]);
        assert_eq!(all.last().unwrap().1.cells, ["3", "007", "=1+2"]);
    }

    #[test]
    fn only_complete_tables_can_supply_pages() {
        let empty = execute_v1(&b"id,note\n"[..], || Ok(())).unwrap().unwrap();
        assert_eq!(empty.columns, ["id", "note"]);
        assert_eq!(empty.inspect_page(0, 1, None).unwrap().count(), 0);
        for input in ["", "id,id\n1,2", "id\n1\n2,3", "id\n1\n\"open"] {
            assert!(execute_v1(input.as_bytes(), || Ok(())).unwrap().is_err());
        }
    }
}
