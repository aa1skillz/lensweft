//! Persistence boundary for DataTable authoring references.
//! The reference carries no schema, rows, grants or proof. It is never parsed
//! as a workflow-v1 extension, nor can it restore a provider's authority.
use serde_json::json;

use super::{declared_table, valid_token, AuthenticatedSchema};
use crate::workflow::JsonLiteral;
use crate::{Id, Scope, WorkflowDocument};

const KIND: &str = "authoring_datatable_metadata_ref";
const VERSION: u64 = 1;
const MAX_BYTES: usize = 2048;
const KEYS: &[&str] = &[
    "kind",
    "version",
    "workflow_id",
    "table_id",
    "provider_id",
    "schema_id",
    "schema_revision",
];

#[derive(Clone, Eq, PartialEq)]
pub struct MetadataReference {
    workflow: Id,
    table: Id,
    provider: String,
    schema: String,
    revision: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferenceIssue {
    TooLarge,
    Malformed,
    UnsupportedVersion,
    NoLiveProof,
    Drift,
    InvalidTable,
}

impl MetadataReference {
    /// Capture the already-attested identifiers only, never the provider's state.
    pub fn from_live(current: &AuthenticatedSchema<'_>) -> Result<Self, ReferenceIssue> {
        let reference = Self {
            workflow: current.document.id().clone(),
            table: current.table_id.clone(),
            provider: current.provider_id.to_owned(),
            schema: current.schema_id.to_owned(),
            revision: current.schema_revision.to_owned(),
        };
        reference.encode()?;
        Ok(reference)
    }

    /// Bounded metadata bytes for the host's separate persistence boundary.
    /// This is not a workflow/resource wire and cannot contain authorization.
    pub fn encode(&self) -> Result<Vec<u8>, ReferenceIssue> {
        if [&self.provider, &self.schema, &self.revision]
            .into_iter()
            .any(|token| !valid_token(token))
        {
            return Err(ReferenceIssue::Malformed);
        }
        let bytes = serde_json::to_vec(&json!({
            "kind": KIND,
            "version": VERSION,
            "workflow_id": self.workflow.as_str(),
            "table_id": self.table.as_str(),
            "provider_id": self.provider,
            "schema_id": self.schema,
            "schema_revision": self.revision,
        }))
        .map_err(|_| ReferenceIssue::Malformed)?;
        if bytes.len() > MAX_BYTES {
            return Err(ReferenceIssue::TooLarge);
        }
        Ok(bytes)
    }

    /// Parse as untrusted. This never loads provider state or creates IDs.
    pub fn decode(text: &str) -> Result<Self, ReferenceIssue> {
        if text.len() > MAX_BYTES {
            return Err(ReferenceIssue::TooLarge);
        }
        let literal = JsonLiteral::parse(text).map_err(|_| ReferenceIssue::Malformed)?;
        let object = literal
            .as_value()
            .as_object()
            .filter(|object| {
                object.len() == KEYS.len() && KEYS.iter().all(|key| object.contains_key(*key))
            })
            .ok_or(ReferenceIssue::Malformed)?;
        if object["kind"].as_str() != Some(KIND) {
            return Err(ReferenceIssue::Malformed);
        }
        // Do not accept 1.0, strings, or a different wire version.
        if object["version"].as_number().map(|n| n.as_str()) != Some("1") {
            return Err(ReferenceIssue::UnsupportedVersion);
        }
        let field = |key: &str| {
            object[key]
                .as_str()
                .filter(|s| valid_token(s))
                .ok_or(ReferenceIssue::Malformed)
        };
        let reference = Self {
            workflow: Id::new(field("workflow_id")?).map_err(|_| ReferenceIssue::Malformed)?,
            table: Id::new(field("table_id")?).map_err(|_| ReferenceIssue::Malformed)?,
            provider: field("provider_id")?.to_owned(),
            schema: field("schema_id")?.to_owned(),
            revision: field("schema_revision")?.to_owned(),
        };
        reference.encode()?;
        Ok(reference)
    }

