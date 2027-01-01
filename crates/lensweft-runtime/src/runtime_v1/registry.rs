//! Exact runtime profiles. Catalog membership alone never admits an action.
#[derive(Clone, Copy)]
pub(super) enum Family {
    SetText,
    SetScalar,
    /// See `lensweft_editor::formula`.
    Formula,
    Scalar,
    Date,
    DateDerived,
    DateParse,
    DateFormat,
    Extract,
    List,
    Join,
    FormatText,
    /// See `lensweft_editor::recipe`.
    Recipe,
    Text,
    Structured,
    Compare,
    Transform,
    Table,
    Read,
    Log,
    Wait,
    /// Asks the person. See `ask`.
    Confirm,
    /// Asks a server. See `web`.
    Web,
    /// Runs code of the person that has no rights. See `script`.
    Script,
    Business,
}

use lensweft_editor::recipe;
use Family::*;

const REGISTRY: &[(&str, u32, Family)] = &[
    ("system.log", 1, Log),
    ("system.wait", 1, Wait),
    (
        "system.wait",
        lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
        Wait,
    ),
    (
        "system.confirm",
        lensweft_catalog::SYSTEM_CONFIRM_AUTHORING_VERSION,
        Confirm,
    ),
    (
        lensweft_catalog::HTTP_REQUEST_ID,
        lensweft_catalog::HTTP_GET_VERSION,
        Web,
    ),
    (
        lensweft_catalog::HTTP_REQUEST_ID,
        lensweft_catalog::HTTP_TABLE_VERSION,
        Web,
    ),
    (
        lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
        lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION,
        Script,
    ),
    ("queue.raise_business", 1, Business),
    ("var.set", 1, SetText),
    ("var.set", 2, SetScalar),
    ("var.set", 3, Formula),
    ("boolean.and", 1, Scalar),
    ("boolean.or", 1, Scalar),
    ("boolean.not", 1, Scalar),
    ("number.add", 1, Scalar),
    ("number.subtract", 1, Scalar),
    ("number.multiply", 1, Scalar),
    ("number.divide", 1, Scalar),
    ("number.remainder", 1, Scalar),
    ("number.abs", 1, Scalar),
    ("number.min", 1, Scalar),
    ("number.max", 1, Scalar),
    ("number.negate", 1, Scalar),
    ("number.clamp", 1, Scalar),
    ("number.compare", 1, Scalar),
    ("date.add", 1, Date),
    ("date.boundary", 1, Date),
    ("date.parse", 1, DateParse),
    ("date.format", 1, DateFormat),
    ("date.compare", 1, DateDerived),
    ("date.difference", 1, DateDerived),
    ("date.components", 1, DateDerived),
    ("date.weekday", 1, DateDerived),
    ("data.parse_json", 1, Structured),
    ("data.extract_json", 2, Extract),
    ("list.length", 1, List),
    ("list.get", 1, List),
    ("list.contains", 1, List),
    ("list.slice", 1, List),
    ("list.reverse", 1, List),
    ("text.join", 1, Join),
    ("text.format", 1, FormatText),
    ("text.trim", 1, Text),
    ("text.replace", 1, Text),
    ("text.sanitize_filename", 1, Text),
    ("text.split", 1, Structured),
    ("text.regex", 1, Structured),
    ("text.compare", 1, Compare),
    ("text.case", 1, Transform),
    ("text.length", 1, Transform),
    ("data.filter", 1, Table),
    ("data.filter", 2, Table),
    ("data.validate", 1, Table),
    ("data.sort", 1, Table),
    ("data.sort", 2, Table),
    ("data.group", 1, Table),
    ("data.group", 2, Table),
    ("data.map_columns", 2, Table),
    ("data.lookup", 2, Table),
    ("data.deduplicate", 1, Table),
    ("data.join", 1, Table),
    ("data.join", 2, Table),
    ("data.join", 3, Table),
    ("csv.read", 1, Read),
    ("excel.read_file", 1, Read),
    ("file.read_text", 1, Read),
    ("file.checksum", 1, Read),
    ("file.info", 1, Read),
    ("file.exists", 1, Read),
    ("file.list", 1, Read),
];

pub(super) fn resolve(id: &str, version: u32) -> Option<Family> {
    REGISTRY
        .iter()
        .find(|&&(key, v, _)| (key, v) == (id, version))
        .map(|&(_, _, family)| family)
        .or_else(|| recipe::find(id, version).map(|_| Recipe))
}

