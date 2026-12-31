//! Shared, non-executing provenance verification for tabular authoring.
//!
//! Column references are untrusted configuration, never evidence of authority.
//! The canonical authoring issuer operates on explicit app-owned metadata.
//! No name, alias, ordinal, table value, or saved reference grants authority.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::{Action, Id, Node, Scalar, Scope, Variable, WorkflowDocument};

pub mod authoring_provider;
pub mod metadata_reference;
pub mod saved;

const MAX_COLUMNS: usize = 32;
/// Every saved-step codec accepts a column token of this many bytes.
const MAX_SAVED_TOKEN_BYTES: usize = 128;
/// The longest column name, in UTF-8 bytes, that a saved step keeps.
pub const MAX_SAVED_NAME_BYTES: usize = 80;

/// The column token of a reference: the issued identity, then the name it had
/// when the reference was made. A name that does not fit is left out.
fn saved_column_token(issued: &str, name: &str) -> String {
    if name.len() > MAX_SAVED_NAME_BYTES || issued.len() + 1 + name.len() > MAX_SAVED_TOKEN_BYTES {
        return issued.into();
    }
    format!("{issued}:{name}")
}

/// The issued identity and the name in a column token. Only the exact form of
/// an issued identity can carry a name. A colon in any other token is part of
/// that token.
fn issued_and_name<'a>(provider_id: &str, token: &'a str) -> Option<(&'a str, &'a str)> {
    let (issued, name) = token.split_once(':')?;
    let serial = issued
        .strip_prefix("column_")?
        .strip_prefix(provider_id)?
        .strip_prefix('_')?;
    let exact = serial.len() == 16
        && serial
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && !name.trim().is_empty()
        && name.len() <= MAX_SAVED_NAME_BYTES;
    exact.then_some((issued, name))
}

/// Encode the columns of one step with their names or, when the step has no
/// room for all of them, without any. A step that lacks one name cannot run
/// after reopening, so a part of the names would be of no use. A name never
/// makes a step impossible.
pub(super) fn encode_with_names<T, E>(
    columns: &[ColumnRef],
    encode: impl Fn(&[ColumnRef]) -> Result<T, E>,
) -> Result<T, E> {
    encode(columns).or_else(|_| {
        let bare: Vec<_> = columns.iter().map(ColumnRef::without_name).collect();
        encode(&bare)
    })
}

#[derive(Clone, PartialEq, Eq)]
pub struct ColumnRef {
    table_id: Id,
    provider_id: String,
    schema_id: String,
    schema_revision: String,
    column_id: String,
}

impl fmt::Debug for ColumnRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColumnRef").finish_non_exhaustive()
    }
}

impl ColumnRef {
    /// Parse identities, never grant their use. The exact caller-specific
    /// binding codec is responsible for its compact encoded byte budget.
    pub fn new(
        table_id: Id,
        provider_id: String,
        schema_id: String,
        schema_revision: String,
        column_id: String,
    ) -> Result<Self, ColumnIdentityError> {
        if [&provider_id, &schema_id, &schema_revision, &column_id]
            .into_iter()
            .any(|token| !valid_token(token))
        {
            return Err(ColumnIdentityError::InvalidIdentity);
        }
        Ok(Self {
            table_id,
            provider_id,
            schema_id,
            schema_revision,
            column_id,
        })
    }

