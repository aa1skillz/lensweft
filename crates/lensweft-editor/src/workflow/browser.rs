//! Exact, offline Browser v1 authoring. No driver, process, network or handle exists here.

use std::collections::{hash_map::Entry, HashMap};

use lensweft_catalog::{self as catalog, Choices, Effect, Field, FieldType, Kind, Role};

use crate::{
    Action, Bindings, EditError, EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope,
    Variable,
};

pub const LAUNCH_ID: &str = "browser.launch";
pub const NAVIGATE_ID: &str = "browser.navigate";
pub const WAIT_ID: &str = "browser.wait";
pub const GET_TEXT_ID: &str = "browser.get_text";
pub const EXTRACT_TABLE_ID: &str = "browser.extract_table";
pub const CLOSE_ID: &str = "browser.close";
pub const VERSION: u32 = 1;

const ACTIONS: [&str; 6] = [
    LAUNCH_ID,
    NAVIGATE_ID,
    WAIT_ID,
    GET_TEXT_ID,
    EXTRACT_TABLE_ID,
    CLOSE_ID,
];

pub(crate) fn is_exact_session_field(field: &Field) -> bool {
    ACTIONS
        .iter()
        .filter_map(|id| fields(id, VERSION))
        .flatten()
        .any(|candidate| {
            candidate.ty == FieldType::BrowserSession && std::ptr::eq(candidate, field)
        })
}

const CONDITIONS: &[&str] = &[
    "exists",
    "absent",
    "visible",
    "hidden",
    "enabled",
    "editable",
    "stable",
    "receives_input",
    "value_equals",
    "text_contains",
];
const MAX_TARGET_BYTES: usize = 4096;
const MAX_TARGET_PART: usize = 256;
const MAX_ORIGIN: usize = 512;
const MAX_URL: usize = 2048;
const MAX_PROFILE: usize = 128;

// Deliberately narrow offline grammar. No URL normalization, userinfo,
// query, fragment, encoded delimiters or arbitrary driver identifiers.
fn valid_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    let host = match authority.split_once(':') {
        Some((host, port))
            if port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|value| value > 0) =>
        {
            host
        }
        Some(_) => return false,
        None => authority,
    };
    origin.len() <= MAX_ORIGIN
        && host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && (host
            .rsplit('.')
            .next()
            .is_some_and(|label| label.bytes().any(|b| b.is_ascii_alphabetic()))
            || host.parse::<std::net::Ipv4Addr>().is_ok())
}

// Compare credential markers without case or separator distinctions.
// Keep the authored path intact for serialization.
fn credential_marker(part: &str) -> bool {
    let folded = part.replace(['-', '_', '.', '~'], "").to_ascii_lowercase();
    ["token", "apikey", "password", "secret", "credential"]
        .iter()
        .any(|marker| folded.contains(marker))
}

fn navigation_origin(url: &str) -> Option<&str> {
    let authority = url.strip_prefix("https://")?;
    let (host, path) = authority.split_once('/').unwrap_or((authority, ""));
    let origin = &url[.."https://".len() + host.len()];
    (url.len() <= MAX_URL
        && valid_origin(origin)
        && path.split('/').all(|part| {
            !matches!(part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
                && !credential_marker(part)
        }))
    .then_some(origin)
}

/// A bounded locator with no CSS/XPath or arbitrary selector escape hatch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Locator {
    TestId(String),
    RoleName { role: String, name: String },
    Text(String),
}

impl Locator {
    fn valid_part(value: &str) -> bool {
        !value.is_empty() && value.len() <= MAX_TARGET_PART && !value.chars().any(char::is_control)
    }

    fn validate(&self) -> bool {
        match self {
            Self::TestId(value) | Self::Text(value) => Self::valid_part(value),
            Self::RoleName { role, name } => Self::valid_part(role) && Self::valid_part(name),
        }
    }
}

/// Stable, typed page target. Origin, tab and frame are authored identities,
/// never driver handles or live DOM references.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetRef {
    pub origin: String,
    pub tab: String,
    pub frame: Option<String>,
    pub locator: Locator,
}

