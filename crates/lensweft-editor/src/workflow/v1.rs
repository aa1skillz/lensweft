use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use serde_json::{json, Map, Value};

use crate::{all_nodes, Action, EditorSession, Id, Node, Orientation, WorkflowDocument};

use super::{WorkflowError, MAX_JSON_DEPTH, MAX_WORKFLOW_BYTES, SCHEMA_VERSION};

type Object = Map<String, Value>;
type Projection<T> = Result<T, ProjectionError>;

pub(super) enum ProjectionError {
    Invalid(&'static str),
    Unsupported(&'static str),
}

pub(super) struct Metadata {
    pub name: String,
    pub layout: Value,
    nodes: HashMap<Id, Object>,
}

impl Metadata {
    pub fn new(name: String) -> Self {
        Self {
            name,
            layout: json!({ "positions": {} }),
            nodes: HashMap::new(),
        }
    }

    pub fn node_label(&self, id: &Id) -> Option<&str> {
        self.nodes.get(id)?.get("label")?.as_str()
    }

    pub fn set_orientation(&mut self, orientation: Orientation) {
        let orientation = match orientation {
            Orientation::Vertical => "vertical",
            Orientation::Horizontal => "horizontal",
        };
        self.layout["orientation"] = json!(orientation);
    }
}

pub(super) fn project(value: &Value) -> Projection<(EditorSession, Metadata)> {
    let root = object(value)?;
    let workflow_id = id(required(root, "workflow_id")?)?;
    let name = text(required(root, "name")?)?;
    let revision = unsigned_integer(required(root, "revision")?)?
        .as_u64()
        .ok_or(ProjectionError::Unsupported("revision out of range"))?;
    let body = array(required(root, "body")?)?;
    let layout = required(root, "layout")?;
    let variables = array(required(root, "variables")?)?;
    let resources = array(required(root, "resources")?)?;
    let subflows = array(required(root, "subflows")?)?;
    only(
        root,
        &[
            "schema_version",
            "workflow_id",
            "name",
            "revision",
            "body",
            "layout",
            "variables",
            "resources",
            "subflows",
        ],
    )?;
    if !(variables.is_empty() && resources.is_empty() && subflows.is_empty()) {
        return Err(ProjectionError::Unsupported(
            "variables, resources or subflows",
        ));
    }

    let mut metadata = Metadata::new(name.to_owned());
    let body = project_body(body, &mut metadata.nodes)?;
    let document = WorkflowDocument::new(workflow_id, revision, body)
        .map_err(|_| ProjectionError::Invalid("duplicate node ID"))?;
    let orientation = validate_layout(layout, document.body())?;
    metadata.layout = layout.clone();
    let mut editor = EditorSession::new(document);
    editor.orientation = orientation;
    Ok((editor, metadata))
}

fn project_body(body: &[Value], metadata: &mut HashMap<Id, Object>) -> Projection<Vec<Node>> {
    body.iter()
        .map(|wire| project_node(wire, metadata))
        .collect()
}

fn project_node(value: &Value, metadata: &mut HashMap<Id, Object>) -> Projection<Node> {
    let node = object(value)?;
    let id = id(required(node, "id")?)?;
    let mut extra = Object::new();
    if let Some(label) = node.get("label") {
        text(label)?;
        extra.insert("label".into(), label.clone());
    }
    if let Some(disabled) = node.get("disabled") {
        match disabled.as_bool() {
            Some(false) => extra.insert("disabled".into(), disabled.clone()),
            Some(true) => return Err(ProjectionError::Unsupported("disabled nodes")),
            None => return Err(ProjectionError::Invalid("disabled must be a Boolean")),
        };
    }
    if !extra.is_empty() {
        metadata.insert(id.clone(), extra);
    }

    match text(required(node, "kind")?)? {
        "action" => {
            only(
                node,
                &[
                    "kind", "id", "label", "disabled", "action", "version", "inputs", "outputs",
                    "policy",
                ],
            )?;
            let action = text(required(node, "action")?)?;
            let version = unsigned_integer(required(node, "version")?)?;
            if version.as_str() == "0" {
                return Err(ProjectionError::Invalid(
                    "expected a positive action version",
                ));
            }
            let inputs = object(required(node, "inputs")?)?;
            let outputs = object(required(node, "outputs")?)?;
            if let Some(policy) = node.get("policy") {
                object(policy)?;
                return Err(ProjectionError::Unsupported("action policy"));
            }
            if action != "system.log" || version.as_u64() != Some(1) {
                return Err(ProjectionError::Unsupported("action ID or version"));
            }
            let Some(message) = inputs.get("message") else {
                return Err(ProjectionError::Unsupported("incomplete system.log inputs"));
            };
            if inputs.len() != 1 || !outputs.is_empty() {
                return Err(ProjectionError::Unsupported("system.log inputs or outputs"));
            }
            let message = text(literal(message, "Text")?)?.to_owned();
            Ok(Node::Action {
                id,
                action: Action::Log { message },
            })
        }
        "if" => {
            only(
                node,
                &[
                    "kind",
                    "id",
                    "label",
                    "disabled",
                    "condition",
                    "then",
                    "else",
                ],
            )?;
            let then_body = array(required(node, "then")?)?;
            let else_body = array(required(node, "else")?)?;
            let condition = literal(required(node, "condition")?, "Boolean")?
                .as_bool()
                .ok_or(ProjectionError::Invalid("expected a Boolean literal"))?;
            Ok(Node::If {
                id,
                condition,
                then_body: project_body(then_body, metadata)?,
                else_body: project_body(else_body, metadata)?,
            })
        }
        _ => Err(ProjectionError::Unsupported("node kind")),
    }
}

fn literal<'a>(value: &'a Value, expected_type: &str) -> Projection<&'a Value> {
    let binding = object(value)?;
    if text(required(binding, "kind")?)? != "literal" {
        return Err(ProjectionError::Unsupported("binding kind"));
    }
    only(binding, &["kind", "value"])?;
    let typed_value = object(required(binding, "value")?)?;
    only(typed_value, &["type", "value"])?;
    if text(required(typed_value, "type")?)? != expected_type {
        return Err(ProjectionError::Unsupported("literal type"));
    }
    required(typed_value, "value")
}