/// Whether this version can run this exact action profile: the one answer for
/// every caller. Admission of a run still requires a pinned document, valid
/// bindings, available inputs, budget, and for a read step the user's grant.
pub fn is_supported(id: &str, version: u32) -> bool {
    resolve(id, version).is_some()
}

/// Whether a run of this profile also needs something only the host can give:
/// a file or folder the user confirmed, the column names behind saved
/// identities, the day of today, a person to ask, a server the user confirmed, or
/// a runner of scripts. `run_with` accepts them.
pub fn needs_host(id: &str, version: u32) -> bool {
    match resolve(id, version) {
        Some(Recipe) => {
            recipe::find(id, version).is_some_and(|one| one.needs != recipe::Needs::Nothing)
        }
        family => matches!(
            family,
            Some(Table | Read | Confirm | Web | Formula | Script)
        ),
    }
}

/// Whether this step asks the person. A host without `Host::person` must not
/// offer it as a step that runs.
pub fn needs_person(id: &str, version: u32) -> bool {
    matches!(resolve(id, version), Some(Confirm))
}

/// Whether this step asks a server. A host without `Host::web` must not offer it
/// as a step that runs.
pub fn needs_web(id: &str, version: u32) -> bool {
    matches!(resolve(id, version), Some(Web))
}

/// Whether this step runs a script. A host without `Host::script` must not offer it
/// as a step that runs.
pub fn needs_script(id: &str, version: u32) -> bool {
    matches!(resolve(id, version), Some(Script))
}

/// A separate, consent-only host. Keep it out of the Studio support
/// registry until the form and explicit per-run confirmation are wired.
pub fn needs_python(id: &str, version: u32) -> bool {
    (id, version) == lensweft_editor::script::PYTHON_STEP
}

/// Whether some saved values of this profile are refused by name.
pub(super) fn has_limited_options(id: &str, version: u32) -> bool {
    matches!(
        resolve(id, version),
        Some(DateParse | DateFormat | Read | Wait | Web)
    )
}

/// Whether the run plan interprets this control itself. The same limits apply.
pub fn is_supported_control(id: &str) -> bool {
    matches!(
        id,
        "control.if" | "control.for_each" | "control.break" | "control.continue" | "control.stop"
    )
}

#[test]
fn supported_controls_are_exact_catalog_controls_and_never_actions() {
    use lensweft_catalog::{Kind, ENTRIES};
    let supported: Vec<_> = ENTRIES
        .iter()
        .filter(|entry| is_supported_control(entry.id))
        .inspect(|entry| assert!(matches!(entry.kind, Kind::Control(_))))
        .map(|entry| entry.id)
        .collect();
    assert_eq!(
        supported,
        [
            "control.break",
            "control.continue",
            "control.for_each",
            "control.if",
            "control.stop"
        ]
    );
    assert!(!supported.iter().any(|id| is_supported(id, 1)));
}

#[test]
fn support_is_exact_unique_and_reads_need_only_the_file_read_capability() {
    use lensweft_catalog::{Effect, Kind, ENTRIES};
    let mut profiles = std::collections::HashSet::new();
    let recipes = recipe::all().map(|one| (one.id, one.version, Recipe));
    for (id, version, family) in REGISTRY.iter().copied().chain(recipes) {
        assert!(profiles.insert((id, version)));
        let Kind::Action(action) = &lensweft_catalog::resolve(id, Some(version)).unwrap().kind
        else {
            panic!("expected action {id}");
        };
        if matches!(family, Read) {
            assert_eq!(action.effect, Effect::Read);
            assert_eq!(action.capabilities, ["file.read"]);
        } else if matches!(family, Web) {
            assert_eq!(action.effect, Effect::Read);
            assert_eq!(action.capabilities, ["network.request"]);
        } else if matches!(family, Confirm) {
            assert_eq!(action.effect, Effect::Conditional);
            assert_eq!(action.capabilities, ["user.prompt"]);
        } else {
            assert_eq!(
                action.effect,
                match family {
                    Log => Effect::Conditional,
                    Recipe if needs_host(id, version) => Effect::Read,
                    _ => Effect::Pure,
                }
            );
            assert!(action.capabilities.is_empty());
        }
        assert!(is_supported(id, version));
    }
    for entry in ENTRIES {
        for version in [0, 1, 2, 3, u32::MAX] {
            assert_eq!(
                is_supported(entry.id, version),
                profiles.contains(&(entry.id, version))
            );
        }
    }
    assert!(!is_supported("Text.trim", 1));
}
