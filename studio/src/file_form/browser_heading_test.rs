use super::*;

#[test]
fn browser_target_actions_have_fixed_picker_identity() {
    for id in [
        crate::catalog::BROWSER_WAIT_ID,
        crate::catalog::BROWSER_GET_TEXT_ID,
        crate::catalog::BROWSER_EXTRACT_TABLE_ID,
    ] {
        let entry = crate::catalog::registered_entry(id, 1).expect("browser entry");
        assert_eq!(
            browser_picker_action_title(entry, Locale::En),
            Some(Locale::En.label(entry.title).to_owned())
        );
    }
}

#[test]
fn unrelated_actions_are_not_browser_picker_headings() {
    for id in ["file.read", "text.replace", crate::catalog::LOG.id] {
        let entry = crate::catalog::registered_entry(id, 1);
        assert!(entry.is_none_or(|entry| browser_picker_action_title(entry, Locale::En).is_none()));
    }
}
