use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use serde_json::{json, Map, Value};

use crate::{
    action::{
        is_file_list_insert_profile, is_file_mkdir_insert_profile, is_file_unzip_insert_profile,
        is_request_input_v2_profile, FileCollectionInsert, PdfPagesInsert,
    },
    all_nodes,
    subflow::Look,
    Action, Bindings, Callees, Date, EditorSession, HistoryStateId, Id, IfV2Condition, Input,
    MessagePart, Node, Orientation, Retry, RowCell, SavedValue, Scalar, Scope, Signature, Subflow,
    Variable, WorkflowDocument,
};

use super::blocks::BlockEdit;
use super::{WorkflowError, MAX_JSON_DEPTH, MAX_WORKFLOW_BYTES, SCHEMA_VERSION};

type Object = Map<String, Value>;
type Projection<T> = Result<T, ProjectionError>;

pub(super) enum ProjectionError {
    Invalid(&'static str),
    Unsupported(&'static str),
}

#[derive(Clone)]
pub(super) struct Metadata {
    pub name: String,
    pub layout: Value,
    nodes: HashMap<Id, Object>,
    deleted: Vec<DeletedMetadata>,
    /// The label that a step had before each rename, for its Undo.
    renamed: Vec<(HistoryStateId, Id, Option<Value>)>,
    /// The groups before each edit that changed them, for its Undo.
    regrouped: Vec<(HistoryStateId, Option<Value>)>,
}

// Match deletion to the editor's Undo by identity
// so intervening binding edits, ID reuse and divergent histories stay safe.
#[derive(Clone)]
struct DeletedMetadata {
    state: HistoryStateId,
    removed: RemovedNodeMetadata,
}

#[derive(Clone)]
struct RemovedNodeMetadata {
    nodes: Vec<DeletedNodeMetadata>,
    memberships: Vec<(usize, usize, Value)>,
}

#[derive(Clone)]
struct DeletedNodeMetadata {
    id: Id,
    fields: Option<Object>,
    positions: [Option<Value>; 2],
}

const POSITION_MAPS: [&str; 2] = ["positions", "horizontal_positions"];

impl Metadata {
    pub(super) fn same_wire_fields(&self, other: &Self) -> bool {
        self.name == other.name && self.layout == other.layout && self.nodes == other.nodes
    }

    pub fn new(name: String) -> Self {
        Self {
            name,
            layout: json!({ "positions": {} }),
            nodes: HashMap::new(),
            deleted: Vec::new(),
            renamed: Vec::new(),
            regrouped: Vec::new(),
        }
    }

    /// Preview only live metadata in the detached encode preflight. Never
    /// copy the historical metadata stack or publish a deletion on refusal.
    pub(super) fn without_nodes(&self, ids: &[Id]) -> Self {
        let mut projected = Self {
            name: self.name.clone(),
            layout: self.layout.clone(),
            nodes: self.nodes.clone(),
            deleted: Vec::new(),
            renamed: Vec::new(),
            regrouped: Vec::new(),
        };
        projected.take_nodes(ids);
        projected
    }

    /// Carry authored labels and explicit disabled flags to fresh occurrences.
    /// New occurrences get automatic placement and their own group membership.
    pub(super) fn with_copied_nodes(&self, pairs: &[(Id, Id)]) -> Self {
        let mut projected = self.without_nodes(&[]);
        for (old, fresh) in pairs {
            if let Some(fields) = self.nodes.get(old) {
                projected.nodes.insert(fresh.clone(), fields.clone());
            }
        }
        projected
    }

    pub(super) fn split_look(look: &Look, ids: &[Id]) -> (Look, Look) {
        let mut metadata = Self::new(String::new());
        metadata.layout.clone_from(&look.layout);
        metadata.nodes.clone_from(&look.nodes);
        (
            metadata.without_nodes(ids).look(),
            metadata.extract_look(ids),
        )
    }

    pub(super) fn extract_look(&self, ids: &[Id]) -> Look {
        let mut rest = self.without_nodes(&[]);
        let removed = rest.take_nodes(ids);
        let mut taken = Self::new(String::new());
        for (key, value) in self.layout.as_object().expect("validated layout") {
            if matches!(key.as_str(), "orientation" | "preset") {
                taken.layout[key] = value.clone();
            }
        }
        for node in removed.nodes {
            if let Some(fields) = node.fields {
                taken.nodes.insert(node.id.clone(), fields);
            }
            for (key, position) in POSITION_MAPS.into_iter().zip(node.positions) {
                if let Some(point) = position {
                    let layout = taken.layout.as_object_mut().expect("layout object");
                    let points = layout.entry(key).or_insert_with(|| json!({}));
                    points[node.id.as_str()] = point;
                }
            }
        }
        let groups = self.layout.get("groups").and_then(Value::as_array);
        if let Some(groups) = groups {
            let ids: HashSet<_> = ids.iter().map(Id::as_str).collect();
            let taken_groups: Vec<_> = groups
                .iter()
                .filter_map(|group| {
                    let members: Vec<_> = group["members"]
                        .as_array()?
                        .iter()
                        .filter(|member| member.as_str().is_some_and(|id| ids.contains(id)))
                        .cloned()
                        .collect();
                    if members.is_empty() {
                        return None;
                    }
                    let mut group = group.clone();
                    group["members"] = Value::Array(members);
                    Some(group)
                })
                .collect();
            if !taken_groups.is_empty() {
                taken.layout["groups"] = Value::Array(taken_groups);
            }
        }
        taken.look()
    }

    /// The name and the switch that these steps have.
    pub(super) fn labels_of<'a>(&self, ids: impl Iterator<Item = &'a Id>) -> Vec<(Id, Object)> {
        ids.filter_map(|id| Some((id.clone(), self.nodes.get(id)?.clone())))
            .collect()
    }

    /// Give copied steps the names that the first ones had, also when those are
    /// gone by now.
    pub(super) fn with_labels(&self, labels: &[(Id, Object)], pairs: &[(Id, Id)]) -> Self {
        let mut projected = self.without_nodes(&[]);
        for (old, fresh) in pairs {
            if let Some((_, fields)) = labels.iter().find(|(id, _)| id == old) {
                projected.nodes.insert(fresh.clone(), fields.clone());
            }
        }
        projected
    }

    pub(super) fn with_label(&self, id: &Id, label: Option<&str>) -> Self {
        let mut projected = self.without_nodes(&[]);
        projected.set_label(id, label.map(Value::from));
        projected
    }

    fn set_label(&mut self, id: &Id, label: Option<Value>) {
        match label {
            Some(label) => {
                let fields = self.nodes.entry(id.clone()).or_default();
                fields.insert("label".into(), label);
            }
            None => {
                if let Some(fields) = self.nodes.get_mut(id) {
                    fields.remove("label");
                    if fields.is_empty() {
                        self.nodes.remove(id);
                    }
                }
            }
        }
    }

    pub(super) fn rename(&mut self, state: HistoryStateId, id: &Id, label: Option<&str>) {
        let old = self.nodes.get(id).and_then(|fields| fields.get("label"));
        self.renamed.push((state, id.clone(), old.cloned()));
        self.set_label(id, label.map(Value::from));
    }

    pub(super) fn undo_rename(&mut self, state: HistoryStateId) {
        if self.renamed.last().map(|entry| entry.0) == Some(state) {
            let (_, id, old) = self.renamed.pop().expect("matched rename");
            self.set_label(&id, old);
        }
    }

    /// Gives back the groups that were there.
    pub(super) fn set_groups(&mut self, groups: Option<Value>) -> Option<Value> {
        let layout = self.layout.as_object_mut().expect("validated layout");
        match groups {
            Some(groups) => layout.insert("groups".into(), groups),
            None => layout.remove("groups"),
        }
    }

    pub(super) fn regroup(&mut self, state: HistoryStateId, edit: &BlockEdit, body: &[Node]) {
        if let Some(before) = edit.apply(self, body) {
            self.regrouped.push((state, before));
        }
    }

    /// Before the steps come back: they name their groups by place.
    pub(super) fn undo_regroup(&mut self, state: HistoryStateId) {
        if self.regrouped.last().map(|entry| entry.0) == Some(state) {
            let (_, groups) = self.regrouped.pop().expect("matched groups");
            self.set_groups(groups);
        }
    }

    pub(super) fn adopt_node_fields(&mut self, projected: Self) {
        self.nodes = projected.nodes;
    }

    pub(super) fn forget_copied_node_fields(&mut self, pairs: &[(Id, Id)]) {
        for (_, fresh) in pairs {
            self.nodes.remove(fresh);
        }
    }

    pub(super) fn remove_nodes(&mut self, state: HistoryStateId, ids: &[Id]) {
        let removed = self.take_nodes(ids);
        self.deleted.push(DeletedMetadata { state, removed });
    }

    fn take_nodes(&mut self, ids: &[Id]) -> RemovedNodeMetadata {
        let nodes = ids
            .iter()
            .map(|id| {
                let fields = self.nodes.remove(id);
                let positions = POSITION_MAPS.map(|key| {
                    self.layout
                        .get_mut(key)?
                        .as_object_mut()?
                        .remove(id.as_str())
                });
                DeletedNodeMetadata {
                    id: id.clone(),
                    fields,
                    positions,
                }
            })
            .collect();
        let removals: HashSet<_> = ids.iter().map(Id::as_str).collect();
        let mut memberships = Vec::new();
        if let Some(groups) = self.layout.get_mut("groups").and_then(Value::as_array_mut) {
            for (group_index, group) in groups.iter_mut().enumerate() {
                let members = group["members"].as_array_mut().expect("validated group");
                let mut index = 0;
                members.retain(|member| {
                    let remove = member
                        .as_str()
                        .is_some_and(|value| removals.contains(value));
                    if remove {
                        memberships.push((group_index, index, member.clone()));
                    }
                    index += 1;
                    !remove
                });
            }
        }
        RemovedNodeMetadata { nodes, memberships }
    }

    pub fn restore_node(&mut self, state: HistoryStateId) {
        if self.deleted.last().map(|entry| entry.state) != Some(state) {
            return;
        }
        let entry = self.deleted.pop().expect("matched deletion");
        for node in entry.removed.nodes {
            for (key, position) in POSITION_MAPS.into_iter().zip(node.positions) {
                if let Some(point) = position {
                    self.layout[key][node.id.as_str()] = point;
                }
            }
            if let Some(fields) = node.fields {
                self.nodes.insert(node.id, fields);
            }
        }
        // Rebuild each affected group once, in the original order, including
        // interleaved members removed from different descendants and repeats.
        for removed in entry.removed.memberships.chunk_by(|a, b| a.0 == b.0) {
            let members = self.layout["groups"][removed[0].0]["members"]
                .as_array_mut()
                .expect("validated group");
            let mut remaining = std::mem::take(members).into_iter();
            members.reserve(remaining.len() + removed.len());
            for (_, index, member) in removed {
                members.extend(remaining.by_ref().take(*index - members.len()));
                members.push(member.clone());
            }
            members.extend(remaining);
        }
    }

    /// Without the history of a draft.
    pub(super) fn look(&self) -> Look {
        Look {
            layout: self.layout.clone(),
            nodes: self.nodes.clone(),
        }
    }

    pub(super) fn of_subflow(subflow: &Subflow) -> Self {
        Self {
            layout: subflow.look.layout.clone(),
            nodes: subflow.look.nodes.clone(),
            ..Self::new(subflow.name.clone())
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

pub(super) fn project(
    value: &Value,
    table_forms: bool,
    scope: super::ProjectionScope<'_>,
) -> Projection<(EditorSession, Metadata)> {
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
    if !resources.is_empty() {
        return Err(ProjectionError::Unsupported("resources"));
    }

    let mut saved = Vec::new();
    let variables = variables
        .iter()
        .map(|wire| {
            let variable = project_variable(wire, true)?;
            if let Some(value) = wire.get("default") {
                saved.push((variable.id.clone(), project_saved_value(value)?));
            }
            Ok(variable)
        })
        .collect::<Projection<Vec<_>>>()?;
    let mut metadata = Metadata::new(name.to_owned());
    let mut called = Vec::new();
    let mut known = Vec::new();
    for wire in subflows {
        let subflow = project_subflow(wire, &known, table_forms)?;
        known.push(Signature::of(&subflow.document).map_err(refused)?);
        called.push(subflow);
    }
    let body = project_body(body, &mut metadata.nodes, table_forms)?;
    let callees = match scope {
        super::ProjectionScope::Workflow => Callees::Own(called),
        super::ProjectionScope::Subflow(known) if called.is_empty() => {
            Callees::Before(known.to_vec())
        }
        super::ProjectionScope::Subflow(_) => {
            return Err(ProjectionError::Invalid("nested subflows"));
        }
    };
    let document = WorkflowDocument::from_projected(
        workflow_id,
        revision,
        body,
        variables,
        callees,
        table_forms,
    )
    .and_then(|document| document.with_saved_values(saved))
    .map_err(refused)?;
    let orientation = validate_layout(layout, document.body())?;
    metadata.layout = layout.clone();
    let mut editor = EditorSession::new(document);
    editor.orientation = orientation;
    Ok((editor, metadata))
}

fn refused(error: crate::EditError) -> ProjectionError {
    match error {
        crate::EditError::DuplicateNode(_) => ProjectionError::Invalid("duplicate node ID"),
        _ => ProjectionError::Unsupported("variable type or scope"),
    }
}

/// `known` has what stands before it in the file: nothing else can be called.
fn project_subflow(value: &Value, known: &[Signature], table_forms: bool) -> Projection<Subflow> {
    let wire = object(value)?;
    only(wire, &["id", "name", "variables", "layout", "body"])?;
    let id = id(required(wire, "id")?)?;
    let name = text(required(wire, "name")?)?.to_owned();
    let variables = array(required(wire, "variables")?)?;
    let variables = variables
        .iter()
        .map(|wire| project_variable(wire, false))
        .collect::<Projection<Vec<_>>>()?;
    let body = array(required(wire, "body")?)?;
    let mut nodes = HashMap::new();
    let body = project_body(body, &mut nodes, table_forms)?;
    let callees = Callees::Before(known.to_vec());
    let document = WorkflowDocument::from_projected(
        id,
        Subflow::REVISION,
        body,
        variables,
        callees,
        table_forms,
    )
    .map_err(refused)?;
    let layout = required(wire, "layout")?;
    validate_layout(layout, document.body())?;
    let look = Look {
        layout: layout.clone(),
        nodes,
    };
    Ok(Subflow {
        name,
        document,
        look,
    })
}

fn project_body(
    body: &[Value],
    metadata: &mut HashMap<Id, Object>,
    table_forms: bool,
) -> Projection<Vec<Node>> {
    body.iter()
        .map(|wire| project_node(wire, metadata, table_forms))
        .collect()
}

fn project_node(
    value: &Value,
    metadata: &mut HashMap<Id, Object>,
    table_forms: bool,
) -> Projection<Node> {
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
            let version = version
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or(ProjectionError::Unsupported("action version"))?;
            lensweft_catalog::resolve(action, Some(version))
                .map_err(|_| ProjectionError::Unsupported("action ID or version"))?;
            if table_forms
                && (action == super::sort_binding::SORT_ID
                    || super::tabular_successor_requires_active_route(action, version))
            {
                let action =
                    super::column_identity::saved::project(action, version, inputs, outputs)
                        .ok_or(ProjectionError::Unsupported("table configuration"))?;
                return Ok(Node::Action { id, action });
            }
            if action == super::sort_binding::SORT_ID {
                return Err(ProjectionError::Unsupported("Sort requires live provider"));
            }
            if super::tabular_successor_requires_active_route(action, version) {
                return Err(ProjectionError::Unsupported(
                    "tabular successor requires an active authoring route",
                ));
            }
            if (action, version) == ("system.log", 1)
                && inputs
                    .get("message")
                    .and_then(|message| message.get("kind"))
                    == Some(&json!("text_parts"))
            {
                only(inputs, &["message"])?;
                only(outputs, &[])?;
                let parts = project_parts(&inputs["message"])?;
                let log = crate::CatalogAction::log_parts(parts)
                    .map_err(|_| ProjectionError::Unsupported("message bounds"))?;
                return Ok(Node::Action {
                    id,
                    action: Action::Catalog(log),
                });
            }
            let pdf_pages_insert = PdfPagesInsert::for_action(action, version);
            let file_collection = FileCollectionInsert::for_action(action, version);
            let request_input_v2 = is_request_input_v2_profile(action, version);
            let bindings = Bindings {
                inputs: inputs
                    .iter()
                    .map(|(key, value)| {
                        if let (Some(profile), "files") = (file_collection, key.as_str()) {
                            let files =
                                super::FilePathList::from_projected(literal(value, "List")?)
                                    .ok_or(ProjectionError::Unsupported(match profile {
                                        FileCollectionInsert::Zip => "ZIP file path list literal",
                                        FileCollectionInsert::PdfMerge => {
                                            "PDF Merge file path list literal"
                                        }
                                    }))?;
                            return Ok((key.clone(), Input::FilePathList(files)));
                        }
                        if pdf_pages_insert.is_some() && key == "pages" {
                            let pages = super::PdfPageList::from_projected(literal(value, "List")?)
                                .ok_or(ProjectionError::Unsupported("PDF page list literal"))?;
                            return Ok((key.clone(), Input::PdfPageList(pages)));
                        }
                        if pdf_pages_insert == Some(PdfPagesInsert::Split) && key == "folder" {
                            let folder = text(literal(value, "FolderPath")?)?;
                            return Ok((key.clone(), Input::FolderPath(folder.to_owned())));
                        }
                        if request_input_v2 && key == "timeout" {
                            let timeout = literal(value, "Duration")?
                                .as_number()
                                .and_then(|number| {
                                    super::RequestInputTimeoutMillis::from_wire(number.as_str())
                                })
                                .ok_or(ProjectionError::Unsupported(
                                    "Request Input v2 positive milliseconds",
                                ))?;
                            return Ok((
                                key.clone(),
                                Input::Duration(
                                    super::DurationLiteral::from_request_input_timeout(timeout),
                                ),
                            ));
                        }
                        if (((is_file_mkdir_insert_profile(action, version)
                            || is_file_list_insert_profile(action, version))
                            && key == "folder")
                            || (is_file_unzip_insert_profile(action, version)
                                && key == "destination"))
                            && value.get("kind").and_then(Value::as_str) == Some("literal")
                        {
                            let folder = text(literal(value, "FolderPath")?)?;
                            return Ok((key.clone(), Input::FolderPath(folder.to_owned())));
                        }
                        let allow_json = (action == "data.extract_json"
                            && matches!(version, 1 | 2)
                            && key == "value")
                            || (request_input_v2 && key == "schema")
                            || (action, version, key.as_str())
                                == (
                                    lensweft_catalog::HTTP_REQUEST_ID,
                                    lensweft_catalog::HTTP_TABLE_VERSION,
                                    "projection",
                                )
                            || crate::recipe::find(action, version)
                                .is_some_and(|recipe| recipe.composed().any(|one| one == key))
                            || ((action, version) == crate::formula::FORMULA_STEP
                                && key == "formula")
                            || (crate::script::is_script_step((action, version))
                                && key == "script");
                        let allow_integer = (action, version, key.as_str())
                            == ("date.add", 1, "amount")
                            || crate::recipe::find(action, version).is_some_and(|recipe| {
                                recipe.input_type(key) == Some(crate::Scalar::Integer)
                            })
                            || crate::scalar_ops::ScalarOperation::from_identity(action, version)
                                .is_some_and(|operation| operation.integer_input(key))
                            || crate::list_text::ListTextOperation::from_identity(action, version)
                                .is_some_and(|operation| {
                                    operation.input_type(key) == Some(Scalar::Integer)
                                })
                            || (crate::action::is_http_get(action, version) && key == "timeout")
                            || (action, version, key.as_str())
                                == (
                                    "var.set",
                                    lensweft_catalog::SET_VARIABLE_SCALAR_VERSION,
                                    "value",
                                );
                        let wait_duration_version = match (action, version, key.as_str()) {
                            (lensweft_catalog::SYSTEM_WAIT_ID, _, "duration")
                            | (
                                super::browser::WAIT_ID,
                                super::browser::VERSION,
                                "timeout" | "stable_ms",
                            ) => Some(version),
                            _ => None,
                        };
                        let confirm_timeout = (action, version, key.as_str())
                            == (
                                lensweft_catalog::SYSTEM_CONFIRM_ID,
                                lensweft_catalog::SYSTEM_CONFIRM_AUTHORING_VERSION,
                                "timeout",
                            );
                        Ok((
                            key.clone(),
                            project_action_input(
                                value,
                                allow_json,
                                wait_duration_version,
                                confirm_timeout,
                                allow_integer,
                            )?,
                        ))
                    })
                    .collect::<Projection<_>>()?,
                outputs: outputs
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), self::id(value)?)))
                    .collect::<Projection<_>>()?,
            };
            let action = Action::from_saved(action, version, bindings)
                .map_err(|_| ProjectionError::Unsupported("action fields"))?;
            Ok(Node::Action { id, action })
        }
        "for_each" => {
            only(
                node,
                &[
                    "kind", "id", "label", "disabled", "version", "items", "item", "cells", "body",
                ],
            )?;
            // Version 2 has the cells of the rows it goes through.
            let cells = match (node.get("version"), node.get("cells")) {
                (None, None) => Vec::new(),
                (Some(version), Some(cells))
                    if table_forms && version == 2 && cells != &json!([]) =>
                {
                    array(cells)?
                        .iter()
                        .map(|cell| {
                            let cell = cell
                                .as_object()
                                .ok_or(ProjectionError::Unsupported("loop cells"))?;
                            only(cell, &["column", "item"])?;
                            let column =
                                super::typed_table::column_from_json(required(cell, "column")?);
                            Ok(RowCell {
                                column: column.ok_or(ProjectionError::Unsupported("loop cells"))?,
                                item: self::id(required(cell, "item")?)?,
                            })
                        })
                        .collect::<Projection<_>>()?
                }
                _ => return Err(ProjectionError::Unsupported("loop version")),
            };
            Ok(Node::ForEach {
                id,
                cells,
                items: self::id(required(node, "items")?)?,
                item: self::id(required(node, "item")?)?,
                body: project_body(array(required(node, "body")?)?, metadata, table_forms)?,
            })
        }
        "call" => {
            only(
                node,
                &[
                    "kind", "id", "label", "disabled", "version", "subflow", "inputs", "outputs",
                ],
            )?;
            if unsigned_integer(required(node, "version")?)?.as_str() != "1" {
                return Err(ProjectionError::Unsupported("call version"));
            }
            let inputs = object(required(node, "inputs")?)?
                .iter()
                .map(|(key, input)| {
                    let key =
                        Id::new(key).map_err(|_| ProjectionError::Invalid("invalid input ID"))?;
                    Ok((key, project_call_input(input)?))
                });
            let outputs = object(required(node, "outputs")?)?.iter();
            let outputs = outputs.map(|(key, destination)| {
                let key =
                    Id::new(key).map_err(|_| ProjectionError::Invalid("invalid output ID"))?;
                Ok((key, self::id(destination)?))
            });
            Ok(Node::Call {
                id,
                subflow: self::id(required(node, "subflow")?)?,
                inputs: inputs.collect::<Projection<_>>()?,
                outputs: outputs.collect::<Projection<_>>()?,
            })
        }
        kind @ ("stop" | "break" | "continue") => {
            only(node, &["kind", "id", "label", "disabled", "version"])?;
            // Unversioned controls used to open read-only. Keep their exact bytes.
            if !matches!(node.get("version"), Some(Value::Number(n)) if n.as_str() == "1") {
                return Err(ProjectionError::Unsupported("control version"));
            }
            let kind = match kind {
                "stop" => crate::Control::Stop,
                "break" => crate::Control::Break,
                _ => crate::Control::Continue,
            };
            Ok(Node::Control { id, kind })
        }
        "try" => {
            only(
                node,
                &[
                    "kind",
                    "id",
                    "label",
                    "disabled",
                    "version",
                    "attempts",
                    "wait_seconds",
                    "body",
                    "catch",
                ],
            )?;
            if unsigned_integer(required(node, "version")?)?.as_str() != "1" {
                return Err(ProjectionError::Unsupported("Try version"));
            }
            let number = |key| {
                let text = unsigned_integer(required(node, key)?)?;
                let number = text.as_str().parse::<u8>();
                number.map_err(|_| ProjectionError::Unsupported("Try attempts"))
            };
            let retry = Retry::new(number("attempts")?, number("wait_seconds")?);
            Ok(Node::Try {
                id,
                retry: retry.ok_or(ProjectionError::Unsupported("Try attempts"))?,
                body: project_body(array(required(node, "body")?)?, metadata, table_forms)?,
                catch_body: project_body(array(required(node, "catch")?)?, metadata, table_forms)?,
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
                    "version",
                    "condition",
                    "then",
                    "else",
                ],
            )?;
            let then_body = array(required(node, "then")?)?;
            let else_body = array(required(node, "else")?)?;
            let condition = required(node, "condition")?;
            let Some(version) = node.get("version") else {
                return Ok(Node::If {
                    id,
                    condition: boolean_literal(condition)?,
                    then_body: project_body(then_body, metadata, table_forms)?,
                    else_body: project_body(else_body, metadata, table_forms)?,
                });
            };
            if unsigned_integer(version)?.as_str() != "2" {
                return Err(ProjectionError::Unsupported("If version"));
            }
            Ok(Node::IfV2 {
                id,
                condition: project_if_v2_condition(condition)?,
                then_body: project_body(then_body, metadata, table_forms)?,
                else_body: project_body(else_body, metadata, table_forms)?,
            })
        }
        _ => Err(ProjectionError::Unsupported("node kind")),
    }
}

