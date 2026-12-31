//! Studio's bounded, non-executing table projection. Generic import and
//! ordinary catalog construction remain closed. Never restore an issuer,
//! receipt, row or output authority from persisted configuration.
use lensweft_catalog::{DATA_LOOKUP_ID, DATA_MAP_COLUMNS_ID};
use std::{collections::HashSet, path::Path};

use lensweft_catalog::{FieldType, Role};
use serde_json::{Map, Value};

use super::ColumnRef;
use crate::workflow::{
    absolute_destination, decode_owned, deduplicate_binding as dedup,
    group_join::{group, join},
    predicate, read_regular, sort_binding, typed_join, typed_table, v1, JsonLiteral,
    OpenedWorkflow, WorkflowError, MAX_WORKFLOW_BYTES,
};
use crate::{Action, Bindings, CatalogAction, Id, Input, Node, WorkflowDocument};

/// Explicitly opt into the native table Properties route. This accepts only
/// exact table forms; generic Open retains unsupported actions byte for byte.
pub fn open_for_authoring(path: impl AsRef<Path>) -> Result<OpenedWorkflow, WorkflowError> {
    let path = absolute_destination(path.as_ref())?;
    let bytes = read_regular(&path)?;
    decode_owned(bytes, Some(path), true)
}

/// The same exact table forms from pinned bytes, for a run of this revision. The
/// column identities stay untrusted: the host must still resolve each one.
pub fn decode_for_run(bytes: &[u8]) -> Result<OpenedWorkflow, WorkflowError> {
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(WorkflowError::TooLarge);
    }
    decode_owned(bytes.to_vec(), None, true)
}

fn literal(node: &CatalogAction, key: &str, kind: &str) -> Option<String> {
    let value = match node.bindings.inputs.get(key)? {
        Input::Json(v) => v.as_value().clone(),
        Input::Text(v) => Value::String(v.clone()),
        _ => return None,
    };
    Some(serde_json::json!({"kind":"literal","value":{"type":kind,"value":value}}).to_string())
}

/// Checked configuration only. Keys must be found among the live columns with
/// `find_saved_columns` before they can be used.
pub fn grouping_options(node: &CatalogAction) -> Option<(Vec<ColumnRef>, Option<String>)> {
    let keys = literal(node, "keys", "List")?;
    match node.id {
        group::ID => {
            let options =
                group::parse_group_options(&keys, &literal(node, "aggregations", "JSON")?).ok()?;
            Some((
                options.ordered_keys().to_vec(),
                Some(options.count_alias().to_owned()),
            ))
        }
        dedup::ID => {
            let options =
                dedup::parse_deduplicate_literals(&keys, &literal(node, "policy", "Text")?).ok()?;
            Some((options.ordered_keys().to_vec(), None))
        }
        _ => None,
    }
}

pub fn join_options(node: &CatalogAction) -> Option<join::JoinOptions> {
    join::parse_join_options(
        &literal(node, "keys", "List")?,
        &literal(node, "mode", "Text")?,
        &literal(node, "cardinality", "Text")?,
    )
    .ok()
}

/// The names of the columns that this table step works with, as they are saved.
pub fn used_names(node: &CatalogAction) -> HashSet<String> {
    let columns = references(node).unwrap_or_default();
    let names = columns.iter().filter_map(ColumnRef::saved_name);
    names.map(str::to_owned).collect()
}

/// Whether each column of this table step is saved with its name. Without one
/// the step asks for its columns again after the workflow is reopened.
pub fn keeps_names(node: &CatalogAction) -> Option<bool> {
    Some(
        references(node)?
            .iter()
            .all(|column| column.saved_name().is_some()),
    )
}

pub(super) fn references(node: &CatalogAction) -> Option<Vec<ColumnRef>> {
    let variable = |key: &str| match node.bindings.inputs.get(key)? {
        Input::Variable(id) => Some(id),
        _ => None,
    };
    if node.id == join::ID {
        let left = variable("left")?;
        let right = variable("right")?;
        if typed_join::is_typed_join(node.id, node.version)
            || typed_join::is_compare(node.id, node.version)
        {
            let join = typed_join::saved_typed_join(node);
            let compare = typed_join::saved_compare(node);
            let [from_left, from_right] = match &compare {
                Some(step) => step.references(),
                None => join.as_ref()?.references(),
            };
            if left == right
                || from_left.iter().any(|c| &c.table_id != left)
                || from_right.iter().any(|c| &c.table_id != right)
            {
                return None;
            }
            return Some(from_left.into_iter().chain(from_right).cloned().collect());
        }
        let options = join_options(node)?;
        if left == right
            || options
                .paired_keys()
                .any(|(a, b)| &a.table_id != left || &b.table_id != right)
        {
            return None;
        }
        return Some(
            options
                .paired_keys()
                .flat_map(|(a, b)| [a.clone(), b.clone()])
                .collect(),
        );
    }
    let table = variable("table")?;
    let columns: Vec<_> = match node.id {
        _ if typed_table::is_typed_table(node.id, node.version) => {
            let config = typed_table::saved_typed_table(node)?;
            let columns = config.columns().into_iter();
            columns.map(|(column, _)| column.clone()).collect()
        }
        sort_binding::SORT_ID => sort_binding::saved_sort_keys(node)?
            .into_iter()
            .map(|k| k.column)
            .collect(),
        predicate::FILTER_ID | predicate::VALIDATE_ID => {
            let key = if node.id == predicate::FILTER_ID {
                "condition"
            } else {
                "schema"
            };
            let Input::Json(literal) = node.bindings.inputs.get(key)? else {
                return None;
            };
            predicate::saved_predicate_rules(literal, table)?
                .into_iter()
                .map(|(c, _, _)| c)
                .collect()
        }
        _ => grouping_options(node)?.0,
    };
    columns
        .iter()
        .all(|c| &c.table_id == table)
        .then_some(columns)
}