impl TargetRef {
    pub fn new(
        origin: String,
        tab: String,
        frame: Option<String>,
        locator: Locator,
    ) -> Option<Self> {
        let value = Self {
            origin,
            tab,
            frame,
            locator,
        };
        value.is_valid().then_some(value)
    }

    pub fn is_valid(&self) -> bool {
        valid_origin(&self.origin)
            && Id::new(&self.tab).is_ok()
            && self
                .frame
                .as_ref()
                .is_none_or(|frame| frame != &self.tab && Id::new(frame).is_ok())
            && self.locator.validate()
            && self.wire_bytes() <= MAX_TARGET_BYTES
    }

    fn wire_bytes(&self) -> usize {
        self.origin.len()
            + self.tab.len()
            + self.frame.as_ref().map_or(0, String::len)
            + match &self.locator {
                Locator::TestId(value) | Locator::Text(value) => value.len(),
                Locator::RoleName { role, name } => role.len() + name.len(),
            }
    }

    pub(crate) fn to_value(&self) -> serde_json::Value {
        let locator = match &self.locator {
            Locator::TestId(value) => serde_json::json!({"kind":"test_id","value":value}),
            Locator::RoleName { role, name } => {
                serde_json::json!({"kind":"role_name","role":role,"name":name})
            }
            Locator::Text(value) => serde_json::json!({"kind":"text","value":value}),
        };
        serde_json::json!({"origin":self.origin,"tab":self.tab,"frame":self.frame,"locator":locator})
    }

    pub(crate) fn from_value(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        let origin = object.get("origin")?.as_str()?.to_owned();
        let tab = object.get("tab")?.as_str()?.to_owned();
        let frame = match object.get("frame")? {
            serde_json::Value::Null => None,
            serde_json::Value::String(value) => Some(value.clone()),
            _ => return None,
        };
        let locator = object.get("locator")?.as_object()?;
        let locator = match locator.get("kind")?.as_str()? {
            "test_id" => Locator::TestId(locator.get("value")?.as_str()?.to_owned()),
            "text" => Locator::Text(locator.get("value")?.as_str()?.to_owned()),
            "role_name" => Locator::RoleName {
                role: locator.get("role")?.as_str()?.to_owned(),
                name: locator.get("name")?.as_str()?.to_owned(),
            },
            _ => return None,
        };
        let target = Self::new(origin, tab, frame, locator)?;
        (target.to_value() == *value).then_some(target)
    }
}