/// The value of a workflow input. Saving writes it in this one form, so any
/// other spelling stays read-only.
fn project_saved_value(value: &Value) -> Projection<SavedValue> {
    let saved = || {
        let typed = value.as_object().filter(|typed| typed.len() == 2)?;
        let value = typed.get("value")?;
        match typed.get("type")?.as_str()? {
            "Text" => value.as_str().map(|text| SavedValue::Text(text.into())),
            "Boolean" => value.as_bool().map(SavedValue::Boolean),
            "Date" => Date::from_wire(value.as_str()?).map(SavedValue::Date),
            "Integer" => exact_i64(value.as_number()?).map(SavedValue::Integer),
            _ => None,
        }
    };
    saved().ok_or(ProjectionError::Unsupported(
        "variables, resources or subflows",
    ))
}

fn exact_i64(number: &serde_json::Number) -> Option<i64> {
    let amount = number.as_i64()?;
    (amount.to_string() == number.as_str()).then_some(amount)
}

/// Only an input of the workflow itself can have a saved value.
fn project_variable(value: &Value, can_be_saved: bool) -> Projection<Variable> {
    let var = object(value)?;
    let unsupported = ProjectionError::Unsupported("variables, resources or subflows");
    let known = ["id", "name", "type", "scope", "default"];
    only(var, &known[..if can_be_saved { 5 } else { 4 }])
        .map_err(|_| ProjectionError::Unsupported("variables, resources or subflows"))?;
    let ty = match text(required(var, "type")?)? {
        "Text" => Scalar::Text,
        "Boolean" => Scalar::Boolean,
        "Integer" => Scalar::Integer,
        "FilePath" => Scalar::FilePath,
        "FolderPath" => Scalar::FolderPath,
        "Date" => Scalar::Date,
        "DataTable" => Scalar::DataTable,
        "Record" => Scalar::Record,
        "JSON" => Scalar::Json,
        "List" => Scalar::List,
        "ExcelSession" => Scalar::ExcelSession,
        "WordSession" => Scalar::WordSession,
        "BrowserSession" => Scalar::BrowserSession,
        _ => return Err(unsupported),
    };
    let scope = match text(required(var, "scope")?)? {
        "input" => Scope::Input,
        "local" => Scope::Local,
        "output" => Scope::Output,
        _ => return Err(unsupported),
    };
    if matches!(
        ty,
        Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession
    ) && scope != Scope::Local
    {
        return Err(unsupported);
    }
    Ok(Variable {
        id: id(required(var, "id")?)?,
        name: text(required(var, "name")?)?.to_owned(),
        ty,
        scope,
    })
}

