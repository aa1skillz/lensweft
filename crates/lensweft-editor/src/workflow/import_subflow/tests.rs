use super::{catalog, effects::effects, ImportEffect, ImportSubflowError, Kind};

#[test]
fn every_catalog_action_profile_has_an_exact_import_classification() {
    // Current legacy and alternate versions all lie in this range. Also
    // include the declared catalogue version for any later action.
    for entry in catalog::ENTRIES {
        let primary = match &entry.kind {
            Kind::Action(action) => action.version,
            Kind::Control(_) => continue,
        };
        for version in (1..=255).chain([primary]) {
            if catalog::resolve(entry.id, Some(version)).is_ok() {
                effects(entry.id, version).unwrap_or_else(|_| panic!("{}@{version}", entry.id));
            }
        }
    }
    assert_eq!(
        effects("script.javascript", 4),
        Err(ImportSubflowError::UnclassifiedAction)
    );
    assert_eq!(
        effects("unknown.example", 1),
        Err(ImportSubflowError::UnclassifiedAction)
    );
}

#[test]
fn script_delete_and_program_effects_are_distinguished() {
    use ImportEffect::*;

    assert_eq!(effects("script.javascript", 2).unwrap(), [RunJavaScript]);
    assert_eq!(effects("script.python", 2).unwrap(), [RunPython]);
    assert_eq!(effects("file.delete", 1).unwrap(), [DeleteFiles]);
    assert_eq!(
        effects("file.move", 1).unwrap(),
        [ReadFiles, WriteFiles, DeleteFiles]
    );
    assert_eq!(effects("desktop.launch", 1).unwrap(), [StartProgram]);
    assert_eq!(effects("desktop.click", 1).unwrap(), [ControlDesktop]);
}