type DirectedField = (&'static str, Role, FieldType, bool);

fn expected(id: &str) -> (&'static [DirectedField], Effect, &'static [&'static str]) {
    match id {
        LAUNCH_ID => (
            &[
                ("profile", Role::Input, FieldType::Text, true),
                ("headless", Role::Input, FieldType::Boolean, true),
                ("session", Role::Output, FieldType::BrowserSession, true),
            ],
            Effect::Conditional,
            &["browser.session"],
        ),
        NAVIGATE_ID => (
            &[
                (
                    "session",
                    Role::VariableInput,
                    FieldType::BrowserSession,
                    true,
                ),
                ("url", Role::Input, FieldType::Text, true),
            ],
            Effect::Mutation,
            &["browser.navigate"],
        ),
        WAIT_ID => (
            &[
                (
                    "session",
                    Role::VariableInput,
                    FieldType::BrowserSession,
                    true,
                ),
                ("target", Role::Input, FieldType::TargetRef, true),
                ("timeout", Role::Input, FieldType::Duration, true),
                ("condition", Role::Input, FieldType::Text, false),
                ("expected", Role::Input, FieldType::Text, false),
                ("stable_ms", Role::Input, FieldType::Duration, false),
            ],
            Effect::Read,
            &["browser.inspect"],
        ),
        GET_TEXT_ID => (
            &[
                (
                    "session",
                    Role::VariableInput,
                    FieldType::BrowserSession,
                    true,
                ),
                ("target", Role::Input, FieldType::TargetRef, true),
                ("text", Role::Output, FieldType::Text, true),
            ],
            Effect::Read,
            &["browser.inspect"],
        ),
        EXTRACT_TABLE_ID => (
            &[
                (
                    "session",
                    Role::VariableInput,
                    FieldType::BrowserSession,
                    true,
                ),
                ("target", Role::Input, FieldType::TargetRef, true),
                ("table", Role::Output, FieldType::DataTable, true),
            ],
            Effect::Read,
            &["browser.inspect"],
        ),
        CLOSE_ID => (
            &[(
                "session",
                Role::VariableInput,
                FieldType::BrowserSession,
                true,
            )],
            Effect::Conditional,
            &["browser.session"],
        ),
        _ => (&[], Effect::Pure, &[]),
    }
}

pub fn fields(id: &str, version: u32) -> Option<&'static [Field]> {
    if version != VERSION || !ACTIONS.contains(&id) {
        return None;
    }
    let entry = catalog::resolve(id, Some(version)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    let (expected, effect, capabilities) = expected(id);
    (entry.id == id
        && action.version == version
        && action.effect == effect
        && action.capabilities == capabilities
        && action.fields.len() == expected.len()
        && action
            .fields
            .iter()
            .zip(expected)
            .all(|(field, (key, role, ty, required))| {
                field.key == *key
                    && field.role == *role
                    && field.ty == *ty
                    && field.required == *required
                    && field.choices
                        == if id == WAIT_ID && *key == "condition" {
                            Choices::Known(CONDITIONS)
                        } else {
                            Choices::Unspecified
                        }
            }))
    .then_some(action.fields)
}

pub fn is_profile(id: &str, version: u32) -> bool {
    fields(id, version).is_some()
}

fn text_input(bindings: &Bindings, key: &str, max: usize) -> Result<(), EditError> {
    match bindings.inputs.get(key) {
        Some(Input::Text(value))
            if !value.trim().is_empty()
                && value.len() <= max
                && !value.chars().any(char::is_control) =>
        {
            Ok(())
        }
        _ => Err(EditError::InvalidBinding),
    }
}

fn session_input(bindings: &Bindings) -> Result<&Id, EditError> {
    match bindings.inputs.get("session") {
        Some(Input::Variable(id)) => Ok(id),
        _ => Err(EditError::InvalidBinding),
    }
}

fn duration_ms(input: Option<&Input>, max: u32) -> Result<u32, EditError> {
    let Some(Input::Duration(value)) = input else {
        return Err(EditError::InvalidBinding);
    };
    value
        .as_wire()
        .parse::<u32>()
        .ok()
        .filter(|ms| value.is_unitless() && (1..=max).contains(ms))
        .ok_or(EditError::InvalidBinding)
}

pub(crate) fn validate_binding_shape(
    id: &str,
    version: u32,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let fields = fields(id, version).ok_or(EditError::InvalidBinding)?;
    if bindings.inputs.keys().any(|key| {
        !fields
            .iter()
            .any(|field| field.role != Role::Output && field.key == key)
    }) {
        return Err(EditError::InvalidBinding);
    }
    match id {
        LAUNCH_ID
            if bindings.inputs.len() == 2
                && bindings.outputs.len() == 1
                && bindings.outputs.contains_key("session") =>
        {
            text_input(bindings, "profile", MAX_PROFILE)?;
            matches!(bindings.inputs.get("headless"), Some(Input::Boolean(_)))
                .then_some(())
                .ok_or(EditError::InvalidBinding)
        }
        NAVIGATE_ID if bindings.inputs.len() == 2 && bindings.outputs.is_empty() => {
            session_input(bindings)?;
            match bindings.inputs.get("url") {
                Some(Input::Text(url)) if navigation_origin(url).is_some() => Ok(()),
                _ => Err(EditError::InvalidBinding),
            }
        }
        WAIT_ID if (3..=6).contains(&bindings.inputs.len()) && bindings.outputs.is_empty() => {
            session_input(bindings)?;
            if !matches!(bindings.inputs.get("target"), Some(Input::TargetRef(target)) if target.is_valid())
            {
                return Err(EditError::InvalidBinding);
            }
            // Same upper bounds as lensweft-wait Deadline and WaitPolicy.
            let timeout = duration_ms(bindings.inputs.get("timeout"), 3_600_000)?;
            if let Some(stable) = bindings.inputs.get("stable_ms") {
                duration_ms(Some(stable), timeout.min(60_000))?;
            }
            let needs_expected = match bindings.inputs.get("condition") {
                None => false,
                Some(Input::Text(condition)) if CONDITIONS.contains(&condition.as_str()) => {
                    matches!(condition.as_str(), "value_equals" | "text_contains")
                }
                _ => return Err(EditError::InvalidBinding),
            };
            if needs_expected {
                text_input(bindings, "expected", MAX_TARGET_PART)?;
            } else if bindings.inputs.contains_key("expected") {
                return Err(EditError::InvalidBinding);
            }
            Ok(())
        }
        GET_TEXT_ID
            if bindings.inputs.len() == 2
                && bindings.outputs.len() == 1
                && bindings.outputs.contains_key("text") =>
        {
            session_input(bindings)?;
            if !matches!(bindings.inputs.get("target"), Some(Input::TargetRef(target)) if target.is_valid())
            {
                return Err(EditError::InvalidBinding);
            }
            Ok(())
        }
        EXTRACT_TABLE_ID
            if bindings.inputs.len() == 2
                && bindings.outputs.len() == 1
                && bindings.outputs.contains_key("table") =>
        {
            session_input(bindings)?;
            if !matches!(bindings.inputs.get("target"), Some(Input::TargetRef(target)) if target.is_valid())
            {
                return Err(EditError::InvalidBinding);
            }
            Ok(())
        }
        CLOSE_ID if bindings.inputs.len() == 1 && bindings.outputs.is_empty() => {
            session_input(bindings).map(|_| ())
        }
        _ => Err(EditError::InvalidBinding),
    }
}

pub(crate) fn validate_bindings(
    id: &str,
    version: u32,
    bindings: &Bindings,
    variables: &[Variable],
) -> Result<(), EditError> {
    validate_binding_shape(id, version, bindings)?;
    let session = if id == LAUNCH_ID {
        bindings
            .outputs
            .get("session")
            .ok_or(EditError::InvalidBinding)?
    } else {
        session_input(bindings)?
    };
    let mut matching = variables.iter().filter(|variable| &variable.id == session);
    let variable = matching.next().ok_or(EditError::InvalidBinding)?;
    if matching.next().is_some()
        || variable.ty != Scalar::BrowserSession
        || variable.scope != Scope::Local
    {
        return Err(EditError::InvalidScope);
    }
    for (key, ty) in [("text", Scalar::Text), ("table", Scalar::DataTable)] {
        if let Some(id) = bindings.outputs.get(key) {
            let var = variables
                .iter()
                .find(|v| &v.id == id)
                .ok_or(EditError::InvalidScope)?;
            if var.ty != ty || !matches!(var.scope, Scope::Local | Scope::Output) {
                return Err(EditError::InvalidScope);
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BrowserSessionIssue {
    InvalidBindings { node: Id },
    InvalidDeclaration { node: Id },
    NestedStep { node: Id },
    MissingPriorLaunch { node: Id, session: Id },
    DuplicateLaunch { node: Id, session: Id },
    UseAfterClose { node: Id, session: Id },
    DuplicateClose { node: Id, session: Id },
}
impl BrowserSessionIssue {
    fn edit_error(self) -> EditError {
        match self {
            Self::InvalidDeclaration { .. } | Self::NestedStep { .. } => EditError::InvalidScope,
            _ => EditError::InvalidBinding,
        }
    }
}

pub fn check_browser_sessions(
    document: &crate::WorkflowDocument,
) -> Result<(), BrowserSessionIssue> {
    let mut state = HashMap::<Id, bool>::new();
    let mut tabs = HashMap::new();
    let mut frames = HashMap::new();
    let mut origins = HashMap::new();
    for node in document.body() {
        let crate::Node::Action { id, action } = node else {
            if let Some(nested) = crate::all_nodes(std::slice::from_ref(node)).skip(1)
                .find(|n| matches!(n, crate::Node::Action { action, .. } if action.id().starts_with("browser.")))
            {
                return Err(BrowserSessionIssue::NestedStep { node: nested.id().clone() });
            }
            continue;
        };
        if !is_profile(action.id(), action.version()) {
            continue;
        }
        let crate::Action::Catalog(action) = action else {
            return Err(BrowserSessionIssue::InvalidBindings { node: id.clone() });
        };
        validate_bindings(
            action.id,
            action.version,
            &action.bindings,
            document.variables(),
        )
        .map_err(|_| BrowserSessionIssue::InvalidBindings { node: id.clone() })?;
        if action.id == LAUNCH_ID {
            let session = action
                .bindings
                .outputs
                .get("session")
                .ok_or_else(|| BrowserSessionIssue::InvalidBindings { node: id.clone() })?;
            if let Entry::Vacant(entry) = state.entry(session.clone()) {
                entry.insert(true);
            } else {
                return Err(BrowserSessionIssue::DuplicateLaunch {
                    node: id.clone(),
                    session: session.clone(),
                });
            }
            continue;
        }
        let session = session_input(&action.bindings)
            .map_err(|_| BrowserSessionIssue::InvalidBindings { node: id.clone() })?;
        let Some(active) = state.get_mut(session) else {
            return Err(BrowserSessionIssue::MissingPriorLaunch {
                node: id.clone(),
                session: session.clone(),
            });
        };
        if !*active {
            return Err(if action.id == CLOSE_ID {
                BrowserSessionIssue::DuplicateClose {
                    node: id.clone(),
                    session: session.clone(),
                }
            } else {
                BrowserSessionIssue::UseAfterClose {
                    node: id.clone(),
                    session: session.clone(),
                }
            });
        }
        if let Some(Input::Text(url)) = action.bindings.inputs.get("url") {
            let origin = navigation_origin(url)
                .ok_or_else(|| BrowserSessionIssue::InvalidBindings { node: id.clone() })?;
            origins.insert(session, origin);
        }
        if let Some(Input::TargetRef(target)) = action.bindings.inputs.get("target") {
            // First use owns the symbolic identity even after the session closes.
            if *tabs.entry(&target.tab).or_insert(session) != session
                || target
                    .frame
                    .as_ref()
                    .is_some_and(|frame| *frames.entry(frame).or_insert(&target.tab) != &target.tab)
                || *origins.entry(session).or_insert(&target.origin) != target.origin
            {
                return Err(BrowserSessionIssue::InvalidBindings { node: id.clone() });
            }
        }
        if action.id == CLOSE_ID {
            *active = false;
        }
    }
    Ok(())
}

pub fn validate_browser_sessions(document: &crate::WorkflowDocument) -> Result<(), EditError> {
    check_browser_sessions(document).map_err(BrowserSessionIssue::edit_error)
}

/// Exact editor coordinate for a single Browser read form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetReuseAt<'a> {
    Insert(&'a InsertionSlot),
    Saved {
        workflow: &'a Id,
        revision: u64,
        node: &'a Id,
    },
}

/// The source step and complete authored value offered for copying.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PriorWaitTarget<'a> {
    pub node: &'a Id,
    pub target: &'a TargetRef,
}

impl EditorSession {
    /// Earlier Wait targets for Get Text or Extract Table, nearest first.
    /// The session is the form's current staged selection.
    pub fn prior_wait_targets(
        &self,
        at: TargetReuseAt<'_>,
        action: &str,
        version: u32,
        session: &Id,
    ) -> Result<Vec<PriorWaitTarget<'_>>, EditError> {
        if !matches!(action, GET_TEXT_ID | EXTRACT_TABLE_ID) || !is_profile(action, version) {
            return Err(EditError::InvalidBinding);
        }

        let document = self.document();
        let body = document.body();
        let index = match at {
            TargetReuseAt::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                if !slot.scope.is_empty() {
                    return Err(EditError::InvalidScope);
                }
                slot.index_in(body)?
            }
            TargetReuseAt::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let (index, step) = body
                    .iter()
                    .enumerate()
                    .find(|(_, step)| step.id() == node)
                    .ok_or(EditError::InvalidScope)?;
                let Node::Action {
                    action: Action::Catalog(saved),
                    ..
                } = step
                else {
                    return Err(EditError::InvalidScope);
                };
                if (saved.id, saved.version) != (action, version) {
                    return Err(EditError::InvalidBinding);
                }
                index
            }
        };
        if !document.variables().iter().any(|var| {
            &var.id == session && var.ty == Scalar::BrowserSession && var.scope == Scope::Local
        }) {
            return Err(EditError::InvalidScope);
        }

        // Document validation proves that each Wait follows a live Launch and
        // owns its tab, frame and origin. A same-session Close or Navigate
        // invalidates reuse across that boundary, even at the same origin.
        let mut sources = Vec::new();
        for step in body[..index].iter().rev() {
            let Node::Action {
                id,
                action: Action::Catalog(prior),
            } = step
            else {
                continue;
            };
            if prior.version != VERSION || session_input(&prior.bindings).ok() != Some(session) {
                continue;
            }
            if matches!(prior.id, NAVIGATE_ID | CLOSE_ID) {
                break;
            }
            if let (WAIT_ID, Some(Input::TargetRef(target))) =
                (prior.id, prior.bindings.inputs.get("target"))
            {
                sources.push(PriorWaitTarget { node: id, target });
            }
        }
        Ok(sources)
    }

    /// Recheck the exact offered step and typed value, then return an owned
    /// copy for the draft. Studio also checks its document instance and form
    /// visit, including that the pinned coordinate, action and session still
    /// match the open form.
    pub fn recheck_prior_wait_target(
        &self,
        at: TargetReuseAt<'_>,
        action: &str,
        version: u32,
        session: &Id,
        offered: PriorWaitTarget<'_>,
    ) -> Result<TargetRef, EditError> {
        self.prior_wait_targets(at, action, version, session)?
            .into_iter()
            .find(|source| *source == offered)
            .map(|source| source.target.clone())
            .ok_or(EditError::InvalidBinding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn target() -> TargetRef {
        TargetRef::new(
            "https://fixture.invalid".into(),
            "tab-1".into(),
            Some("frame-1".into()),
            Locator::RoleName {
                role: "heading".into(),
                name: "Invoices".into(),
            },
        )
        .unwrap()
    }

    #[test]
    fn target_roundtrips_without_an_opaque_selector() {
        let original = target();
        let projected = TargetRef::from_value(&original.to_value()).unwrap();
        assert_eq!(projected, original);
        assert!(TargetRef::new(
            "http://fixture.invalid".into(),
            "tab".into(),
            None,
            Locator::Text("x".into())
        )
        .is_none());
    }

    #[test]
    fn canonical_profiles_accept_only_typed_browser_bindings() {
        let mut launch = Bindings::default();
        launch
            .inputs
            .insert("profile".into(), Input::Text("fixture".into()));
        launch
            .inputs
            .insert("headless".into(), Input::Boolean(true));
        launch
            .outputs
            .insert("session".into(), Id::new("browser_session").unwrap());
        assert!(validate_binding_shape(LAUNCH_ID, VERSION, &launch).is_ok());

        let mut read = Bindings::default();
        read.inputs.insert(
            "session".into(),
            Input::Variable(Id::new("browser_session").unwrap()),
        );
        read.inputs
            .insert("target".into(), Input::TargetRef(target()));
        read.outputs
            .insert("text".into(), Id::new("page_text").unwrap());
        assert!(validate_binding_shape(GET_TEXT_ID, VERSION, &read).is_ok());
        read.inputs
            .insert("target".into(), Input::Text("#free-form".into()));
        assert_eq!(
            validate_binding_shape(GET_TEXT_ID, VERSION, &read),
            Err(EditError::InvalidBinding)
        );
    }

    #[test]
    fn wait_requires_bounded_duration_and_known_condition() {
        let mut wait = Bindings::default();
        wait.inputs.insert(
            "session".into(),
            Input::Variable(Id::new("browser_session").unwrap()),
        );
        wait.inputs
            .insert("target".into(), Input::TargetRef(target()));
        wait.inputs.insert(
            "timeout".into(),
            Input::Duration(crate::workflow::DurationLiteral::from_wire("1000").unwrap()),
        );
        wait.inputs
            .insert("condition".into(), Input::Text("eventually".into()));
        assert_eq!(
            validate_binding_shape(WAIT_ID, VERSION, &wait),
            Err(EditError::InvalidBinding)
        );
    }
}

#[cfg(test)]
mod draft_tests;