fn validate_layout(value: &Value, body: &[Node]) -> Projection<Orientation> {
    let layout = object(value)?;
    only(
        layout,
        &[
            "positions",
            "horizontal_positions",
            "groups",
            "orientation",
            "preset",
        ],
    )?;
    let nodes: HashSet<_> = all_nodes(body).map(|node| node.id()).collect();
    let positions = object(required(layout, "positions")?)?;
    let horizontal = layout.get("horizontal_positions").map(object).transpose()?;
    for (key, value) in positions.iter().chain(horizontal.into_iter().flatten()) {
        if !nodes
            .contains(&Id::new(key).map_err(|_| ProjectionError::Invalid("invalid position ID"))?)
        {
            return Err(ProjectionError::Invalid(
                "position references an unknown node",
            ));
        }
        let point = object(value)?;
        only(point, &["x", "y"])?;
        if !required(point, "x")?.is_number() || !required(point, "y")?.is_number() {
            return Err(ProjectionError::Invalid(
                "position coordinates must be numbers",
            ));
        }
    }
    if let Some(groups) = layout.get("groups") {
        let mut group_ids = HashSet::new();
        for group in array(groups)? {
            let group = object(group)?;
            only(group, &["id", "name", "members"])?;
            if !group_ids.insert(id(required(group, "id")?)?) {
                return Err(ProjectionError::Invalid("duplicate layout group ID"));
            }
            text(required(group, "name")?)?;
            for member in array(required(group, "members")?)? {
                if !nodes.contains(&id(member)?) {
                    return Err(ProjectionError::Invalid("group references an unknown node"));
                }
            }
        }
    }
    if let Some(preset) = layout.get("preset") {
        if !matches!(text(preset)?, "structured" | "free") {
            return Err(ProjectionError::Unsupported("layout preset"));
        }
    }
    match layout.get("orientation").map(text).transpose()? {
        None | Some("vertical") => Ok(Orientation::Vertical),
        Some("horizontal") => Ok(Orientation::Horizontal),
        Some(_) => Err(ProjectionError::Unsupported("layout orientation")),
    }
}