fn project_parts(value: &Value) -> Projection<Vec<MessagePart>> {
    let message = object(value)?;
    only(message, &["kind", "parts"])?;
    let parts = required(message, "parts")?
        .as_array()
        .filter(|parts| parts.len() <= crate::MAX_MESSAGE_PARTS)
        .ok_or(ProjectionError::Unsupported("message parts"))?;
    parts.iter().map(message_part).collect()
}

fn encode_parts(parts: &[MessagePart]) -> Value {
    let parts = parts.iter().map(encode_message_part).collect::<Vec<_>>();
    json!({"kind":"text_parts","parts":parts})
}

fn parts_bytes(parts: &[MessagePart]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            MessagePart::Literal(value) => value.len(),
            _ => part.reference().unwrap().0.as_str().len(),
        })
        .sum()
}

fn message_part(value: &Value) -> Projection<MessagePart> {
    let part = object(value)?;
    let kind = text(required(part, "kind")?)?;
    if kind == "literal" {
        only(part, &["kind", "value"])?;
        return Ok(MessagePart::Literal(
            text(required(part, "value")?)?.to_owned(),
        ));
    }
    only(part, &["kind", "id"])?;
    let source = id(required(part, "id")?)?;
    Ok(match kind {
        "text" => MessagePart::Text(source),
        "integer" => MessagePart::Integer(source),
        "boolean" => MessagePart::Boolean(source),
        "date" => MessagePart::Date(source),
        "row_count" => MessagePart::RowCount(source),
        _ => return Err(ProjectionError::Unsupported("message part")),
    })
}