    /// Reconnect only to proof freshly supplied by the canonical live provider.
    /// Returning the same borrowed proof does not grant row/snapshot permission.
    pub fn reconnect<'proof, 'live>(
        &self,
        document: &WorkflowDocument,
        proof: Option<&'proof AuthenticatedSchema<'live>>,
    ) -> Result<&'proof AuthenticatedSchema<'live>, ReferenceIssue> {
        let current = proof.ok_or(ReferenceIssue::NoLiveProof)?;
        if document.id() != &self.workflow
            || !std::ptr::eq(document, current.document)
            || current.table_id != &self.table
            || current.provider_id != self.provider
            || current.schema_id != self.schema
            || current.schema_revision != self.revision
        {
            return Err(ReferenceIssue::Drift);
        }
        if !declared_table(document, &self.table, |scope| scope == Scope::Input) {
            return Err(ReferenceIssue::InvalidTable);
        }
        Ok(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scalar, Variable};

    fn document(scope: Scope) -> WorkflowDocument {
        WorkflowDocument::with_variables(
            Id::new("work").unwrap(),
            7,
            vec![],
            vec![Variable {
                id: Id::new("table").unwrap(),
                name: "Display, not identity".into(),
                ty: Scalar::DataTable,
                scope,
            }],
        )
        .unwrap()
    }

    fn proof(doc: &WorkflowDocument) -> AuthenticatedSchema<'_> {
        AuthenticatedSchema {
            document: doc,
            table_id: &doc.variables()[0].id,
            provider_id: "issuer-a",
            schema_id: "opaque-schema",
            schema_revision: "revision-a",
            columns: std::borrow::Cow::Borrowed(&[]),
        }
    }

    #[test]
    fn exact_reference_reconnects_to_the_same_borrowed_live_proof() {
        let doc = document(Scope::Input);
        let live = proof(&doc);
        let bytes = MetadataReference::from_live(&live)
            .unwrap()
            .encode()
            .unwrap();
        let reference = MetadataReference::decode(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(reference.encode().unwrap(), bytes);
        assert!(std::ptr::eq(
            reference.reconnect(&doc, Some(&live)).unwrap(),
            &live
        ));
        assert_eq!(
            reference.reconnect(&doc, None).err(),
            Some(ReferenceIssue::NoLiveProof)
        );
    }

    #[test]
    fn reconnect_needs_current_document_provider_schema_and_revision() {
        let old = document(Scope::Input);
        let stale = proof(&old);
        let reference = MetadataReference::from_live(&stale).unwrap();
        let new = document(Scope::Input);
        assert_eq!(
            reference.reconnect(&new, Some(&stale)).err(),
            Some(ReferenceIssue::Drift)
        );
        let live = proof(&new);
        assert!(reference.reconnect(&new, Some(&live)).is_ok());
        for changed in [
            AuthenticatedSchema {
                provider_id: "other",
                ..proof(&new)
            },
            AuthenticatedSchema {
                schema_id: "other",
                ..proof(&new)
            },
            AuthenticatedSchema {
                schema_revision: "other",
                ..proof(&new)
            },
        ] {
            assert_eq!(
                reference.reconnect(&new, Some(&changed)).err(),
                Some(ReferenceIssue::Drift)
            );
        }
    }

    #[test]
    fn saved_reference_cannot_authorize_a_writable_only_declaration() {
        let doc = document(Scope::Output);
        let live = proof(&doc);
        let reference = MetadataReference::from_live(&live).unwrap();
        assert_eq!(
            reference.reconnect(&doc, Some(&live)).err(),
            Some(ReferenceIssue::InvalidTable)
        );
    }

    #[test]
    fn bounded_wire_rejects_duplicate_version_and_embedded_values() {
        let doc = document(Scope::Input);
        let bytes = MetadataReference::from_live(&proof(&doc))
            .unwrap()
            .encode()
            .unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        value["rows"] = json!(["never accepted"]);
        assert_eq!(
            MetadataReference::decode(&value.to_string()).err(),
            Some(ReferenceIssue::Malformed)
        );
        value.as_object_mut().unwrap().remove("rows");
        value["version"] = json!("1");
        assert_eq!(
            MetadataReference::decode(&value.to_string()).err(),
            Some(ReferenceIssue::UnsupportedVersion)
        );
        let data = String::from_utf8(bytes).unwrap();
        let repeated = format!(r#"{{"version":1,{}"#, &data[1..]);
        assert_eq!(
            MetadataReference::decode(&repeated).err(),
            Some(ReferenceIssue::Malformed)
        );
        assert_eq!(
            MetadataReference::decode(&" ".repeat(MAX_BYTES + 1)).err(),
            Some(ReferenceIssue::TooLarge)
        );
    }
}
