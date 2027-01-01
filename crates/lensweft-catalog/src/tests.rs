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
                for version in [None, Some(0), Some(2), Some(3), Some(u32::MAX)] {
                    if matches!(
                        (id, version),
                        (SYSTEM_WAIT_ID, Some(SYSTEM_WAIT_MILLISECONDS_VERSION))
                            | (SYSTEM_CONFIRM_ID, Some(SYSTEM_CONFIRM_AUTHORING_VERSION))
                            | (HTTP_REQUEST_ID, Some(HTTP_GET_VERSION | HTTP_TABLE_VERSION))
                            | (SCRIPT_JAVASCRIPT_ID, Some(SCRIPT_JAVASCRIPT_PURE_VERSION))
                            | (SCRIPT_PYTHON_ID, Some(SCRIPT_PYTHON_AUTHORING_VERSION))
                            | (FILE_RENAME_ID, Some(FILE_RENAME_AUTHORING_VERSION))
                            | (SYSTEM_REQUEST_INPUT_ID, Some(SYSTEM_REQUEST_INPUT_VERSION))
                            | (
                                DATA_EXTRACT_JSON_ID,
                                Some(DATA_EXTRACT_JSON_POINTER_VERSION)
                            )
                            | (
                                SET_VARIABLE_ID,
                                Some(SET_VARIABLE_SCALAR_VERSION | SET_VARIABLE_FORMULA_VERSION)
                            )
                            | (
                                DATA_SORT_ID
                                    | DATA_FILTER_ID
                                    | DATA_GROUP_ID
                                    | DATA_MAP_COLUMNS_ID
                                    | DATA_LOOKUP_ID,
                                Some(TYPED_TABLE_VERSION)
                            )
                            | (DATA_JOIN_ID, Some(TYPED_JOIN_VERSION | COMPARE_VERSION))
                            | (TEXT_FORMAT_ID, Some(TEXT_FORMAT_PIECES_VERSION))
                            | (DATE_NOW_ID, Some(DATE_TODAY_VERSION))
                            | (EXCEL_READ_CELL_ID, Some(EXCEL_READ_CELL_TYPED_VERSION))
                            | (EXCEL_WRITE_CELL_ID, Some(EXCEL_WRITE_CELL_TYPED_VERSION))
                            | (
                                EXCEL_SET_PRINT_AREA_ID,
                                Some(EXCEL_SET_PRINT_AREA_AUTHORING_VERSION)
                            )
                    ) {
                        assert_eq!(availability(id, version), Availability::Unsupported);
                    } else {
                        assert_eq!(
                            resolve(id, version).unwrap_err(),
                            Availability::UnknownVersion
                        );
                    }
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
        (184, 10, 402, 136, 5, 20)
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

#[test]
fn wait_milliseconds_profile_is_exact_versioned_metadata_not_a_second_offer() {
    let legacy = resolve(SYSTEM_WAIT_ID, Some(1)).unwrap();
    let millis = resolve(SYSTEM_WAIT_ID, Some(SYSTEM_WAIT_MILLISECONDS_VERSION)).unwrap();
    assert!(std::ptr::eq(lookup(SYSTEM_WAIT_ID).unwrap(), legacy));
    assert!(!std::ptr::eq(legacy, millis));
    assert_eq!(legacy.id, millis.id);
    assert_eq!(legacy.icon, millis.icon);
    assert_eq!(legacy.title.en, millis.title.en);
    assert_eq!(legacy.title.vi, millis.title.vi);
    assert_eq!(
        ids(SYSTEM_WAIT_ID, Locale::En)
            .iter()
            .filter(|&&id| id == SYSTEM_WAIT_ID)
            .count(),
        1
    );
    let Kind::Action(action) = &millis.kind else {
        panic!("expected action");
    };
    assert_eq!(action.version, 2);
    assert_eq!(action.effect, Effect::Pure);
    assert!(action.capabilities.is_empty());
    let [row] = action.fields else {
        panic!("expected exactly one directed field");
    };
    assert_eq!(
        (row.role == Role::Input, row.key, row.required),
        (true, "duration", true)
    );
    assert_eq!(row.ty, FieldType::Duration);
    assert_eq!(row.choices, Choices::Unspecified);
    assert_eq!(
        availability(SYSTEM_WAIT_ID, Some(SYSTEM_WAIT_MILLISECONDS_VERSION)),
        Availability::Unsupported
    );
}

#[test]
fn file_write_text_v1_authoring_choices_do_not_change_availability() {
    let write = action("file.write_text");
    assert_eq!(write.effect, Effect::Conditional);
    assert_eq!(write.capabilities, ["file.write"]);
    assert_eq!(
        availability("file.write_text", Some(1)),
        Availability::Unsupported
    );
    assert_eq!(availability("file.write", Some(1)), Availability::UnknownId);
    let directed: Vec<_> = write
        .fields
        .iter()
        .map(|field| {
            (
                &field.role,
                field.key,
                &field.ty,
                field.required,
                &field.choices,
            )
        })
        .collect();
    assert_eq!(
        directed,
        [
            (
                &Role::Input,
                "path",
                &FieldType::FilePath,
                true,
                &Choices::Unspecified
            ),
            (
                &Role::Input,
                "text",
                &FieldType::Text,
                true,
                &Choices::Unspecified
            ),
            (
                &Role::Input,
                "collision",
                &FieldType::Text,
                true,
                &Choices::Known(&["fail_if_exists"])
            ),
            (
                &Role::Input,
                "encoding",
                &FieldType::Text,
                false,
                &Choices::Known(&["utf-8"])
            ),
            (
                &Role::Output,
                "file",
                &FieldType::FilePath,
                true,
                &Choices::Unspecified
            ),
        ]
    );
    for id in [
        "file.copy",
        "file.move",
        "file.rename",
        "file.unzip",
        "file.zip",
    ] {
        assert!(action(id)
            .fields
            .iter()
            .any(|field| field.key == "collision" && field.choices == Choices::Unconfirmed));
    }
}

#[test]
fn confirm_v2_authoring_metadata_does_not_replace_signed_v1_or_grant_execution() {
    let default = lookup(SYSTEM_CONFIRM_ID).unwrap();
    assert!(std::ptr::eq(
        default,
        resolve(SYSTEM_CONFIRM_ID, Some(1)).unwrap()
    ));
    let v2 = resolve(SYSTEM_CONFIRM_ID, Some(SYSTEM_CONFIRM_AUTHORING_VERSION)).unwrap();
    assert!(!std::ptr::eq(default, v2));
    let Kind::Action(profile) = &v2.kind else {
        panic!("exact action");
    };
    assert_eq!(profile.version, 2);
    assert_eq!(profile.effect, Effect::Conditional);
    assert_eq!(profile.capabilities, ["user.prompt"]);
    assert_eq!(v2.group.id, "system");
    assert_eq!(v2.subgroup, "system");
    assert_eq!(v2.icon, "message");
    let [message, timeout, approved] = profile.fields else {
        panic!("three fields");
    };
    for (actual, role, key, ty) in [
        (message, Role::Input, "message", FieldType::Text),
        (timeout, Role::Input, "timeout", FieldType::Duration),
        (approved, Role::Output, "approved", FieldType::Boolean),
    ] {
        assert_eq!((&actual.role, actual.key, &actual.ty), (&role, key, &ty));
        assert!(actual.required && actual.choices == Choices::Unspecified);
    }
    assert_eq!(
        availability(SYSTEM_CONFIRM_ID, Some(2)),
        Availability::Unsupported
    );
    assert_eq!(
        ENTRIES
            .iter()
            .filter(|entry| entry.id == SYSTEM_CONFIRM_ID)
            .count(),
        1
    );
}

#[test]
fn rename_v2_authoring_only_preserves_signed_v1_descriptor() {
    let original = lookup(FILE_RENAME_ID).unwrap();
    assert!(std::ptr::eq(
        original,
        resolve(FILE_RENAME_ID, Some(1)).unwrap()
    ));
    let v2 = resolve(FILE_RENAME_ID, Some(FILE_RENAME_AUTHORING_VERSION)).unwrap();
    assert!(!std::ptr::eq(original, v2));
    let Kind::Action(profile) = &v2.kind else {
        panic!("exact action");
    };
    assert_eq!(profile.version, 2);
    assert_eq!(profile.effect, Effect::Mutation);
    assert_eq!(profile.capabilities, ["file.write", "file.delete"]);
    assert_eq!(v2.icon, original.icon);
    assert_eq!(v2.group.id, original.group.id);
    assert_eq!(v2.subgroup, original.subgroup);
    let [source, name, collision, out] = profile.fields else {
        panic!("four exact directed fields");
    };
    for (field, key, role, ty, choices) in [
        (
            source,
            "source",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            name,
            "name",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            out,
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ] {
        assert_eq!(
            (
                field.key,
                &field.role,
                &field.ty,
                field.required,
                &field.choices
            ),
            (key, &role, &ty, true, &choices)
        );
    }
    assert_eq!(
        availability(FILE_RENAME_ID, Some(2)),
        Availability::Unsupported
    );
    assert_eq!(
        availability(FILE_RENAME_ID, Some(3)),
        Availability::UnknownVersion
    );
}

#[test]
fn request_input_v2_alias_preserves_signed_v1_and_stays_unsupported() {
    let legacy = lookup(SYSTEM_REQUEST_INPUT_ID).unwrap();
    let v1 = resolve(SYSTEM_REQUEST_INPUT_ID, Some(1)).unwrap();
    let v2 = resolve(SYSTEM_REQUEST_INPUT_ID, Some(SYSTEM_REQUEST_INPUT_VERSION)).unwrap();
    assert!(std::ptr::eq(legacy, v1));
    assert!(!std::ptr::eq(v1, v2));
    assert_eq!(v1.id, "system.request_input");
    assert_eq!(v1.title.en, "Request user input");
    assert_eq!(v1.title.vi, "Yêu cầu nhập liệu");
    assert_eq!(v1.icon, "form");
    assert_eq!(v1.group.id, "system");
    assert_eq!(v1.subgroup, "system");
    assert_eq!(v1.subgroup_title, None);
    assert_eq!(v2.id, v1.id);
    assert_eq!(v2.title.en, v1.title.en);
    assert_eq!(v2.title.vi, v1.title.vi);
    assert_eq!(v2.aliases, v1.aliases);
    assert_eq!(v2.icon, v1.icon);
    assert!(std::ptr::eq(v2.group, v1.group));
    assert_eq!(v2.subgroup, v1.subgroup);
    assert_eq!(v2.subgroup_title, v1.subgroup_title);
    for locale in [Locale::En, Locale::Vi] {
        let matches: Vec<_> = search(SYSTEM_REQUEST_INPUT_ID, locale)
            .into_iter()
            .filter(|entry| entry.id == SYSTEM_REQUEST_INPUT_ID)
            .collect();
        assert!(matches!(matches.as_slice(), [entry] if std::ptr::eq(*entry, v1)));
    }

    let (Kind::Action(original), Kind::Action(profile)) = (&v1.kind, &v2.kind) else {
        panic!("expected versioned Request Input actions");
    };
    assert_eq!((original.version, profile.version), (1, 2));
    assert_eq!(original.effect, Effect::Conditional);
    assert_eq!(profile.effect, Effect::Conditional);
    assert_eq!(original.capabilities, ["user.prompt"]);
    assert_eq!(profile.capabilities, original.capabilities);
    assert!(std::ptr::eq(profile.fields, original.fields));
    let [schema, timeout, values] = profile.fields else {
        panic!("expected exactly three directed fields");
    };
    for (field, key, role, ty) in [
        (schema, "schema", Role::Input, FieldType::JSON),
        (timeout, "timeout", Role::Input, FieldType::Duration),
        (values, "values", Role::Output, FieldType::Record),
    ] {
        assert_eq!((field.key, &field.role, &field.ty), (key, &role, &ty));
        assert!(field.required && field.choices == Choices::Unspecified);
    }
    assert_eq!(
        availability(SYSTEM_REQUEST_INPUT_ID, Some(1)),
        Availability::Unsupported
    );
    assert_eq!(
        availability(SYSTEM_REQUEST_INPUT_ID, Some(2)),
        Availability::Unsupported
    );
    assert_eq!(
        resolve(SYSTEM_REQUEST_INPUT_ID, Some(3)).unwrap_err(),
        Availability::UnknownVersion
    );
}

#[test]
fn text_join_approved_row_is_exact_unique_and_discoverable_without_grant() {
    let entry = resolve(TEXT_JOIN_ID, Some(1)).unwrap();
    let Kind::Action(action) = &entry.kind else {
        panic!()
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Pure);
    assert!(action.capabilities.is_empty());
    assert_eq!(action.fields.len(), 3);
    for (role, key, ty) in [
        (Role::VariableInput, "parts", FieldType::List),
        (Role::Input, "delimiter", FieldType::Text),
        (Role::Output, "text", FieldType::Text),
    ] {
        assert!(action.fields.iter().any(|f| f.role == role
            && f.key == key
            && f.ty == ty
            && f.required
            && f.choices == Choices::Unspecified));
    }
    assert_eq!(
        availability(TEXT_JOIN_ID, Some(1)),
        Availability::Unsupported
    );
    assert_eq!(
        availability(TEXT_JOIN_ID, Some(2)),
        Availability::UnknownVersion
    );
    assert_eq!(
        ENTRIES.iter().filter(|row| row.id == TEXT_JOIN_ID).count(),
        1
    );
    for (locale, query) in [(Locale::En, "Join text"), (Locale::Vi, "Nối văn bản")] {
        assert_eq!(
            search(query, locale)
                .iter()
                .filter(|row| row.id == TEXT_JOIN_ID)
                .count(),
            1
        );
    }
}

#[test]
fn set_variable_scalar_profile_is_exact_and_versioned_without_rewriting_v1() {
    let v1 = resolve(SET_VARIABLE_ID, Some(1)).unwrap();
    let v2 = resolve(SET_VARIABLE_ID, Some(SET_VARIABLE_SCALAR_VERSION)).unwrap();
    let (Kind::Action(v1), Kind::Action(v2)) = (&v1.kind, &v2.kind) else {
        panic!("exact action rows");
    };
    assert_eq!(v1.version, 1);
    assert_eq!(v2.version, 2);
    assert_eq!(v2.effect, Effect::Pure);
    assert!(v2.capabilities.is_empty());
    assert_eq!(v2.fields.len(), 2);
    for (index, role) in [Role::Input, Role::Output].into_iter().enumerate() {
        let f = &v2.fields[index];
        assert_eq!(
            (&f.role, f.key, &f.ty, f.required),
            (&role, "value", &FieldType::Any, true)
        );
        assert_eq!(f.choices, Choices::Unspecified);
        assert!(!std::ptr::eq(&v1.fields[index], f));
    }
    assert_eq!(
        availability(SET_VARIABLE_ID, Some(2)),
        Availability::Unsupported
    );
    let Kind::Action(v3) = &resolve(SET_VARIABLE_ID, Some(3)).unwrap().kind else {
        panic!("an action");
    };
    let fields = v3
        .fields
        .iter()
        .map(|f| (&f.role, f.key, &f.ty, f.required));
    assert!(fields.eq([
        (&Role::Input, "formula", &FieldType::JSON, true),
        (&Role::Output, "value", &FieldType::Any, true),
    ]));
    assert_eq!((&v3.effect, v3.version), (&Effect::Pure, 3));
    assert_eq!(
        availability(SET_VARIABLE_ID, Some(4)),
        Availability::UnknownVersion
    );
}

#[test]
fn extract_json_pointer_v2_has_distinct_directed_field_identity_without_replacing_v1() {
    let old = resolve(DATA_EXTRACT_JSON_ID, Some(1)).unwrap();
    let new = resolve(
        DATA_EXTRACT_JSON_ID,
        Some(DATA_EXTRACT_JSON_POINTER_VERSION),
    )
    .unwrap();
    let (Kind::Action(old), Kind::Action(new)) = (&old.kind, &new.kind) else {
        panic!()
    };
    assert_eq!((old.version, new.version), (1, 2));
    assert_eq!(old.effect, Effect::Pure);
    assert_eq!(new.effect, Effect::Pure);
    assert!(old.capabilities.is_empty() && new.capabilities.is_empty());
    assert_eq!(old.fields.len(), 3);
    assert_eq!(new.fields.len(), 3);
    for (prior, current) in old.fields.iter().zip(new.fields) {
        assert!(!std::ptr::eq(prior, current));
        assert_eq!(
            (
                &prior.role,
                prior.key,
                &prior.ty,
                prior.required,
                &prior.choices
            ),
            (
                &current.role,
                current.key,
                &current.ty,
                current.required,
                &current.choices
            )
        );
    }
    assert_eq!(
        availability(DATA_EXTRACT_JSON_ID, Some(1)),
        Availability::Unsupported
    );
    assert_eq!(
        availability(DATA_EXTRACT_JSON_ID, Some(2)),
        Availability::Unsupported
    );
    assert_eq!(
        availability(DATA_EXTRACT_JSON_ID, Some(3)),
        Availability::UnknownVersion
    );
}

/// Version 2 differs from version 1 only in what its settings hold.
#[test]
fn typed_table_steps_have_the_fields_of_version_1() {
    for id in [DATA_SORT_ID, DATA_FILTER_ID] {
        let actions = [1, TYPED_TABLE_VERSION].map(|version| {
            let entry = resolve(id, Some(version)).unwrap();
            assert_eq!(entry.id, id);
            let Kind::Action(action) = &entry.kind else {
                panic!("an action")
            };
            assert_eq!(action.version, version);
            assert_eq!(action.effect, Effect::Pure);
            assert!(action.capabilities.is_empty());
            action
        });
        assert!(std::ptr::eq(actions[0].fields, actions[1].fields));
    }
}

#[test]
fn python_source_is_arbitrary_and_grants_nothing() {
    let legacy = action(SCRIPT_PYTHON_ID);
    assert_eq!(legacy.fields[0].ty, FieldType::ScriptRef);
    let Kind::Action(source) = &resolve(SCRIPT_PYTHON_ID, Some(2)).unwrap().kind else {
        panic!("expected action");
    };
    assert_eq!(source.version, 2);
    for profile in [legacy, source] {
        assert_eq!(profile.effect, Effect::Arbitrary);
        assert_eq!(profile.capabilities, &["script.python"]);
        assert_eq!(
            availability(SCRIPT_PYTHON_ID, Some(profile.version)),
            Availability::Unsupported
        );
    }
    assert_eq!(source.fields.len(), 2);
    assert_eq!(source.fields[0].ty, FieldType::JSON);
    assert!(!source.fields[1].required);
}

#[test]
fn form_choices_are_exact_text_inputs_and_preserve_the_adapter_contract() {
    let mut identities = HashSet::new();
    for &(id, version, key, values) in form_choices::FORM_CHOICES {
        assert!(identities.insert((id, version, key)));
        assert!(!values.is_empty() && values.iter().all(|value| !value.is_empty()));
        assert_eq!(form_input_choices(id, version, key), Some(values));
        let Kind::Action(action) = &resolve(id, Some(version)).unwrap().kind else {
            panic!("expected an action")
        };
        let field = action.fields.iter().find(|field| field.key == key).unwrap();
        assert_eq!(field.role, Role::Input);
        assert_eq!(field.ty, FieldType::Text);
        assert_eq!(
            field.choices,
            if key == "collision" {
                Choices::Unconfirmed
            } else {
                Choices::Unspecified
            }
        );
    }
    assert_eq!(form_input_choices("file.rename", 1, "collision"), None);
    assert_eq!(form_input_choices("date.add", 2, "unit"), None);
    assert_eq!(form_input_choices("date.add", 1, "date"), None);
    assert_eq!(
        form_input_choices("date.compare", 1, "operator"),
        Some(NUMBER_COMPARE_OPERATORS)
    );
}