    // Keep raw identifier fields in the Editor codec; these are identifiers,
    // never a replacement for the live proof. Both exact envelopes use them.
    pub(super) fn identity_fields(&self) -> [(&'static str, &str); 5] {
        [
            ("table_id", self.table_id.as_str()),
            ("provider_id", &self.provider_id),
            ("schema_id", &self.schema_id),
            ("schema_revision", &self.schema_revision),
            ("column_id", &self.column_id),
        ]
    }

    /// The existing R3 tagged ColumnRef record used by the ordered key codecs.
    pub(super) fn tagged_record(&self) -> serde_json::Value {
        use serde_json::{json, Map, Value};

        let fields: Map<String, Value> = self
            .identity_fields()
            .into_iter()
            .map(|(key, value)| (key.into(), json!({"type": "Text", "value": value})))
            .collect();
        json!({"type": "Record", "value": fields})
    }

    /// Compare the exact source pin, excluding the selected column.
    pub fn same_snapshot(&self, other: &Self) -> bool {
        self.table_id == other.table_id
            && self.provider_id == other.provider_id
            && self.schema_id == other.schema_id
            && self.schema_revision == other.schema_revision
    }

    /// Use this only within the already verified schema; it grants nothing.
    pub fn matches_column_id(&self, issued_column_id: &str) -> bool {
        self.column_id == issued_column_id || self.issued() == issued_column_id
    }

    /// The same column of the same schema revision, whatever name is saved.
    pub fn same_identity(&self, other: &Self) -> bool {
        self.same_snapshot(other) && self.issued() == other.issued()
    }

    /// The same identity, and not saved with two different names. A step that
    /// had no room for its names still refers to its columns.
    pub fn same_column(&self, other: &Self) -> bool {
        self.same_identity(other)
            && self
                .saved_name()
                .zip(other.saved_name())
                .is_none_or(|(a, b)| a == b)
    }

    /// The column name this reference was saved with. It tells a run which
    /// header to look for and is no proof of any schema. A reference saved
    /// before names were kept, or with a longer name, has none.
    pub fn saved_name(&self) -> Option<&str> {
        issued_and_name(&self.provider_id, &self.column_id).map(|(_, name)| name)
    }

    fn issued(&self) -> &str {
        issued_and_name(&self.provider_id, &self.column_id)
            .map_or(self.column_id.as_str(), |(issued, _)| issued)
    }

    pub(crate) fn table_id(&self) -> &Id {
        &self.table_id
    }

    /// The same column of a copy of its table.
    pub(crate) fn of_table(&self, table: &Id) -> Self {
        Self {
            table_id: table.clone(),
            ..self.clone()
        }
    }

    fn without_name(&self) -> Self {
        Self {
            column_id: self.issued().into(),
            ..self.clone()
        }
    }
}

/// Point the column references inside a copied step's literal at the copied
/// tables. References to any other table, and every other value, stay as saved.
pub(crate) fn rebind_tables(
    literal: &mut super::JsonLiteral,
    tables: &HashMap<&Id, &Id>,
) -> Result<(), crate::EditError> {
    use serde_json::Value;

    fn visit(value: &mut Value, tables: &HashMap<&Id, &Id>) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|item| visit(item, tables)),
            Value::Object(fields) => {
                let is_column = fields.len() == 5
                    && [
                        "table_id",
                        "provider_id",
                        "schema_id",
                        "schema_revision",
                        "column_id",
                    ]
                    .iter()
                    .all(|key| fields.contains_key(*key));
                if !is_column {
                    fields.values_mut().for_each(|field| visit(field, tables));
                    return;
                }
                // Predicates keep the bare identifier, key lists a tagged Text.
                let table = match &mut fields["table_id"] {
                    Value::Object(tagged) => tagged.get_mut("value"),
                    bare => Some(bare),
                };
                if let Some(Value::String(table)) = table {
                    if let Some((_, copy)) = tables.iter().find(|(old, _)| old.as_str() == table) {
                        *table = copy.as_str().to_owned();
                    }
                }
            }
            _ => {}
        }
    }

    let mut value = literal.as_value().clone();
    visit(&mut value, tables);
    *literal =
        super::JsonLiteral::from_projected(value).map_err(|_| crate::EditError::InvalidBinding)?;
    Ok(())
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && !token.chars().any(char::is_control)
}

#[derive(Clone)]
struct ColumnEvidence<'a> {
    /// The whole column token of a reference to this column.
    id: Cow<'a, str>,
    caption: Option<&'a str>,
    kind: Scalar,
    nullable: bool,
    available: bool,
}

/// Short-lived proof from the canonical provider for the exact current draft.
///
/// Intentionally opaque, minted only through the live canonical metadata
/// authority. There is no public constructor, Default, or codec. A saved
/// ColumnRef is not authority.
pub struct AuthenticatedSchema<'a> {
    document: &'a WorkflowDocument,
    table_id: &'a Id,
    provider_id: &'a str,
    schema_id: &'a str,
    schema_revision: &'a str,
    columns: Cow<'a, [ColumnEvidence<'a>]>,
}

/** An authenticated visible, non-null Text column. Captions never grant identity. */
pub struct TextColumnChoice<'a> {
    caption: &'a str,
    reference: ColumnRef,
    kind: Scalar,
}

