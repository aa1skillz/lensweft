//! Focus-only navigation over the existing order of insertable Library rows.

pub(super) fn starts<G: Copy + Eq>(
    entries: impl IntoIterator<Item = (G, usize)>,
) -> Vec<(G, usize)> {
    let mut first = Vec::new();
    for (family, index) in entries {
        if !first.iter().any(|(seen, _)| *seen == family) {
            first.push((family, index));
        }
    }
    first
}

pub(super) fn landing<G: Copy + Eq>(
    families: &[(G, usize)],
    origin: Option<G>,
    backward: bool,
) -> Option<usize> {
    let total = families.len();
    if total < 2 {
        return None;
    }
    let next = match origin {
        Some(origin) => {
            let current = families.iter().position(|(family, _)| *family == origin)?;
            let offset = if backward { total - 1 } else { 1 };
            (current + offset) % total
        }
        None if backward => total - 1,
        None => 0,
    };
    Some(families[next].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_routes_keep_projection_order_and_exact_first_rows() {
        let families = starts([('c', 2), ('c', 3), ('a', 7), ('z', 11), ('a', 13)]);
        assert_eq!(families, [('c', 2), ('a', 7), ('z', 11)]);
        assert_eq!(landing(&families, None, false), Some(2));
        assert_eq!(landing(&families, None, true), Some(11));
        assert_eq!(landing(&families, Some('c'), true), Some(11));
        assert_eq!(landing(&families, Some('z'), false), Some(2));
        assert_eq!(landing(&families, Some('a'), false), Some(11));
        assert_eq!(landing(&families, Some('a'), true), Some(2));
        assert_eq!(landing(&families, Some('x'), false), None);
    }

    #[test]
    fn family_routes_refuse_empty_and_single_family_projections() {
        let empty: [(char, usize); 0] = [];
        for backward in [false, true] {
            assert_eq!(landing(&empty, None, backward), None);
            assert_eq!(landing(&[('x', 4)], None, backward), None);
            assert_eq!(landing(&[('x', 4)], Some('x'), backward), None);
        }
    }
}