fn encode_message_part(part: &MessagePart) -> Value {
    let (kind, id) = match part {
        MessagePart::Literal(value) => return json!({"kind":"literal","value":value}),
        MessagePart::Text(id) => ("text", id),
        MessagePart::Integer(id) => ("integer", id),
        MessagePart::Boolean(id) => ("boolean", id),
        MessagePart::Date(id) => ("date", id),
        MessagePart::RowCount(id) => ("row_count", id),
    };
    json!({"kind":kind,"id":id.as_str()})
}

fn project_action_input(
    value: &Value,
    allow_json: bool,
    wait_duration_version: Option<u32>,
    confirm_timeout: bool,
    allow_integer: bool,
) -> Projection<Input> {
    let binding = object(value)?;
    match text(required(binding, "kind")?)? {
        "variable" => {
            only(binding, &["kind", "id"])?;
            Ok(Input::Variable(id(required(binding, "id")?)?))
        }
        "literal" => {
            let typed = object(required(binding, "value")?)?;
            match text(required(typed, "type")?)? {
                "Text" => Ok(Input::Text(text(literal(value, "Text")?)?.to_owned())),
                "TargetRef" => {
                    crate::workflow::browser::TargetRef::from_value(literal(value, "TargetRef")?)
                        .map(Input::TargetRef)
                        .ok_or(ProjectionError::Unsupported("TargetRef literal"))
                }
                "JSON" if allow_json => {
                    super::JsonLiteral::from_projected(literal(value, "JSON")?.clone())
                        .map(Input::Json)
                        .map_err(|_| ProjectionError::Unsupported("JSON literal bounds"))
                }
                "FilePath" => Ok(Input::FilePath(
                    text(literal(value, "FilePath")?)?.to_owned(),
                )),
                "Date" => Date::from_wire(text(literal(value, "Date")?)?)
                    .map(Input::Date)
                    .ok_or(ProjectionError::Unsupported("date literal")),
                "Boolean" => boolean_literal(value).map(Input::Boolean),
                // Saving writes the i64, so any other spelling (`-0`) stays read-only.
                "Integer" if allow_integer => literal(value, "Integer")
                    .ok()
                    .and_then(Value::as_number)
                    .and_then(exact_i64)
                    .map(Input::Integer)
                    .ok_or(ProjectionError::Unsupported("Integer literal")),
                "Duration" if wait_duration_version == Some(1) => {
                    unsigned_integer(literal(value, "Duration")?)
                        .map(super::DurationLiteral::from_validated_unsigned)
                        .map(Input::Duration)
                        .map_err(|_| ProjectionError::Unsupported("Wait duration literal"))
                }
                "Duration"
                    if wait_duration_version
                        == Some(lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION) =>
                {
                    literal(value, "Duration")?
                        .as_number()
                        .and_then(|number| super::WaitDurationMillis::from_wire(number.as_str()))
                        .map(super::DurationLiteral::from_millis)
                        .map(Input::Duration)
                        .ok_or(ProjectionError::Unsupported("Wait milliseconds literal"))
                }
                "Duration" if confirm_timeout => literal(value, "Duration")?
                    .as_number()
                    .and_then(|number| super::ConfirmTimeoutMillis::from_wire(number.as_str()))
                    .map(super::DurationLiteral::from_confirm_timeout)
                    .map(Input::Duration)
                    .ok_or(ProjectionError::Unsupported("Confirm milliseconds literal")),
                _ => Err(ProjectionError::Unsupported("literal type")),
            }
        }
        _ => Err(ProjectionError::Unsupported("binding kind")),
    }
}