impl<'a> TextColumnChoice<'a> {
    pub fn caption(&self) -> &'a str {
        self.caption
    }

    pub fn reference(&self) -> &ColumnRef {
        &self.reference
    }

    pub fn kind(&self) -> Scalar {
        self.kind
    }
}

impl AuthenticatedSchema<'_> {
    /// Available non-null Text choices in the original issuer order.
    pub fn text_column_choices(&self) -> Result<Vec<TextColumnChoice<'_>>, ColumnIdentityError> {
        self.column_choices(|column| column.kind == Scalar::Text && !column.nullable)
    }

    /// The same for a typed comparison, which can also read whole numbers.
    pub fn typed_column_choices(&self) -> Result<Vec<TextColumnChoice<'_>>, ColumnIdentityError> {
        self.column_choices(|column| {
            matches!(column.kind, Scalar::Text | Scalar::Integer) && !column.nullable
        })
    }

    /// Every available column, for a step that only passes it on.
    pub fn listed_column_choices(&self) -> Result<Vec<TextColumnChoice<'_>>, ColumnIdentityError> {
        self.column_choices(|_| true)
    }

    fn column_choices(
        &self,
        accepts: impl Fn(&ColumnEvidence<'_>) -> bool,
    ) -> Result<Vec<TextColumnChoice<'_>>, ColumnIdentityError> {
        if !readable_table(self.document, self.table_id) {
            return Err(ColumnIdentityError::InvalidTable);
        }
        self.verify_column_ids()?;
        self.columns
            .iter()
            .filter(|column| column.available && accepts(column))
            .map(|column| {
                Ok(TextColumnChoice {
                    caption: column
                        .caption
                        .ok_or(ColumnIdentityError::ColumnUnavailable)?,
                    reference: ColumnRef::new(
                        self.table_id.clone(),
                        self.provider_id.into(),
                        self.schema_id.into(),
                        self.schema_revision.into(),
                        column.id.to_string(),
                    )?,
                    kind: column.kind,
                })
            })
            .collect()
    }

    fn verify_column_ids(&self) -> Result<(), ColumnIdentityError> {
        let mut ids = HashSet::new();
        for column in self.columns.iter() {
            if !valid_token(&column.id) {
                return Err(ColumnIdentityError::InvalidIdentity);
            }
            if !ids.insert(column.id.as_ref()) {
                return Err(ColumnIdentityError::ColumnCollision);
            }
        }
        Ok(())
    }

    /// Current authorized metadata only, in the issuer's column order. This
    /// does not assert permission to project columns or read table contents.
    pub fn available_column_captions(&self) -> Option<impl Iterator<Item = (&str, &str)> + '_> {
        if self
            .columns
            .iter()
            .any(|column| column.available && column.caption.is_none())
        {
            return None;
        }
        Some(self.columns.iter().filter_map(|column| {
            column
                .caption
                .filter(|_| column.available)
                .map(|caption| (column.id.as_ref(), caption))
        }))
    }

    /// Exact visible caption in this proof, never a replacement identity.
    pub fn column_caption(&self, reference: &ColumnRef) -> Option<&str> {
        if &reference.table_id != self.table_id
            || reference.provider_id != self.provider_id
            || reference.schema_id != self.schema_id
            || reference.schema_revision != self.schema_revision
        {
            return None;
        }
        self.columns
            .iter()
            .find(|column| column.available && self.is_column(column, reference))?
            .caption
    }

    /// Whether a reference of this very schema means this column. A name saved
    /// with it must be the present one.
    fn is_column(&self, column: &ColumnEvidence<'_>, reference: &ColumnRef) -> bool {
        column.id == reference.column_id
            || issued_and_name(self.provider_id, &column.id)
                .is_some_and(|(issued, _)| issued == reference.column_id)
    }

    /// The same references with the present names. A step that was saved
    /// without names gets them back as soon as they fit.
    pub(super) fn with_names<'k>(
        &self,
        keys: impl IntoIterator<Item = &'k ColumnRef>,
    ) -> Vec<ColumnRef> {
        keys.into_iter()
            .map(|key| {
                let mut key = key.clone();
                if let Some(column) = self
                    .columns
                    .iter()
                    .find(|column| self.is_column(column, &key))
                {
                    key.column_id = column.id.to_string();
                }
                key
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnIdentityError {
    InvalidIdentity,
    InvalidDirection,
    InvalidRetainPolicy,
    InvalidCount,
    ProviderUnavailable,
    InvalidTable,
    StaleSchema,
    ColumnCollision,
    ColumnUnavailable,
    UnsupportedColumn,
    DuplicateKey,
    InvalidDestination,
    DestinationCollision,
}

fn declared_table(
    document: &WorkflowDocument,
    id: &Id,
    allows_scope: impl Fn(Scope) -> bool,
) -> bool {
    let mut matches = document
        .variables()
        .iter()
        .filter(|variable| &variable.id == id);
    matches
        .next()
        .is_some_and(|variable| variable.ty == Scalar::DataTable && allows_scope(variable.scope))
        && matches.next().is_none()
}

/// A table that a step may read: a workflow Input, or a declared table that a
/// Catalog step of this document writes. This says nothing about order. The
/// definite-assignment walk proves the write comes first before publication.
pub(crate) fn readable_table(document: &WorkflowDocument, id: &Id) -> bool {
    declared_table(document, id, |scope| scope == Scope::Input) || produced_table(document, id)
}

fn produced_table(document: &WorkflowDocument, id: &Id) -> bool {
    declared_table(document, id, |scope| {
        matches!(scope, Scope::Local | Scope::Output)
    }) && crate::all_nodes(document.body()).any(|node| {
        matches!(node, Node::Action { action: Action::Catalog(action), .. }
            if action.bindings.outputs.values().any(|output| output == id))
    })
}

/// A table whose columns only the user can tell: a workflow Input, or a table
/// that a step brings in from outside. The columns of a table step's own
/// result follow from its source instead.
pub fn definable_table(document: &WorkflowDocument, id: &Id) -> bool {
    readable_table(document, id)
        && !crate::all_nodes(document.body()).any(|node| {
            matches!(node, Node::Action { action: Action::Catalog(action), .. }
                if authoring_provider::is_table_step(action)
                    && action.bindings.outputs.values().any(|output| output == id))
        })
}

/// Verify non-null Text references in-place. Repeated columns are allowed
/// here (two Filter clauses can refer to the same column). Consumers with
/// ordered unique keys use the stricter verification below.
pub fn verify_text_columns(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    columns: &[ColumnRef],
) -> Result<(), ColumnIdentityError> {
    verify_columns(
        document,
        table,
        current,
        columns.iter(),
        false,
        |_, kind| kind == Scalar::Text,
    )
}

/// The same for typed comparisons. `accepts` tells whether the column at this
/// place may have this kind; the caller checks how many columns there are and
/// whether one is repeated.
pub(super) fn verify_typed_columns<'a>(
    document: &WorkflowDocument,
    table: &Id,
    current: &AuthenticatedSchema<'_>,
    columns: impl ExactSizeIterator<Item = &'a ColumnRef> + Clone,
    // The place in `columns`, the kind, and whether it can have empty values.
    accepts: impl Fn(usize, Scalar, bool) -> bool,
) -> Result<(), ColumnIdentityError> {
    find_columns(
        document,
        table,
        Some(current),
        columns,
        false,
        |index, column| accepts(index, column.kind, column.nullable),
    )
}

/// Columns that a step only passes on: any kind, also one with empty cells.
pub(super) fn verify_listed_columns(
    document: &WorkflowDocument,
    table: &Id,
    current: &AuthenticatedSchema<'_>,
    columns: &[ColumnRef],
) -> Result<(), ColumnIdentityError> {
    if columns.is_empty() {
        return Ok(());
    }
    if columns.len() > authoring_provider::MAX_SESSION_SCHEMA_COLUMNS {
        return Err(ColumnIdentityError::InvalidCount);
    }
    find_columns(
        document,
        table,
        Some(current),
        columns.iter(),
        true,
        |_, _| true,
    )
}

fn verify_columns<'a>(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    columns: impl ExactSizeIterator<Item = &'a ColumnRef> + Clone,
    unique_keys: bool,
    accepts: impl Fn(usize, Scalar) -> bool,
) -> Result<(), ColumnIdentityError> {
    if !(1..=MAX_COLUMNS).contains(&columns.len()) {
        return Err(ColumnIdentityError::InvalidCount);
    }
    find_columns(
        document,
        table,
        current,
        columns,
        unique_keys,
        |index, column| accepts(index, column.kind) && !column.nullable,
    )
}

fn find_columns<'a>(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    columns: impl ExactSizeIterator<Item = &'a ColumnRef> + Clone,
    unique_keys: bool,
    accepts: impl Fn(usize, &ColumnEvidence<'_>) -> bool,
) -> Result<(), ColumnIdentityError> {
    if !readable_table(document, table) {
        return Err(ColumnIdentityError::InvalidTable);
    }
    let current = current.ok_or(ColumnIdentityError::ProviderUnavailable)?;
    if !std::ptr::eq(current.document, document) || current.table_id != table {
        return Err(ColumnIdentityError::StaleSchema);
    }

    for column in columns.clone() {
        if &column.table_id != table
            || column.provider_id != current.provider_id
            || column.schema_id != current.schema_id
            || column.schema_revision != current.schema_revision
        {
            return Err(ColumnIdentityError::StaleSchema);
        }
    }

    // Validate the provider's schema, never resolving an ambiguous ID.
    current.verify_column_ids()?;
    let mut seen = HashSet::new();
    for (index, requested) in columns.enumerate() {
        if unique_keys && !seen.insert(requested.issued()) {
            return Err(ColumnIdentityError::DuplicateKey);
        }
        let verified = current
            .columns
            .iter()
            .find(|column| column.available && current.is_column(column, requested))
            .ok_or(ColumnIdentityError::ColumnUnavailable)?;
        if !accepts(index, verified) {
            return Err(ColumnIdentityError::UnsupportedColumn);
        }
    }
    Ok(())
}

/// Ordered Sort/Deduplicate keys share authentication and remain in their
/// original order; the same column cannot appear twice, even with different
/// directions. This does not read rows or order a DataTable.
pub fn verify_ordered_text_keys(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    columns: &[ColumnRef],
) -> Result<(), ColumnIdentityError> {
    verify_columns(document, table, current, columns.iter(), true, |_, kind| {
        kind == Scalar::Text
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn parse(token: &str) -> Result<Self, ColumnIdentityError> {
        match token {
            "asc" => Ok(Self::Asc),
            "desc" => Ok(Self::Desc),
            _ => Err(ColumnIdentityError::InvalidDirection),
        }
    }
}

pub struct SortKey {
    pub column: ColumnRef,
    pub direction: SortDirection,
}

/// Verify the authoring order without reading rows or enabling Sort.
pub fn verify_sort_keys(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    keys: &[SortKey],
) -> Result<(), ColumnIdentityError> {
    verify_columns(
        document,
        table,
        current,
        keys.iter().map(|key| &key.column),
        true,
        |_, kind| kind == Scalar::Text,
    )
}

/// Verify the approved Deduplicate configuration only. Row retention and both
/// output orders are execution semantics and are not implemented by this gate.
pub fn verify_deduplicate_authoring(
    document: &WorkflowDocument,
    table: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    keys: &[ColumnRef],
    policy: &str,
    destinations: [&Id; 2],
) -> Result<(), ColumnIdentityError> {
    if policy != "keep_first" {
        return Err(ColumnIdentityError::InvalidRetainPolicy);
    }
    verify_ordered_text_keys(document, table, current, keys)?;
    verify_distinct_writable_tables(document, destinations[0], destinations[1])
}

/// Check both existing destinations before changing either. Used by
/// Validate/Deduplicate contracts, without creating variables or granting IO.
pub fn verify_distinct_writable_tables(
    document: &WorkflowDocument,
    first: &Id,
    second: &Id,
) -> Result<(), ColumnIdentityError> {
    if first == second {
        return Err(ColumnIdentityError::DestinationCollision);
    }
    if !writable_table(document, first) || !writable_table(document, second) {
        return Err(ColumnIdentityError::InvalidDestination);
    }
    Ok(())
}

/// A table that a step may write: a declared one, or one that is declared in
/// the same edit and checked there.
pub(super) fn writes_table(document: &WorkflowDocument, declare: &[Variable], id: &Id) -> bool {
    writable_table(document, id) || declare.iter().any(|table| &table.id == id)
}

/// A declared table that a step may write.
pub(super) fn writable_table(document: &WorkflowDocument, id: &Id) -> bool {
    declared_table(document, id, |scope| {
        matches!(scope, Scope::Local | Scope::Output)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn document() -> WorkflowDocument {
        let declarations = [
            ("source_table", Scalar::DataTable, Scope::Input),
            ("other_table", Scalar::DataTable, Scope::Input),
            ("source_record", Scalar::Record, Scope::Input),
            ("out_table", Scalar::DataTable, Scope::Output),
            ("duplicate_table", Scalar::DataTable, Scope::Local),
            ("result_record", Scalar::Record, Scope::Output),
        ]
        .map(|(name, ty, scope)| Variable {
            id: id(name),
            name: "Same displayed name".into(),
            ty,
            scope,
        })
        .into();
        WorkflowDocument::with_variables(id("draft"), 9, vec![], declarations).unwrap()
    }

    fn reference(column: &str) -> ColumnRef {
        ColumnRef::new(
            id("source_table"),
            "provider_fixture_only".into(),
            "fixture_schema".into(),
            "r9".into(),
            column.into(),
        )
        .unwrap()
    }

    fn evidence(id: &str) -> ColumnEvidence<'_> {
        ColumnEvidence {
            id: id.into(),
            caption: None,
            kind: Scalar::Text,
            nullable: false,
            available: true,
        }
    }

    // Test-only proof injection; real providers cannot call this.
    fn proof<'a>(
        document: &'a WorkflowDocument,
        table: &'a Id,
        columns: &'a [ColumnEvidence<'a>],
    ) -> AuthenticatedSchema<'a> {
        AuthenticatedSchema {
            document,
            table_id: table,
            provider_id: "provider_fixture_only",
            schema_id: "fixture_schema",
            schema_revision: "r9",
            columns: Cow::Borrowed(columns),
        }
    }

    #[test]
    fn a_key_still_needs_a_readable_name() {
        use crate::workflow::typed_join::{
            CompareRows, CompareStatus, CompareTables, JoinCompare, JoinPair, TypedJoinError,
            TypedJoinIssue,
        };

        let document = document();
        let left_table = id("source_table");
        let right_table = id("other_table");
        let out = id("out_table");
        let right_columns = [ColumnEvidence {
            caption: Some("invoice"),
            ..evidence("right_key")
        }];
        // Inject captions after schema definition so the Compare action validates them.
        let action = |caption: &str| {
            let left_columns = [ColumnEvidence {
                caption: Some(caption),
                ..evidence("left_key")
            }];
            let left = proof(&document, &left_table, &left_columns);
            let left_key = left.listed_column_choices().unwrap()[0].reference().clone();
            let right = proof(&document, &right_table, &right_columns);
            let right_key = right.listed_column_choices().unwrap()[0]
                .reference()
                .clone();
            let compare = CompareTables {
                pairs: vec![JoinPair {
                    left: left_key,
                    right: right_key,
                    compare: JoinCompare::Text {
                        ignore_case: false,
                        ignore_spaces: false,
                        normalize_nfc: false,
                        ignore_leading_zeros: false,
                    },
                }],
                values: vec![],
                rows: CompareRows::All,
                status: CompareStatus {
                    name: "state".into(),
                    only_left: "left".into(),
                    only_right: "right".into(),
                    same: "same".into(),
                },
            };
            compare.action(
                &document,
                [&left_table, &right_table],
                &out,
                &[],
                [&left, &right],
            )
        };

        assert!(action("invoice").is_ok());
        for name in ["  ", "invoice\tkey"] {
            assert_eq!(
                action(name).unwrap_err(),
                TypedJoinError {
                    issue: TypedJoinIssue::Shape,
                    at: Some(0),
                }
            );
        }
    }

    #[test]
    fn references_do_not_authorize_without_a_provider() {
        let draft = document();
        let table = id("source_table");
        assert_eq!(
            verify_ordered_text_keys(&draft, &table, None, &[reference("col_a")]),
            Err(ColumnIdentityError::ProviderUnavailable)
        );
        assert_eq!(
            verify_text_columns(&draft, &id("source_record"), None, &[reference("col_a")]),
            Err(ColumnIdentityError::InvalidTable)
        );
        assert_eq!(
            verify_text_columns(&draft, &id("out_table"), None, &[reference("col_a")]),
            Err(ColumnIdentityError::InvalidTable)
        );
        assert_eq!(
            ColumnRef::new(
                table,
                "provider".into(),
                "schema".into(),
                "\n".into(),
                "x".into()
            ),
            Err(ColumnIdentityError::InvalidIdentity)
        );
    }

    #[test]
    fn only_an_issued_identity_carries_a_name() {
        let issued = "column_provider_fixture_only_00000000000000af";
        let named = |name: &str| reference(&saved_column_token(issued, name));
        for name in [
            "Region",
            "a:b",
            " Khu vực ",
            &"x".repeat(MAX_SAVED_NAME_BYTES),
        ] {
            assert_eq!(named(name).saved_name(), Some(name));
            assert!(named(name).matches_column_id(issued));
            assert!(named(name).column_id.len() <= MAX_SAVED_TOKEN_BYTES);
        }
        let long = "x".repeat(MAX_SAVED_NAME_BYTES + 1);
        assert_eq!(named(&long).column_id, issued);
        for token in [
            issued.to_owned(),
            "Region".into(),
            "a:Region".into(),
            format!("{issued}:"),
            format!("{issued}:{long}"),
            "column_other_provider_00000000000000af:Region".into(),
            "column_provider_fixture_only_af:Region".into(),
            "column_provider_fixture_only_00000000000000AF:Region".into(),
        ] {
            let column = reference(&token);
            assert_eq!(column.saved_name(), None, "{token}");
            assert!(column.matches_column_id(&token));
        }
    }

    #[test]
    fn canonical_verification_does_not_reorder_keys_or_grant_predicate_duplicates_as_keys() {
        let draft = document();
        let table = id("source_table");
        let columns = [evidence("col_b"), evidence("col_a")];
        let current = proof(&draft, &table, &columns);
        let ordered = [reference("col_a"), reference("col_b")];
        let earlier = ordered.clone();
        assert!(ordered[0].same_snapshot(&ordered[1]));
        verify_ordered_text_keys(&draft, &table, Some(&current), &ordered).unwrap();
        assert_eq!(ordered, earlier);

        let repeated = [reference("col_a"), reference("col_a")];
        verify_text_columns(&draft, &table, Some(&current), &repeated).unwrap();
        assert_eq!(
            verify_ordered_text_keys(&draft, &table, Some(&current), &repeated),
            Err(ColumnIdentityError::DuplicateKey)
        );
    }

    #[test]
    fn schema_and_draft_identity_drift_fail_without_caption_or_position_fallback() {
        let draft = document();
        let copied_draft = draft.clone();
        let table = id("source_table");
        let columns = [evidence("col_a")];
        let current = proof(&draft, &table, &columns);
        let a = reference("col_a");
        assert_eq!(
            verify_text_columns(
                &copied_draft,
                &table,
                Some(&current),
                std::slice::from_ref(&a)
            ),
            Err(ColumnIdentityError::StaleSchema),
            "the same workflow ID, revision, declarations and node bytes are not current proof",
        );
        for changed in [
            ColumnRef {
                table_id: id("other_table"),
                ..a.clone()
            },
            ColumnRef {
                provider_id: "different_provider".into(),
                ..a.clone()
            },
            ColumnRef {
                schema_id: "different_schema".into(),
                ..a.clone()
            },
            ColumnRef {
                schema_revision: "R9".into(),
                ..a.clone()
            },
        ] {
            assert!(!a.same_snapshot(&changed));
            assert_eq!(
                verify_text_columns(&draft, &table, Some(&current), &[changed]),
                Err(ColumnIdentityError::StaleSchema)
            );
        }
        assert_eq!(
            verify_text_columns(&draft, &table, Some(&current), &[reference("COL_a")]),
            Err(ColumnIdentityError::ColumnUnavailable)
        );
        assert_eq!(
            verify_text_columns(&draft, &table, Some(&current), &[reference("0")]),
            Err(ColumnIdentityError::ColumnUnavailable)
        );
    }

    #[test]
    fn duplicate_provider_ids_and_revoked_or_unsupported_columns_fail_closed() {
        let draft = document();
        let table = id("source_table");
        let requested = [reference("col_a")];
        let duplicated = [evidence("col_a"), evidence("other"), evidence("other")];
        assert_eq!(
            verify_text_columns(
                &draft,
                &table,
                Some(&proof(&draft, &table, &duplicated)),
                &requested
            ),
            Err(ColumnIdentityError::ColumnCollision)
        );
        for (column, refusal) in [
            (
                ColumnEvidence {
                    available: false,
                    ..evidence("col_a")
                },
                ColumnIdentityError::ColumnUnavailable,
            ),
            (
                ColumnEvidence {
                    nullable: true,
                    ..evidence("col_a")
                },
                ColumnIdentityError::UnsupportedColumn,
            ),
            (
                ColumnEvidence {
                    kind: Scalar::Record,
                    ..evidence("col_a")
                },
                ColumnIdentityError::UnsupportedColumn,
            ),
        ] {
            assert_eq!(
                verify_text_columns(
                    &draft,
                    &table,
                    Some(&proof(&draft, &table, &[column])),
                    &requested
                ),
                Err(refusal)
            );
        }
    }

    #[test]
    fn ordered_key_count_is_bounded_even_before_provider_lookup() {
        let draft = document();
        let table = id("source_table");
        assert_eq!(
            verify_ordered_text_keys(&draft, &table, None, &[]),
            Err(ColumnIdentityError::InvalidCount)
        );
        let names = (0..=MAX_COLUMNS)
            .map(|i| format!("key_{i}"))
            .collect::<Vec<_>>();
        let evidence = names.iter().map(|name| evidence(name)).collect::<Vec<_>>();
        let references = names.iter().map(|name| reference(name)).collect::<Vec<_>>();
        let current = proof(&draft, &table, &evidence);
        verify_ordered_text_keys(&draft, &table, Some(&current), &references[..MAX_COLUMNS])
            .unwrap();
        assert_eq!(
            verify_ordered_text_keys(&draft, &table, Some(&current), &references),
            Err(ColumnIdentityError::InvalidCount)
        );
    }

    #[test]
    fn approved_sort_and_dedup_rules_stay_behind_authenticated_proof() {
        let draft = document();
        let table = id("source_table");
        let columns = [evidence("col_a"), evidence("col_b")];
        let current = proof(&draft, &table, &columns);
        let keys = [
            SortKey {
                column: reference("col_b"),
                direction: SortDirection::parse("desc").unwrap(),
            },
            SortKey {
                column: reference("col_a"),
                direction: SortDirection::parse("asc").unwrap(),
            },
        ];
        assert_eq!(
            verify_sort_keys(&draft, &table, None, &keys),
            Err(ColumnIdentityError::ProviderUnavailable)
        );
        verify_sort_keys(&draft, &table, Some(&current), &keys).unwrap();
        assert_eq!(keys[0].column, reference("col_b"));
        assert_eq!(keys[0].direction, SortDirection::Desc);
        for token in ["", "ASC", " asc", "descending"] {
            assert_eq!(
                SortDirection::parse(token),
                Err(ColumnIdentityError::InvalidDirection)
            );
        }
        let csv_keys = [reference("col_a"), reference("col_b")];
        let retained = id("out_table");
        let duplicate = id("duplicate_table");
        assert_eq!(
            verify_deduplicate_authoring(
                &draft,
                &table,
                None,
                &csv_keys,
                "keep_first",
                [&retained, &duplicate]
            ),
            Err(ColumnIdentityError::ProviderUnavailable)
        );
        assert_eq!(
            verify_deduplicate_authoring(
                &draft,
                &table,
                Some(&current),
                &csv_keys,
                "keep_last",
                [&retained, &duplicate]
            ),
            Err(ColumnIdentityError::InvalidRetainPolicy)
        );
        assert_eq!(
            verify_deduplicate_authoring(
                &draft,
                &table,
                Some(&current),
                &csv_keys,
                "keep_first",
                [&retained, &retained]
            ),
            Err(ColumnIdentityError::DestinationCollision)
        );
        verify_deduplicate_authoring(
            &draft,
            &table,
            Some(&current),
            &csv_keys,
            "keep_first",
            [&retained, &duplicate],
        )
        .unwrap();
    }

    #[test]
    fn two_outputs_must_be_distinct_writable_existing_data_tables() {
        let draft = document();
        let out = id("out_table");
        assert_eq!(
            verify_distinct_writable_tables(&draft, &out, &id("duplicate_table")),
            Ok(())
        );
        assert_eq!(
            verify_distinct_writable_tables(&draft, &out, &out),
            Err(ColumnIdentityError::DestinationCollision)
        );
        for invalid in ["source_table", "result_record", "missing"] {
            assert_eq!(
                verify_distinct_writable_tables(&draft, &out, &id(invalid)),
                Err(ColumnIdentityError::InvalidDestination)
            );
        }
    }
}