pub(super) fn encode(
    editor: &EditorSession,
    metadata: &Metadata,
) -> Result<Vec<u8>, WorkflowError> {
    let document = editor.document();
    let mut budget = MAX_WORKFLOW_BYTES;
    let body = encode_body(document.body(), &metadata.nodes, 2, &mut budget)?;
    let root = json!({
        "schema_version": SCHEMA_VERSION,
        "workflow_id": document.id().as_str(),
        "name": metadata.name,
        "revision": document.revision(),
        "variables": [],
        "resources": [],
        "subflows": [],
        "body": body,
        "layout": metadata.layout
    });
    let mut output = BoundedBytes(Vec::new());
    // Pretty-print normally. Compact output can still fit after indentation
    // would have pushed a dense, already-supported draft over the byte limit.
    if let Err(error) = serde_json::to_writer_pretty(&mut output, &root) {
        if !error.is_io() {
            return Err(error.into());
        }
        output.0.clear();
        serde_json::to_writer(&mut output, &root).map_err(encode_error)?;
    }
    if output.0.len() < MAX_WORKFLOW_BYTES {
        output.0.push(b'\n');
    }
    Ok(output.0)
}

fn encode_body(
    body: &[Node],
    metadata: &HashMap<Id, Object>,
    depth: usize,
    budget: &mut usize,
) -> Result<Vec<Value>, WorkflowError> {
    body.iter()
        .map(|node| {
            let (wire_depth, payload_len) = match node {
                Node::Action {
                    action: Action::Log { message },
                    ..
                } => (4, message.len()),
                Node::If { .. } => (3, 0),
            };
            if depth + wire_depth > MAX_JSON_DEPTH {
                return Err(WorkflowError::TooDeep);
            }
            // A lower bound on encoded size, before allocating the wire tree.
            *budget = budget
                .checked_sub(payload_len + 64)
                .ok_or(WorkflowError::TooLarge)?;

            let mut wire = metadata.get(node.id()).cloned().unwrap_or_default();
            wire.insert("id".into(), json!(node.id().as_str()));
            match node {
                Node::Action { action, .. } => {
                    let Action::Log { message } = action;
                    wire.insert("kind".into(), json!("action"));
                    wire.insert("action".into(), json!(action.id()));
                    wire.insert("version".into(), json!(action.version()));
                    wire.insert(
                        "inputs".into(),
                        json!({ "message": typed_literal("Text", message) }),
                    );
                    wire.insert("outputs".into(), json!({}));
                }
                Node::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    wire.insert("kind".into(), json!("if"));
                    wire.insert("condition".into(), typed_literal("Boolean", condition));
                    wire.insert(
                        "then".into(),
                        Value::Array(encode_body(then_body, metadata, depth + 2, budget)?),
                    );
                    wire.insert(
                        "else".into(),
                        Value::Array(encode_body(else_body, metadata, depth + 2, budget)?),
                    );
                }
            }
            Ok(Value::Object(wire))
        })
        .collect()
}

fn typed_literal(kind: &str, value: impl serde::Serialize) -> Value {
    json!({ "kind": "literal", "value": { "type": kind, "value": value } })
}

struct BoundedBytes(Vec<u8>);

impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_WORKFLOW_BYTES - self.0.len() {
            return Err(io::Error::other("workflow size limit reached"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode_error(error: serde_json::Error) -> WorkflowError {
    if error.is_io() {
        WorkflowError::TooLarge
    } else {
        error.into()
    }
}

fn object(value: &Value) -> Projection<&Object> {
    value
        .as_object()
        .ok_or(ProjectionError::Invalid("expected an object"))
}

fn array(value: &Value) -> Projection<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or(ProjectionError::Invalid("expected an array"))
}

fn text(value: &Value) -> Projection<&str> {
    value
        .as_str()
        .ok_or(ProjectionError::Invalid("expected a string"))
}

fn id(value: &Value) -> Projection<Id> {
    Id::new(text(value)?).map_err(|_| ProjectionError::Invalid("invalid ID"))
}

fn unsigned_integer(value: &Value) -> Projection<&serde_json::Number> {
    value
        .as_number()
        .filter(|number| number.as_str().bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or(ProjectionError::Invalid("expected a nonnegative integer"))
}

fn required<'a>(object: &'a Object, field: &'static str) -> Projection<&'a Value> {
    object.get(field).ok_or(ProjectionError::Invalid(field))
}

fn only(object: &Object, fields: &[&str]) -> Projection<()> {
    if object.keys().all(|key| fields.contains(&key.as_str())) {
        Ok(())
    } else {
        Err(ProjectionError::Unsupported("unrecognized field"))
    }
}