/// The columns that a loop gives to its steps.
pub(super) fn loop_columns(node: &Node) -> impl Iterator<Item = &ColumnRef> {
    let cells = match node {
        Node::ForEach { cells, .. } => cells.as_slice(),
        _ => &[],
    };
    cells.iter().map(|cell| &cell.column)
}

/// The columns of one step or loop.
pub(super) fn columns_of(document: &WorkflowDocument, id: &Id) -> Option<Vec<ColumnRef>> {
    let node = crate::all_nodes(document.body()).find(|node| node.id() == id)?;
    match node {
        Node::Action {
            action: Action::Catalog(node),
            ..
        } => references(node),
        _ => Some(loop_columns(node).cloned().collect()),
    }
}

// Namespaces are process-local. Even on a fresh process the next deliberate
// Define must never accidentally resolve an imported key by reusing its ID.
pub(super) fn reserved_providers(doc: &WorkflowDocument) -> HashSet<String> {
    crate::all_nodes(doc.body())
        .filter_map(|n| match n {
            Node::Action {
                action: Action::Catalog(node),
                ..
            } if node.id == sort_binding::SORT_ID
                || crate::workflow::tabular_successor_requires_active_route(
                    node.id,
                    node.version,
                ) =>
            {
                references(node)
            }
            _ => None,
        })
        .flatten()
        .chain(crate::all_nodes(doc.body()).flat_map(loop_columns).cloned())
        .map(|c| c.provider_id)
        .collect()
}

pub(in crate::workflow) fn project(
    id: &str,
    version: u32,
    inputs: &Map<String, Value>,
    outputs: &Map<String, Value>,
) -> Option<Action> {
    let (id, fields) = match id {
        sort_binding::SORT_ID => (
            sort_binding::SORT_ID,
            sort_binding::sort_authoring_fields()?.to_vec(),
        ),
        predicate::FILTER_ID => (
            predicate::FILTER_ID,
            predicate::filter_authoring_fields()?.to_vec(),
        ),
        predicate::VALIDATE_ID => (
            predicate::VALIDATE_ID,
            predicate::validate_authoring_fields()?.to_vec(),
        ),
        group::ID if typed_table::is_typed_table(id, version) => (
            group::ID,
            lensweft_catalog::TYPED_GROUP_FIELDS.iter().collect(),
        ),
        DATA_MAP_COLUMNS_ID if typed_table::is_typed_table(id, version) => (
            DATA_MAP_COLUMNS_ID,
            lensweft_catalog::TYPED_GROUP_FIELDS.iter().collect(),
        ),
        DATA_LOOKUP_ID if typed_table::is_typed_table(id, version) => (
            DATA_LOOKUP_ID,
            lensweft_catalog::TYPED_LOOKUP_FIELDS.iter().collect(),
        ),
        group::ID => (group::ID, group::group_v1_fields()?.to_vec()),
        dedup::ID => (dedup::ID, dedup::deduplicate_v1_fields()?.to_vec()),
        join::ID if typed_join::is_compare(id, version) => {
            (join::ID, lensweft_catalog::COMPARE_FIELDS.iter().collect())
        }
        join::ID if typed_join::is_typed_join(id, version) => (
            join::ID,
            lensweft_catalog::TYPED_JOIN_FIELDS.iter().collect(),
        ),
        join::ID => (join::ID, join::join_v1_fields()?.to_vec()),
        _ => return None,
    };
    if version != 1
        && !typed_table::is_typed_table(id, version)
        && !typed_join::is_typed_join(id, version)
        && !typed_join::is_compare(id, version)
    {
        return None;
    }
    let mut bindings = Bindings::default();
    let mut sort_columns = None;
    let mut destinations = HashSet::new();
    for field in fields {
        let key = field.key;
        if field.role == Role::Output {
            let dest = Id::new(outputs.get(key)?.as_str()?).ok()?;
            if !destinations.insert(dest.clone()) {
                return None;
            }
            bindings.outputs.insert(key.into(), dest);
            continue;
        }
        let wire = inputs.get(key)?;
        let body = &wire["value"]["value"];
        let input = match field.ty {
            FieldType::DataTable => Input::Variable(Id::new(wire["id"].as_str()?).ok()?),
            FieldType::Text => Input::Text(body.as_str()?.to_owned()),
            FieldType::List if id == sort_binding::SORT_ID => {
                sort_columns = Some(JsonLiteral::from_projected(wire.clone()).ok()?);
                continue;
            }
            FieldType::List | FieldType::JSON => {
                Input::Json(JsonLiteral::from_projected(body.clone()).ok()?)
            }
            _ => return None,
        };
        bindings.inputs.insert(key.into(), input);
    }
    let node = CatalogAction {
        id,
        version,
        bindings,
        text_parts: None,
        sort_columns,
    };
    references(&node)?;
    let action = Action::Catalog(Box::new(node));
    // Enforce the full closed envelopes, including directed keys, kind,
    // type, and the absence of extra fields before returning an editable node.
    let (i, o) = v1::encode_bindings(&action);
    (i.as_object()? == inputs && o.as_object()? == outputs).then_some(action)
}
