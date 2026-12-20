// Display-only caption recovery for already admitted variable choices.
use std::collections::HashSet;

pub(super) fn distinguish<T>(choices: &mut [(T, String)], stable_id: fn(&T) -> &str) {
    if choices.len() < 2 {
        return;
    }
    let mut reserved = HashSet::with_capacity(choices.len());
    let mut repeated = HashSet::new();
    for (_, caption) in choices.iter() {
        if !reserved.insert(caption.clone()) {
            repeated.insert(caption.clone());
        }
    }
    for (id, caption) in choices {
        if !repeated.contains(caption) {
            continue;
        }
        let base = format!("{caption} · [{}]", stable_id(id));
        let mut replacement = base.clone();
        // Reserve every original caption before changing any of them: an
        // authored name may itself equal a disambiguated label.
        for suffix in 1.. {
            if reserved.insert(replacement.clone()) {
                break;
            }
            replacement = format!("{base} ({suffix})");
        }
        *caption = replacement;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_names_can_no_longer_impersonate_a_disambiguated_name() {
        let mut choices = [
            ("a".to_owned(), "Same · a".to_owned()),
            ("b".into(), "Same · b".into()),
            ("impostor".into(), "Same · a".into()),
            ("reserved".into(), "Same · a · [a]".into()),
            ("reserved_one".into(), "Same · a · [a] (1)".into()),
        ];
        assert_eq!(choices[0].1, choices[2].1);
        distinguish(&mut choices, String::as_str);
        assert_eq!(
            choices
                .each_ref()
                .map(|(id, caption)| (id.as_str(), caption.as_str())),
            [
                ("a", "Same · a · [a] (2)"),
                ("b", "Same · b"),
                ("impostor", "Same · a · [impostor]"),
                ("reserved", "Same · a · [a]"),
                ("reserved_one", "Same · a · [a] (1)"),
            ]
        );
    }

    #[test]
    fn already_distinct_labels_keep_original_bytes_and_order() {
        let before = [
            ("a".to_owned(), "  Cà phê · A  ".to_owned()),
            ("b".into(), "Some caption · [a]".into()),
        ];
        let mut after = before.clone();
        distinguish(&mut after, String::as_str);
        assert_eq!(after, before);
    }
}
