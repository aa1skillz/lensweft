#[cfg(test)]
mod heading_tests {
    use super::*;

    #[test]
    fn shortcut_positions_do_not_shift_past_hidden_or_duplicate_headings() {
        let sample = Sample::new(
            &["same"; COLS],
            &[Access::Copy, Access::Hidden, Access::Display, Access::Copy],
            &[],
        )
        .unwrap();
        let mut grid = Grid {
            sample,
            locale: Locale::Vi,
            visible: Rc::default(),
            sort: Some((2, true)),
            authored_only: false,
        };
        assert_eq!(grid.sort_shortcut(0), Some("Ctrl+1"));
        assert_eq!(grid.sort_shortcut(1), None);
        assert_eq!(grid.sort_shortcut(2), Some("Ctrl+3"));
        assert_eq!(grid.sort_shortcut(3), Some("Ctrl+4"));
        assert_eq!(grid.sort_shortcut(COLS), None);
        grid.authored_only = true;
        assert!((0..COLS).all(|col| grid.sort_shortcut(col).is_none()));
    }
}
