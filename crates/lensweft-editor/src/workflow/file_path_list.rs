//! Bounded opaque FilePath literals for inert ZIP and PDF Merge authoring. No filesystem access.
use std::{collections::HashSet, fmt};

use serde_json::{json, Value};

const MAX_COUNT: usize = 128;
const MAX_PATH_BYTES: usize = 1024;
const MAX_TYPED_BYTES: usize = 65_536;

/// Ordered opaque FilePath strings, checked once against the exact authoring bounds.
/// This value never reads, normalizes, or resolves any path.
#[derive(Clone, Eq, PartialEq)]
pub struct FilePathList {
    paths: Vec<String>,
    typed_bytes: usize,
}

impl fmt::Debug for FilePathList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FilePathList([redacted])")
    }
}

impl FilePathList {
    /// Lexical bound for the existing inert archive/PDF path literals.
    /// Never opens, resolves, normalizes, or authorizes a path.
    pub fn valid_opaque_path_literal(path: &str) -> bool {
        path.len() <= MAX_PATH_BYTES && !path.trim().is_empty()
    }

    pub fn new(paths: Vec<String>) -> Option<Self> {
        if !(1..=MAX_COUNT).contains(&paths.len()) {
            return None;
        }
        let mut found = HashSet::new();
        if !paths
            .iter()
            .all(|path| Self::valid_opaque_path_literal(path) && found.insert(path.as_str()))
        {
            return None;
        }
        drop(found);
        let typed_bytes = serde_json::to_vec(&typed_value(&paths)).ok()?.len();
        (typed_bytes <= MAX_TYPED_BYTES).then_some(Self { paths, typed_bytes })
    }

    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    pub(super) fn from_projected(payload: &Value) -> Option<Self> {
        let items = payload.as_array()?;
        if !(1..=MAX_COUNT).contains(&items.len()) {
            return None;
        }
        let paths = items
            .iter()
            .map(|item| {
                // The duplicate-aware workflow parser has already rejected duplicate keys.
                let object = item.as_object()?;
                if object.len() != 2 || object.get("type")?.as_str()? != "FilePath" {
                    return None;
                }
                let raw = object.get("value")?.as_str()?;
                (raw.len() <= MAX_PATH_BYTES).then(|| raw.to_owned())
            })
            .collect::<Option<Vec<_>>>()?;
        Self::new(paths)
    }

    pub(crate) fn has_at_least(&self, count: usize) -> bool {
        self.paths.len() >= count
    }

    pub(crate) fn contains(&self, destination: &str) -> bool {
        self.paths.iter().any(|path| path.as_str() == destination)
    }

    pub(super) fn typed_bytes(&self) -> usize {
        self.typed_bytes
    }

    pub(super) fn to_typed_value(&self) -> Value {
        typed_value(&self.paths)
    }
}

fn typed_value(paths: &[String]) -> Value {
    json!({
        "type":"List",
        "value": paths.iter().map(|path| json!({"type":"FilePath","value":path}))
            .collect::<Vec<_>>(),
    })
}
