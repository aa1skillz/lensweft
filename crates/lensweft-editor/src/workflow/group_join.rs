//! Closed v1 Group and Join authoring options. No execution or authority grant.

pub mod group;
pub mod join;
mod syntax;

pub(in crate::workflow) use syntax::exact_label_token;
pub use syntax::{DraftIssue, RemainingProof};
