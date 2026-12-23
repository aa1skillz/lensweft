//! Search over canonical choices already admitted by an existing typed form.
//! This is display/selection only, not a second declaration or binding validator.

use crate::catalog::fold_search;

const MAX_QUERY_BYTES: usize = 256;

/// Preserve original row order. None refuses an oversized UTF-8 query without
/// truncation or choosing anything. IDs never pass through the folded captions.
pub(in crate::studio) fn matching_indices<T>(
    query: &str,
    eligible: &[(T, String)],
    stable_id: fn(&T) -> &str,
) -> Option<Vec<usize>> {
    if query.len() > MAX_QUERY_BYTES {
        return None;
    }
    let folded = fold_search(query);
    let tokens: Vec<_> = folded.split_whitespace().collect();
    if tokens.is_empty() {
        return Some((0..eligible.len()).collect());
    }
    Some(
        eligible
            .iter()
            .enumerate()
            .filter_map(|(index, (id, label))| {
                let id = fold_search(stable_id(id));
                let label = fold_search(label);
                tokens
                    .iter()
                    .all(|token| id.contains(*token) || label.contains(*token))
                    .then_some(index)
            })
            .collect(),
    )
}

/// Navigation is an explicit gesture; filtering itself never calls this.
pub(super) fn next_match(filtered: &[usize], current: Option<usize>) -> Option<usize> {
    filtered
        .iter()
        .copied()
        .find(|index| current.is_none_or(|current| *index > current))
        .or_else(|| filtered.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> [(String, String); 4] {
        [
            ("out_a".into(), "Dữ liệu · A".into()),
            ("out_b".into(), "Dư\u{303} liê\u{323}u · B".into()),
            ("evidence".into(), "Approved evidence".into()),
            ("stable_result".into(), "Dữ liệu · A".into()),
        ]
    }

    #[test]
    fn bilingual_labels_and_exact_ids_filter_original_order_without_merging_aliases() {
        let rows = choices();
        assert_eq!(
            matching_indices("  DU LIEU ", &rows, String::as_str),
            Some(vec![0, 1, 3])
        );
        assert_eq!(
            matching_indices("du lieu out_b", &rows, String::as_str),
            Some(vec![1])
        );
        assert_eq!(
            matching_indices("STABLE_RESULT", &rows, String::as_str),
            Some(vec![3])
        );
        assert_eq!(
            matching_indices("app evidence", &rows, String::as_str),
            Some(vec![2])
        );
        assert_eq!(
            matching_indices("wrong_scope", &rows, String::as_str),
            Some(vec![])
        );
        assert_eq!(
            matching_indices("   ", &rows, String::as_str),
            Some(vec![0, 1, 2, 3])
        );
        assert_eq!(
            matching_indices(&"é".repeat(128), &rows, String::as_str),
            Some(vec![])
        );
        assert_eq!(
            matching_indices(&"é".repeat(129), &rows, String::as_str),
            None
        );
    }

    #[test]
    fn only_explicit_navigation_wraps_between_matches_without_unset() {
        assert_eq!(next_match(&[], Some(0)), None);
        assert_eq!(next_match(&[0, 1, 3], None), Some(0));
        assert_eq!(next_match(&[0, 1, 3], Some(0)), Some(1));
        assert_eq!(next_match(&[0, 1, 3], Some(2)), Some(3));
        assert_eq!(next_match(&[0, 1, 3], Some(3)), Some(0));
        assert_eq!(next_match(&[1], Some(1)), Some(1));
    }
}