fn project_call_input(value: &Value) -> Projection<Input> {
    if value.get("kind").and_then(Value::as_str) == Some("text_parts") {
        return project_parts(value).map(Input::TextParts);
    }
    if let Ok(path) = literal(value, "FolderPath") {
        return Ok(Input::FolderPath(text(path)?.to_owned()));
    }
    project_action_input(value, false, None, false, true)
}

fn project_if_v2_condition(value: &Value) -> Projection<IfV2Condition> {
    let binding = object(value)?;
    match text(required(binding, "kind")?)? {
        "literal" => Ok(IfV2Condition::Literal(boolean_literal(value)?)),
        "variable" => {
            only(binding, &["kind", "id"])?;
            Ok(IfV2Condition::Variable(id(required(binding, "id")?)?))
        }
        "rules" => super::if_rules::IfRules::from_json(value)
            .map(IfV2Condition::Rules)
            .ok_or(ProjectionError::Unsupported("If rules")),
        _ => Err(ProjectionError::Unsupported("If condition binding kind")),
    }
}

// If conditions and catalog input literals share exact typed Boolean decoding.
// Neither an unselected field nor a non-Boolean payload is explicit false.
fn boolean_literal(value: &Value) -> Projection<bool> {
    literal(value, "Boolean")?
        .as_bool()
        .ok_or(ProjectionError::Invalid("expected a Boolean literal"))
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

/// Of a layout that was checked when it was opened.
pub(super) fn orientation(layout: &Value) -> Orientation {
    match layout.get("orientation").and_then(Value::as_str) {
        Some("horizontal") => Orientation::Horizontal,
        _ => Orientation::Vertical,
    }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum EncodeDepth {
    Persisted,
    TextInsertCapacity,
    UndoCapacity,
}

pub(super) fn encode(
    editor: &EditorSession,
    metadata: &Metadata,
) -> Result<Vec<u8>, WorkflowError> {
    encode_with_depth(editor, metadata, EncodeDepth::Persisted)
}

// No draft bytes are returned from this capacity-only internal probe.
// Save/Open keep using the strict projection, with the same exact byte budget.
pub(super) fn check_text_insert_capacity(
    editor: &EditorSession,
    metadata: &Metadata,
) -> Result<(), WorkflowError> {
    encode_with_depth(editor, metadata, EncodeDepth::TextInsertCapacity).map(|_| ())
}

// Undo may revisit an admitted draft with fields too deep to persist.
// Count the complete restored wire, but never expose those bytes to Save.
pub(super) fn check_undo_capacity(
    editor: &EditorSession,
    metadata: &Metadata,
) -> Result<(), WorkflowError> {
    encode_with_depth(editor, metadata, EncodeDepth::UndoCapacity).map(|_| ())
}

fn encode_with_depth(
    editor: &EditorSession,
    metadata: &Metadata,
    depth_check: EncodeDepth,
) -> Result<Vec<u8>, WorkflowError> {
    let document = editor.document();
    let mut budget = MAX_WORKFLOW_BYTES;
    let body = encode_body(
        document.body(),
        &metadata.nodes,
        2,
        &mut budget,
        depth_check,
    )?;
    // The root, the list of subflows, a subflow, its body: the steps come next.
    let subflows = document
        .subflows()
        .iter()
        .map(|subflow| {
            let (document, look) = (&subflow.document, &subflow.look);
            let body = document.body();
            let body = encode_body(body, &look.nodes, 4, &mut budget, depth_check)?;
            Ok(json!({
                "id": document.id().as_str(),
                "name": subflow.name,
                "variables": encode_variables(document),
                "layout": look.layout,
                "body": body,
            }))
        })
        .collect::<Result<Vec<_>, WorkflowError>>()?;
    let root = json!({
        "schema_version": SCHEMA_VERSION,
        "workflow_id": document.id().as_str(),
        "name": metadata.name,
        "revision": document.revision(),
        "variables": encode_variables(document),
        "resources": [],
        "subflows": subflows,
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

fn encode_variables(document: &WorkflowDocument) -> Vec<Value> {
    let encode = |var: &Variable| {
        let ty = match var.ty {
            Scalar::Text => "Text",
            Scalar::Boolean => "Boolean",
            Scalar::Integer => "Integer",
            Scalar::FilePath => "FilePath",
            Scalar::FolderPath => "FolderPath",
            Scalar::Date => "Date",
            Scalar::DataTable => "DataTable",
            Scalar::Record => "Record",
            Scalar::Json => "JSON",
            Scalar::List => "List",
            Scalar::ExcelSession => "ExcelSession",
            Scalar::WordSession => "WordSession",
            Scalar::BrowserSession => "BrowserSession",
        };
        let scope = match var.scope {
            Scope::Input => "input",
            Scope::Output => "output",
            Scope::Local => "local",
        };
        let mut wire = json!({"id": var.id.as_str(), "name": var.name, "type": ty, "scope": scope});
        if let Some(saved) = document.saved_value(&var.id) {
            let value = match saved {
                SavedValue::Text(text) => json!(text),
                SavedValue::Integer(amount) => json!(amount),
                SavedValue::Boolean(yes) => json!(yes),
                SavedValue::Date(date) => json!(date.to_string()),
            };
            wire["default"] = json!({"type": ty, "value": value});
        }
        wire
    };
    document.variables().iter().map(encode).collect()
}

fn encode_body(
    body: &[Node],
    metadata: &HashMap<Id, Object>,
    depth: usize,
    budget: &mut usize,
    depth_check: EncodeDepth,
) -> Result<Vec<Value>, WorkflowError> {
    body.iter()
        .map(|node| {
            let (wire_depth, payload_len) = match node {
                Node::Action {
                    action: Action::Log { message },
                    ..
                } => (4, message.len()),
                Node::Action {
                    action: Action::Catalog(node),
                    ..
                } => {
                    // Match encode_bindings: outputs.<key> is a bare ID, while
                    // inputs.<key>.id and inputs.<key>.value.value nest further.
                    let mut levels = if node.bindings.outputs.is_empty() {
                        1
                    } else {
                        2
                    };
                    let mut bytes = 0;
                    for input in node.bindings.inputs.values() {
                        let (extra, len) = match input {
                            Input::TextParts(_) => {
                                return Err(WorkflowError::Invalid("parts outside Call"))
                            }
                            Input::Variable(_) => (3, 0),
                            Input::Boolean(_) => (4, 0),
                            Input::Date(_) => (4, Date::WIRE_LEN),
                            Input::Integer(amount) => (4, amount.to_string().len()),
                            Input::Duration(duration) => (4, duration.as_wire().len()),
                            Input::Json(literal) => (4 + literal.depth, literal.bytes),
                            // List payload array -> tagged element -> value.
                            Input::PdfPageList(pages) => (6, pages.typed_bytes()),
                            Input::FilePathList(files) => (6, files.typed_bytes()),
                            Input::Text(s) | Input::FilePath(s) | Input::FolderPath(s) => {
                                (4, s.len())
                            }
                            Input::TargetRef(target) => (5, target.to_value().to_string().len()),
                        };
                        levels = levels.max(extra);
                        bytes += len;
                    }
                    if let Some(parts) = node.message_parts() {
                        levels = levels.max(5);
                        bytes += parts_bytes(parts);
                    }
                    if let Some(columns) = &node.sort_columns {
                        levels = levels.max(2 + columns.depth);
                        bytes += columns.bytes;
                    }
                    (levels, bytes)
                }
                Node::ForEach {
                    items, item, cells, ..
                } => {
                    let cells_len = cells.iter().map(|cell| {
                        let identity = cell.column.identity_fields();
                        let identity = identity.iter().map(|(_, value)| value.len());
                        identity.sum::<usize>() + cell.item.as_str().len()
                    });
                    let bytes = items.as_str().len() + item.as_str().len();
                    let levels = if cells.is_empty() { 1 } else { 4 };
                    (levels, bytes + cells_len.sum::<usize>())
                }
                Node::Control { .. } => (0, 0),
                Node::Try { .. } => (1, 16),
                Node::Call {
                    subflow,
                    inputs,
                    outputs,
                    ..
                } => {
                    let mut levels = 4;
                    let inputs = inputs.iter().map(|(key, input)| {
                        let len = match input {
                            Input::Text(s) | Input::FilePath(s) | Input::FolderPath(s) => s.len(),
                            Input::TextParts(parts) => {
                                levels = 5;
                                parts_bytes(parts)
                            }
                            Input::Variable(id) => id.as_str().len(),
                            _ => 0,
                        };
                        key.as_str().len() + len
                    });
                    let outputs = outputs.iter();
                    let outputs = outputs.map(|(key, to)| key.as_str().len() + to.as_str().len());
                    let bytes = inputs.sum::<usize>() + outputs.sum::<usize>();
                    (levels, subflow.as_str().len() + bytes)
                }
                Node::If { .. }
                | Node::IfV2 {
                    condition: IfV2Condition::Literal(_),
                    ..
                } => (3, 0),
                Node::IfV2 {
                    condition: IfV2Condition::Variable(id),
                    ..
                } => (2, id.as_str().len()),
                // The condition, its list, a rule, the list of its values and
                // one of them.
                Node::IfV2 {
                    condition: IfV2Condition::Rules(rules),
                    ..
                } => (6, rules.wire_bytes()),
            };
            // Only field depth can be waived. Keep the bound on recursive
            // branch traversal even when measuring an Undo candidate.
            let check_fields = match depth_check {
                EncodeDepth::Persisted => true,
                EncodeDepth::TextInsertCapacity => !matches!(node, Node::Action { action, .. }
                    if crate::text_insert_preflights_capacity_only(action)),
                EncodeDepth::UndoCapacity => false,
            };
            if depth > MAX_JSON_DEPTH || (check_fields && depth + wire_depth > MAX_JSON_DEPTH) {
                return Err(WorkflowError::TooDeep);
            }
            // A lower bound on encoded size, before allocating the wire tree.
            *budget = budget
                .checked_sub(payload_len + 64)
                .ok_or(WorkflowError::TooLarge)?;

            let mut wire = metadata.get(node.id()).cloned().unwrap_or_default();
            wire.insert("id".into(), json!(node.id().as_str()));
            match node {
                Node::Control { kind, .. } => {
                    wire.insert("kind".into(), json!(kind.wire()));
                    wire.insert("version".into(), json!(1));
                }
                Node::Action { action, .. } => {
                    let (inputs, outputs) = encode_bindings(action);
                    wire.insert("kind".into(), json!("action"));
                    wire.insert("action".into(), json!(action.id()));
                    wire.insert("version".into(), json!(action.version()));
                    wire.insert("inputs".into(), inputs);
                    wire.insert("outputs".into(), outputs);
                }
                Node::ForEach {
                    items,
                    item,
                    cells,
                    body,
                    ..
                } => {
                    wire.insert("kind".into(), json!("for_each"));
                    // A loop over a table without cells is told by its table.
                    if !cells.is_empty() {
                        let cells = cells.iter().map(|cell| {
                            let column = super::typed_table::column_json(&cell.column);
                            json!({"column": column, "item": cell.item.as_str()})
                        });
                        wire.insert("version".into(), json!(2));
                        wire.insert("cells".into(), cells.collect());
                    }
                    wire.insert("items".into(), json!(items.as_str()));
                    wire.insert("item".into(), json!(item.as_str()));
                    wire.insert(
                        "body".into(),
                        Value::Array(encode_body(body, metadata, depth + 2, budget, depth_check)?),
                    );
                }
                Node::Try {
                    retry,
                    body,
                    catch_body,
                    ..
                } => {
                    wire.insert("kind".into(), json!("try"));
                    wire.insert("version".into(), json!(1));
                    wire.insert("attempts".into(), json!(retry.attempts()));
                    wire.insert("wait_seconds".into(), json!(retry.wait_seconds()));
                    for (role, body) in [("body", body), ("catch", catch_body)] {
                        wire.insert(
                            role.into(),
                            Value::Array(encode_body(
                                body,
                                metadata,
                                depth + 2,
                                budget,
                                depth_check,
                            )?),
                        );
                    }
                }
                Node::Call {
                    subflow,
                    inputs,
                    outputs,
                    ..
                } => {
                    let inputs = inputs.iter().map(|(key, input)| {
                        let wire = match input {
                            Input::TextParts(parts) => encode_parts(parts),
                            Input::Text(text) => typed_literal("Text", text),
                            Input::FilePath(path) => typed_literal("FilePath", path),
                            Input::FolderPath(path) => typed_literal("FolderPath", path),
                            Input::Boolean(flag) => typed_literal("Boolean", flag),
                            Input::Integer(number) => typed_literal("Integer", number),
                            Input::Date(date) => typed_literal("Date", date.to_string()),
                            Input::Variable(id) => json!({"kind":"variable","id":id.as_str()}),
                            // `check_call` admits no other value.
                            Input::Duration(_)
                            | Input::Json(_)
                            | Input::PdfPageList(_)
                            | Input::FilePathList(_)
                            | Input::TargetRef(_) => {
                                return Err(WorkflowError::Invalid("value of a call"));
                            }
                        };
                        Ok((key.as_str().to_owned(), wire))
                    });
                    let outputs = outputs.iter();
                    let outputs =
                        outputs.map(|(key, to)| (key.as_str().into(), json!(to.as_str())));
                    wire.insert("kind".into(), json!("call"));
                    wire.insert("version".into(), json!(1));
                    wire.insert("subflow".into(), json!(subflow.as_str()));
                    wire.insert(
                        "inputs".into(),
                        inputs.collect::<Result<_, WorkflowError>>()?,
                    );
                    wire.insert("outputs".into(), Value::Object(outputs.collect()));
                }
                Node::If { condition, .. } => {
                    wire.insert("kind".into(), json!("if"));
                    wire.insert("condition".into(), typed_literal("Boolean", condition));
                }
                Node::IfV2 { condition, .. } => {
                    wire.insert("kind".into(), json!("if"));
                    wire.insert("version".into(), json!(2));
                    let condition = match condition {
                        IfV2Condition::Literal(value) => typed_literal("Boolean", value),
                        IfV2Condition::Variable(id) => json!({"kind":"variable","id":id.as_str()}),
                        IfV2Condition::Rules(rules) => rules.to_json(),
                    };
                    wire.insert("condition".into(), condition);
                }
            }
            if let Some((then_body, else_body)) = node.if_branches() {
                for (role, body) in [("then", then_body), ("else", else_body)] {
                    wire.insert(
                        role.into(),
                        Value::Array(encode_body(body, metadata, depth + 2, budget, depth_check)?),
                    );
                }
            }
            Ok(Value::Object(wire))
        })
        .collect()
}

pub(super) fn encode_bindings(action: &Action) -> (Value, Value) {
    match action {
        Action::Log { message } => (json!({"message":typed_literal("Text",message)}), json!({})),
        Action::Catalog(node) => {
            if let Some(parts) = node.message_parts() {
                return (json!({"message":encode_parts(parts)}), json!({}));
            }
            let mut inputs: Object = node
                .bindings
                .inputs
                .iter()
                .map(|(key, value)| {
                    let wire = match value {
                        Input::TextParts(_) => unreachable!("Call-only binding"),
                        Input::Text(text) => typed_literal("Text", text),
                        Input::FilePath(path) => typed_literal("FilePath", path),
                        Input::FolderPath(path) => typed_literal("FolderPath", path),
                        Input::Boolean(flag) => typed_literal("Boolean", flag),
                        Input::Date(date) => typed_literal("Date", date.to_string()),
                        Input::Integer(amount) => typed_literal("Integer", amount),
                        Input::Duration(duration) => {
                            typed_literal("Duration", duration.as_number())
                        }
                        // Closed table transactions validate keys as a catalog List.
                        // No key list grants live schema authority.
                        Input::Json(literal)
                            if matches!(
                                node.id,
                                super::group_join::join::ID
                                    | super::group_join::group::ID
                                    | super::deduplicate_binding::ID
                            ) && node.version == 1
                                && key == "keys" =>
                        {
                            typed_literal("List", literal.as_value())
                        }
                        Input::Json(literal) => typed_literal("JSON", literal.as_value()),
                        Input::PdfPageList(pages) => json!({
                            "kind": "literal", "value": pages.to_typed_value()
                        }),
                        Input::FilePathList(files) => json!({
                            "kind": "literal", "value": files.to_typed_value()
                        }),
                        Input::TargetRef(target) => typed_literal("TargetRef", target.to_value()),
                        Input::Variable(id) => json!({"kind":"variable","id":id.as_str()}),
                    };
                    (key.clone(), wire)
                })
                .collect();
            if let Some(columns) = &node.sort_columns {
                inputs.insert("columns".into(), columns.as_value().clone());
            }
            let outputs = node
                .bindings
                .outputs
                .iter()
                .map(|(key, id)| (key.clone(), json!(id.as_str())))
                .collect();
            (Value::Object(inputs), Value::Object(outputs))
        }
    }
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

#[cfg(test)]
mod boolean_projection_tests {
    use super::*;
    use crate::workflow::{decode, OpenedWorkflow};
    use crate::{Binding, Command, EditError};

    fn file_exists_fixture(condition: Value, scope: &str, scalar: &str) -> Value {
        json!({
            "schema_version": 1, "workflow_id": "bools", "revision": 7, "name": "Synthetic Bool",
            "resources": [], "subflows": [], "layout": {"positions": {}},
            "variables": [{"id": "result", "name": "Result", "scope": scope, "type": scalar}],
            "body": [
                {"kind": "if", "id": "test", "condition": condition, "then": [], "else": []},
                {"kind": "action", "id": "exists", "action": "file.exists", "version": 1,
                 "inputs": {"path": {"kind": "literal", "value": {"type": "FilePath", "value": "synthetic.txt"}}},
                 "outputs": {"exists": "result"}}
            ],
        })
    }

    fn condition(value: Value) -> Value {
        json!({"kind": "literal", "value": {"type": "Boolean", "value": value}})
    }

    #[test]
    fn explicit_false_and_true_remain_typed_through_both_projection_routes() {
        for flag in [false, true] {
            let literal = condition(flag.into());
            assert!(
                matches!(project_action_input(&literal, false, None, false, false), Ok(Input::Boolean(v)) if v == flag)
            );
            for scope in ["local", "output"] {
                let bytes =
                    serde_json::to_vec(&file_exists_fixture(literal.clone(), scope, "Boolean"))
                        .unwrap();
                let Ok(OpenedWorkflow::Editable(mut draft)) = decode(&bytes) else {
                    panic!("typed If with writable Boolean output must be editable")
                };
                let body = draft.editor().document().body().to_vec();
                assert!(matches!(body[0], Node::If { condition, .. } if condition == flag));
                let apply = |revision, selected: &str, value| Command::SetBinding {
                    workflow: Id::new("bools").unwrap(),
                    revision,
                    node_id: Id::new(selected).unwrap(),
                    binding: Binding::Condition(value),
                };
                let initial_wire = draft.to_bytes().unwrap();
                draft.dispatch(apply(7, "test", flag)).unwrap();
                assert_eq!(draft.to_bytes().unwrap(), initial_wire);
                assert_eq!(draft.editor().undo_depth(), 0);
                assert!(draft.dispatch(apply(7, "exists", !flag)).is_err());
                assert_eq!(draft.to_bytes().unwrap(), initial_wire);
                draft.dispatch(apply(7, "test", !flag)).unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                let changed_wire = draft.to_bytes().unwrap();
                assert_eq!(
                    draft.dispatch(apply(7, "test", flag)),
                    Err(EditError::StaleRevision {
                        expected: 7,
                        actual: 8
                    })
                );
                assert_eq!(draft.to_bytes().unwrap(), changed_wire);
                let Ok(OpenedWorkflow::Editable(reopened)) = decode(&changed_wire) else {
                    panic!("expected editable")
                };
                assert!(
                    matches!(reopened.editor().document().body()[0], Node::If {condition, ..} if condition != flag)
                );
                assert_eq!(reopened.to_bytes().unwrap(), changed_wire);
                assert_eq!(reopened.editor().document().body()[1], body[1]);
                draft.dispatch(Command::Undo).unwrap();
                assert_eq!(draft.editor().document().body(), &body);
                assert_eq!(draft.editor().undo_depth(), 0);
            }
        }
    }

    #[test]
    fn missing_and_non_boolean_values_never_become_false() {
        for payload in [json!(null), json!("false"), json!(0), json!([]), json!({})] {
            let literal = condition(payload);
            assert!(matches!(
                project_action_input(&literal, false, None, false, false),
                Err(ProjectionError::Invalid("expected a Boolean literal"))
            ));
            let bytes =
                serde_json::to_vec(&file_exists_fixture(literal, "output", "Boolean")).unwrap();
            assert!(matches!(
                decode(&bytes),
                Err(WorkflowError::Invalid("expected a Boolean literal"))
            ));
        }
        let mut missing = file_exists_fixture(condition(false.into()), "output", "Boolean");
        missing["body"][0]
            .as_object_mut()
            .unwrap()
            .remove("condition");
        assert!(matches!(
            decode(&serde_json::to_vec(&missing).unwrap()),
            Err(WorkflowError::Invalid("condition"))
        ));
        let mut malformed_payload = condition(false.into());
        malformed_payload["value"]
            .as_object_mut()
            .unwrap()
            .remove("value");
        assert!(matches!(
            project_action_input(&malformed_payload, false, None, false, false),
            Err(ProjectionError::Invalid("value"))
        ));
        let variable = json!({"kind": "variable", "id": "result"});
        assert!(matches!(
            project_action_input(&variable, false, None, false, false),
            Ok(Input::Variable(_))
        ));
        let bytes =
            serde_json::to_vec(&file_exists_fixture(variable, "output", "Boolean")).unwrap();
        let Ok(OpenedWorkflow::ReadOnly(saved)) = decode(&bytes) else {
            panic!("If only admits a literal")
        };
        assert_eq!(saved.original_bytes(), bytes);
    }

    #[test]
    fn boolean_output_still_requires_writable_exact_type() {
        for (scope, ty) in [("input", "Boolean"), ("local", "Text"), ("output", "Text")] {
            let bytes =
                serde_json::to_vec(&file_exists_fixture(condition(false.into()), scope, ty))
                    .unwrap();
            let Ok(OpenedWorkflow::ReadOnly(saved)) = decode(&bytes) else {
                panic!("non-writable or wrong-type Boolean output must not be editable")
            };
            assert_eq!(saved.original_bytes(), bytes);
        }
    }
}

#[cfg(test)]
mod excel_session_projection_tests {
    use super::*;
    use crate::workflow::{decode, OpenedWorkflow};

    fn literal(kind: &str, payload: Value) -> Value {
        json!({"kind": "literal", "value": {"type": kind, "value": payload}})
    }

    fn authored_workflow() -> Value {
        json!({
            "schema_version": 1, "workflow_id": "excel_wire", "name": "Synthetic Excel wire",
            "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
            "variables": [
                {"id": "book", "name": "Worksheet session", "scope": "local", "type": "ExcelSession"},
                {"id": "data", "name": "Worksheet result", "scope": "output", "type": "DataTable"}
            ],
            "body": [
                {"kind": "action", "id": "create", "action": "excel.create", "version": 1,
                 "inputs": {}, "outputs": {"session": "book"}},
                {"kind": "action", "id": "read", "action": "excel.read_range", "version": 1,
                 "inputs": {"session": {"kind": "variable", "id": "book"},
                            "sheet": literal("Text", json!(" Opaque sheet ")),
                            "range": literal("Text", json!(" A1:B3 "))},
                 "outputs": {"table": "data"}},
                {"kind": "action", "id": "close", "action": "excel.close", "version": 1,
                 "inputs": {"session": {"kind": "variable", "id": "book"},
                            "save": literal("Boolean", json!(false))},
                 "outputs": {}}
            ]
        })
    }

    #[test]
    fn excel_session_projection_round_trips_only_the_approved_symbolic_wire() {
        let fixture = authored_workflow();
        let bytes = serde_json::to_vec(&fixture).unwrap();
        let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
            panic!("exact symbolic Excel lifecycle should reopen");
        };
        let variable = &draft.editor().document().variables()[0];
        assert_eq!(
            (variable.ty, variable.scope),
            (Scalar::ExcelSession, Scope::Local)
        );
        let roundtrip: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(roundtrip, fixture);

        let mut variants = Vec::new();
        for scope in ["input", "output"] {
            let mut invalid = fixture.clone();
            invalid["variables"][0]["scope"] = json!(scope);
            variants.push(invalid);
        }
        let mut invalid = fixture.clone();
        invalid["body"][1]["inputs"]["session"] = literal("ExcelSession", json!("book"));
        variants.push(invalid);
        let mut invalid = fixture.clone();
        invalid["body"][1]["inputs"]["sheet"] = json!({"kind": "variable", "id": "sheet"});
        variants.push(invalid);
        let mut invalid = fixture.clone();
        invalid["body"][2]["inputs"]["save"] = literal("Boolean", json!(true));
        variants.push(invalid);
        let mut invalid = fixture.clone();
        invalid["body"][2]["version"] = json!(2);
        variants.push(invalid);
        let mut invalid = fixture.clone();
        invalid["variables"][0]["default"] = literal("ExcelSession", json!("book"));
        variants.push(invalid);
        for variant in variants {
            let original = serde_json::to_vec(&variant).unwrap();
            let OpenedWorkflow::ReadOnly(retained) = decode(&original).unwrap() else {
                panic!("unsupported Excel session wire must fail closed: {variant}");
            };
            assert_eq!(retained.original_bytes(), original);
        }
    }
}
