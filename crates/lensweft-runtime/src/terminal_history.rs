//! Bounded, passive terminal evidence retained by one trusted application.
//!
//! A historical record is not a running frame, current selection, durable
//! receipt or operation capability. Only the crate-private host may submit
//! an owner-committed fact. Every read checks its original display scope;
//! already returned metadata cannot be recalled.
#![forbid(unsafe_code)]

use crate::{
    debugger_observation::{Snapshot, Source},
    live_observation::{Receiver, View},
    run_control::{RunIdentity, Terminal},
    studio_evidence::{historical_debugger, AdapterRefusal, Debugger},
    text_run_session::TerminalFact,
};
use std::{collections::VecDeque, sync::Arc};

pub const MAX_TERMINALS: usize = 32;

/// Closed historical metadata: no payload, active step or command handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub identity: RunIdentity,
    pub terminal: Terminal,
    pub has_debugger_detail: bool,
}

struct Entry {
    summary: Summary,
    debugger: Option<Arc<Snapshot>>,
    fence: Receiver,
}

fn in_scope(fence: &Receiver) -> bool {
    // The original Source's display deadline and retirement, not a new
    // history timeout or proof of the old surface still being selected.
    matches!(fence.view(), View::Awaiting | View::Observed(_))
}

fn detail_matches(identity: RunIdentity, terminal: Terminal, detail: &Snapshot) -> bool {
    detail.source()
        == (Source::PortableText {
            selected_revision: identity.revision,
        })
        && historical_debugger(terminal, detail).is_some()
}

/// No public insertion or mutable record access. The trusted facade must
/// retain one store within its own display scope, not share it across apps.
#[derive(Default)]
pub(crate) struct TerminalHistory {
    rows: VecDeque<Entry>,
}

/// Borrowed, redacted reader issued from the trusted store. It neither owns
/// a source nor has an identity, writer, control or detail-selection API.
pub struct HistoryView<'a>(&'a TerminalHistory);

/// Public historical metadata, not a live observation or grant. The original
/// run/attempt, revision pin, node IDs and action values are not exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryFrame {
    pub terminal: Terminal,
    pub debugger: Option<Debugger>,
    refusal: Option<AdapterRefusal>,
}

impl HistoryFrame {
    /// Typed reason from the adapter's same terminal evidence. Not an owner
    /// gate explanation or a new retrospective permission.
    pub fn adapter_refusal(&self) -> Option<AdapterRefusal> {
        self.refusal
    }
}

impl HistoryView<'_> {
    /// Newest first. Sample the display fence anew for each returned row.
    /// A returned frame is point-in-time evidence, not permission to retain it.
    pub fn frames(&self) -> impl Iterator<Item = HistoryFrame> + '_ {
        self.0
            .rows
            .iter()
            .rev()
            .filter(|row| in_scope(&row.fence))
            .map(|row| {
                let detail = row
                    .debugger
                    .as_ref()
                    .and_then(|snapshot| historical_debugger(row.summary.terminal, snapshot));
                HistoryFrame {
                    terminal: row.summary.terminal,
                    debugger: detail.map(|(debugger, _)| debugger),
                    refusal: detail.and_then(|(_, refusal)| refusal),
                }
            })
    }
}

#[allow(
    dead_code,
    reason = "private history store awaiting trusted app wiring"
)]
impl TerminalHistory {
    pub(crate) fn view(&self) -> HistoryView<'_> {
        HistoryView(self)
    }

    /// Consume one same-invocation, nonreplayable fact issued by its Session.
    /// The facade supplies the admitted identity it owns, independently of
    /// the received fact. Keep the newest bounded set of authorized records.
    pub(crate) fn capture(&mut self, expected: RunIdentity, fact: TerminalFact<'_>) -> bool {
        self.prune();
        let Some((identity, terminal, debugger, fence)) = fact.snapshot() else {
            return false;
        };
        if expected != identity
            || !in_scope(&fence)
            || self.rows.iter().any(|row| row.summary.identity == identity)
        {
            return false;
        }
        let debugger = debugger.filter(|detail| detail_matches(identity, terminal, detail));
        if self.rows.len() == MAX_TERMINALS {
            self.rows.pop_front();
        }
        self.rows.push_back(Entry {
            summary: Summary {
                identity,
                terminal,
                has_debugger_detail: debugger.is_some(),
            },
            debugger,
            fence,
        });
        true
    }

    /// Remove rows after their original source retires or expires. The
    /// facade can do this when it loses display scope; reads hide them even
    /// before storage is pruned. Nothing here changes the execution source.
    pub(crate) fn prune(&mut self) {
        self.rows.retain(|row| in_scope(&row.fence));
    }

    /// Point-in-time authorized metadata, newest captured first. Do not
    /// cache it as a live view or use it after display scope is lost.
    pub(crate) fn summaries(&self) -> impl Iterator<Item = Summary> + '_ {
        self.rows
            .iter()
            .rev()
            .filter(|row| in_scope(&row.fence))
            .map(|row| row.summary)
    }

    /// The existing redacted detail for an exact invocation, when both
    /// recorded and still visible. A pin alone never identifies a run.
    pub(crate) fn detail(&self, identity: RunIdentity) -> Option<&Snapshot> {
        let row = self
            .rows
            .iter()
            .find(|row| row.summary.identity == identity)?;
        if !in_scope(&row.fence) {
            return None;
        }
        row.debugger.as_deref()
    }
}

#[cfg(test)]
mod tests;
