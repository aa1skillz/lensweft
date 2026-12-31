//! Bounded authoring metadata for exact PDF page indexes. No PDF or path IO.
use std::{collections::HashSet, fmt};

use serde_json::{json, Value};

const MAX_COUNT: usize = 256;
const MAX_INDEX: u32 = 1_000_000;
const MAX_TYPED_BYTES: usize = 65_536;

/// An ordered List of distinct positive, 1-based physical page indexes.
/// Stores only already-validated configuration, never reads a document.
#[derive(Clone, Eq, PartialEq)]
pub struct PdfPageList {
    pages: Vec<u32>,
    typed_bytes: usize,
}

impl fmt::Debug for PdfPageList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PdfPageList([redacted])")
    }
}

impl PdfPageList {
    pub fn new(pages: Vec<u32>) -> Option<Self> {
        let mut seen = HashSet::new();
        if !(1..=MAX_COUNT).contains(&pages.len())
            || !pages
                .iter()
                .all(|n| (1..=MAX_INDEX).contains(n) && seen.insert(*n))
        {
            return None;
        }
        let typed_bytes = serde_json::to_vec(&typed_value(&pages)).ok()?.len();
        (typed_bytes <= MAX_TYPED_BYTES).then_some(Self { pages, typed_bytes })
    }

    pub fn pages(&self) -> &[u32] {
        &self.pages
    }

    pub(super) fn from_projected(payload: &Value) -> Option<Self> {
        let items = payload.as_array()?;
        if !(1..=MAX_COUNT).contains(&items.len()) {
            return None;
        }
        let pages = items
            .iter()
            .map(|item| {
                // The incumbent decoder rejects duplicate object keys first.
                let object = item.as_object()?;
                if object.len() != 2 || object.get("type")?.as_str()? != "Integer" {
                    return None;
                }
                let raw = object.get("value")?.as_str()?;
                if raw.len() > 7 || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit())
                {
                    return None;
                }
                raw.parse::<u32>().ok()
            })
            .collect::<Option<Vec<_>>>()?;
        Self::new(pages)
    }

    pub(super) fn typed_bytes(&self) -> usize {
        self.typed_bytes
    }

    pub(super) fn to_typed_value(&self) -> Value {
        typed_value(&self.pages)
    }
}

fn typed_value(pages: &[u32]) -> Value {
    json!({
        "type":"List",
        "value": pages.iter().map(|page| json!({"type":"Integer","value":page.to_string()}))
            .collect::<Vec<_>>(),
    })
}
