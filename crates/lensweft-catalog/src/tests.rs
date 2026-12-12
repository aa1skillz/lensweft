use super::*;
use std::collections::HashSet;

#[test]
fn catalog_is_unique_sorted_and_versioned() {
    assert!(ENTRIES.windows(2).all(|w| w[0].id < w[1].id));
    let (mut actions, mut controls, mut inputs, mut outputs, mut any, mut unconfirmed) =
        (0, 0, 0, 0, 0, 0);
    for entry in ENTRIES {
        assert!(!entry.title.en.is_empty() && !entry.title.vi.is_empty() && !entry.icon.is_empty());
        let id = entry.id;
        match &entry.kind {
            Kind::Control(kind) => {
                controls += 1;
                assert_eq!(id, format!("control.{kind}"));
                assert_eq!(availability(id, None), Availability::Structural);
                assert_eq!(availability(id, Some(1)), Availability::UnknownVersion);
            }
            Kind::Action(action) => {
                actions += 1;
                assert_eq!(action.version, 1);
                assert_eq!(availability(id, Some(1)), Availability::Unsupported);
                for version in [None, Some(0), Some(2), Some(u32::MAX)] {
                    assert_eq!(
                        resolve(id, version).unwrap_err(),
                        Availability::UnknownVersion
                    );
                }
                let mut seen = HashSet::new();
                for field in action.fields {
                    let output = field.role == Role::Output;
                    assert!(seen.insert((output, field.key)));
                    if output {
                        outputs += 1
                    } else {
                        inputs += 1
                    }
                    any += usize::from(field.ty == FieldType::Any);
                    unconfirmed += usize::from(field.choices == Choices::Unconfirmed);
                    assert!(!field.role.modes().contains(&Binding::Field));
                    if field.ty == FieldType::CredentialRef {
                        assert_eq!(field.role.modes(), &[Binding::Resource, Binding::Variable]);
                    }
                }
            }
        }
    }
    assert_eq!(
        (actions, controls, inputs, outputs, any, unconfirmed),
        (152, 10, 337, 102, 5, 21)
    );
}

fn action(id: &str) -> &'static Action {
    let Kind::Action(action) = &resolve(id, Some(1)).unwrap().kind else {
        panic!()
    };
    action
}

#[test]
fn capability_is_not_an_action_and_conditions_are_adapter_specific() {
    assert_eq!(availability("file.read", Some(1)), Availability::UnknownId);
    assert!(lookup("FILE.READ_TEXT").is_none());
    let read = action("file.read_text");
    assert_eq!(read.capabilities, &["file.read"]);
    assert_eq!(read.effect, Effect::Read);
    for (id, count) in [("desktop.wait", 11), ("browser.wait", 10)] {
        let condition = action(id)
            .fields
            .iter()
            .find(|f| f.key == "condition")
            .unwrap();
        let Choices::Known(values) = condition.choices else {
            panic!()
        };
        assert_eq!(values.len(), count);
        assert_eq!(values.contains(&"window_ready"), id == "desktop.wait");
    }
}

fn ids(query: &str, locale: Locale) -> Vec<&'static str> {
    search(query, locale).into_iter().map(|e| e.id).collect()
}

#[test]
fn r3_lookup_parity() {
    for locale in [Locale::En, Locale::Vi] {
        assert!(search(" \t ", locale).is_empty());
        for entry in ENTRIES {
            assert!(std::ptr::eq(lookup(entry.id).unwrap(), entry));
            assert_eq!(ids(entry.id, locale)[0], entry.id);
            for title in [entry.title.en, entry.title.vi]
                .into_iter()
                .chain(entry.aliases.iter().copied())
            {
                assert!(ids(title, locale).contains(&entry.id));
            }
        }
        for (query, expected) in [
            ("ImageClick", "image.click"),
            ("read spreadsheet", "excel.read_file"),
            ("doc vung excel", "excel.read_range"),
            ("click button", "desktop.click"),
            ("click website", "browser.click"),
            ("VLOOKUP", "data.join"),
            ("Python", "script.python"),
            ("nhap hang doi", "queue.enqueue_many"),
            ("cho doi tuong web", "browser.wait"),
        ] {
            assert_eq!(ids(query, locale)[0], expected);
        }
        let excel = ids("doc excel", locale);
        for query in ["ĐỌC EXCEL", "  DOC   Excel ", "đo\u{323}c excel"] {
            assert_eq!(ids(query, locale), excel);
        }
        let mut first = excel[..2].to_vec();
        first.sort();
        assert_eq!(first, ["excel.read_file", "excel.read_range"]);
        let mut waits = ids("wait for element", locale);
        waits.sort();
        assert_eq!(waits, ["browser.wait", "desktop.wait"]);
    }
}
