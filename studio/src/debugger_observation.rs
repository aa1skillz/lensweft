//! Redacted Wave K rendering. An observation is read once per frame from
//! the exact host attachment; the view never stores host state or snapshots.
use super::*;
use lensweft_runtime::{
    debugger_observation::{CompletedKind, Snapshot, Source, State, ValueAvailability},
    live_observation::{Effect, StopRequest, Terminal, View, Withheld},
    portable_text::Error as TextError,
};
use lensweft_wait::WaitError;

struct Details<'a> {
    revision: [u8; 32],
    completed: Option<&'a Id>,
    refusal: Option<Msg>,
}

fn refusal(error: &TextError) -> (Terminal, Msg) {
    match error {
        TextError::StaleRevision => (Terminal::StaleRevision, Msg::DebuggerEvidenceStalePin),
        TextError::Wait(WaitError::Stopped) => {
            (Terminal::ObservedStop, Msg::DebuggerEvidenceActionStop)
        }
        TextError::Wait(WaitError::Cancelled) => {
            (Terminal::Cancelled, Msg::DebuggerEvidenceCancelled)
        }
        TextError::Wait(WaitError::TimedOut) => (Terminal::TimedOut, Msg::DebuggerEvidenceTimedOut),
        TextError::InvalidBinding => (Terminal::Refused, Msg::DebuggerEvidenceInvalidBinding),
        TextError::TooLarge => (Terminal::Refused, Msg::DebuggerEvidenceTooLarge),
        TextError::Unsupported => (Terminal::Refused, Msg::DebuggerEvidenceUnsupported),
        TextError::EmptyPattern => (Terminal::Refused, Msg::DebuggerEvidenceEmptyPattern),
        TextError::EmptyFilename => (Terminal::Refused, Msg::DebuggerEvidenceEmptyFilename),
        TextError::Occupied => (Terminal::Refused, Msg::DebuggerEvidenceOccupied),
        _ => (Terminal::Refused, Msg::DebuggerEvidenceRefused),
    }
}

fn details(status: Option<Terminal>, snapshot: &Snapshot) -> Option<Details<'_>> {
    let Source::PortableText { selected_revision } = snapshot.source() else {
        // Preview-generated metadata must never appear as a lab completion.
        return None;
    };
    match (status?, snapshot.state(), snapshot.value_availability()) {
        (Terminal::Completed, State::TextCompleted, ValueAvailability::BoundText) => {
            let [row] = snapshot.history() else {
                return None;
            };
            (row.kind() == CompletedKind::BoundText).then(|| Details {
                revision: selected_revision,
                completed: Some(row.node()),
                refusal: None,
            })
        }
        (terminal, State::TextRefused(error), ValueAvailability::NotProduced)
            if snapshot.history().is_empty() =>
        {
            let (returned, reason) = refusal(error);
            (returned == terminal).then_some(Details {
                revision: selected_revision,
                completed: None,
                refusal: Some(reason),
            })
        }
        // A staged leaf result shown beside owner veto could look published.
        _ => None,
    }
}

fn terminal_label(terminal: Option<Terminal>) -> Msg {
    match terminal {
        None => Msg::DebuggerEvidenceNoResult,
        Some(Terminal::Completed) => Msg::DebuggerEvidenceCompleted,
        Some(Terminal::ObservedStop) => Msg::DebuggerEvidenceActionStop,
        Some(Terminal::Cancelled) => Msg::DebuggerEvidenceCancelled,
        Some(Terminal::TimedOut) => Msg::DebuggerEvidenceTimedOut,
        Some(Terminal::Refused) => Msg::DebuggerEvidenceRefused,
        Some(Terminal::StaleRevision) => Msg::DebuggerEvidenceStalePin,
        Some(Terminal::PublicationWithheld(why)) => match why {
            Withheld::StopAccepted => Msg::DebuggerEvidenceWithheldStop,
            Withheld::Cancelled => Msg::DebuggerEvidenceWithheldCancel,
            Withheld::TimedOut => Msg::DebuggerEvidenceWithheldTimeout,
            Withheld::Refused => Msg::DebuggerEvidenceWithheld,
        },
    }
}

pub(super) fn card(
    view: Option<(View, Option<&Snapshot>)>,
    locale: Locale,
    theme: Theme,
) -> impl IntoElement {
    let l = |key| locale.label(key);
    let card = div()
        .id("debugger-observed")
        .debug_selector(|| "debugger-observed".into())
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(l(Msg::DebuggerEvidenceTitle)),
        );

    let mut details_body = div().flex().flex_col().gap_2();
    let status = match view {
        None | Some((View::Detached, _)) => Msg::DebuggerEvidenceDetached,
        Some((View::Awaiting, _)) => Msg::DebuggerEvidenceAwaiting,
        Some((View::Disconnected, _)) => Msg::DebuggerEvidenceDisconnected,
        Some((View::Expired, _)) => Msg::DebuggerEvidenceExpired,
        Some((View::Revoked, _)) => Msg::DebuggerEvidenceRevoked,
        Some((View::Observed(observed), snapshot)) => {
            if let Some(req) = match observed.stop {
                StopRequest::Unobserved => None,
                StopRequest::Requested => Some(Msg::DebuggerEvidenceStopRequested),
                StopRequest::Accepted => Some(Msg::DebuggerEvidenceStopAccepted),
            } {
                details_body = details_body.child(div().child(l(req)));
            }
            if observed.effect == Effect::Unknown {
                details_body = details_body.child(
                    div()
                        .id("debugger-effect-unknown")
                        .role(Role::Alert)
                        .text_color(rgb(theme.danger))
                        .child(l(Msg::DebuggerEvidenceUnknown)),
                );
            }
            if let Some(detail) = snapshot.and_then(|fact| details(observed.terminal, fact)) {
                let mut pin = String::with_capacity(64);
                for b in detail.revision {
                    use std::fmt::Write as _;
                    write!(pin, "{b:02x}").expect("format SHA-256");
                }
                let label = l(Msg::DebuggerEvidencePin);
                details_body = details_body.child(
                    div()
                        .id("debugger-observed-revision")
                        .debug_selector(|| "debugger-observed-revision".into())
                        .aria_label(format!("{label} {pin}"))
                        // Keep the whole pin available to assistive technology,
                        // but do not let it blow out a narrow presentation.
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .child(format!("{label} · {}…", &pin[..12])),
                );
                if let Some(node) = detail.completed {
                    let history = l(Msg::DebuggerSessionHistory);
                    let completed = format!(
                        "{} · {}",
                        l(Msg::DebuggerEvidenceCompletedStep),
                        node.as_str()
                    );
                    details_body = details_body.child(
                        div()
                            .id("debugger-observed-history")
                            .role(Role::List)
                            .aria_label(history)
                            .aria_size_of_set(1)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .border_t_1()
                            .border_color(rgb(theme.border))
                            .pt_2()
                            .child(div().text_color(rgb(theme.muted)).child(history))
                            .child(
                                div()
                                    .id("debugger-observed-completed")
                                    .debug_selector(|| "debugger-observed-completed".into())
                                    .role(Role::ListItem)
                                    .aria_label(completed.clone())
                                    .min_w_0()
                                    .truncate()
                                    .child(completed),
                            )
                            .child(
                                div()
                                    .text_color(rgb(theme.muted))
                                    .child(l(Msg::DebuggerEvidenceBound)),
                            ),
                    );
                } else if let Some(refused) = detail.refusal {
                    if refused != terminal_label(observed.terminal) {
                        details_body = details_body.child(
                            div()
                                .id("debugger-observed-refusal")
                                .debug_selector(|| "debugger-observed-refusal".into())
                                .child(l(refused)),
                        );
                    }
                }
            }
            terminal_label(observed.terminal)
        }
    };
    card.child(
        div()
            .id("debugger-observed-status")
            .debug_selector(|| "debugger-observed-status".into())
            .role(Role::Status)
            .font_weight(FontWeight::MEDIUM)
            .child(l(status)),
    )
    .child(details_body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_runtime::portable_text::{Request, execute};
    use lensweft_wait::{Deadline, StopSignal};
    use sha2::{Digest, Sha256};
    use std::{collections::HashMap, time::Duration};

    const WIRE: &[u8] = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");

    fn snapshot(control: &lensweft_wait::WaitControl) -> Snapshot {
        let revision: [u8; 32] = Sha256::digest(WIRE).into();
        let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
        let mut slot = None;
        let outcome = execute(
            Request {
                workflow: WIRE,
                revision_hash: revision,
                inputs: &HashMap::new(),
                control,
                deadline,
            },
            &mut slot,
        );
        Snapshot::from_text_return(
            revision,
            revision,
            true,
            outcome,
            slot.as_ref().map(|done| &done.node_id),
        )
        .unwrap()
    }

    #[test]
    fn actual_leaf_completion_cannot_render_under_owner_veto_or_an_unknown_return() {
        let observed = snapshot(&StopSignal::default().control());
        let complete = details(Some(Terminal::Completed), &observed).unwrap();
        assert_eq!(complete.completed.unwrap().as_str(), "cleanCode");
        assert_eq!(complete.revision, <[u8; 32]>::from(Sha256::digest(WIRE)));
        for rejected in [
            None,
            Some(Terminal::PublicationWithheld(Withheld::StopAccepted)),
            Some(Terminal::TimedOut),
        ] {
            assert!(details(rejected, &observed).is_none());
        }
    }

    #[test]
    fn actual_stopped_leaf_never_creates_a_completed_frame() {
        let stop = StopSignal::default();
        stop.stop();
        let observed = snapshot(&stop.control());
        let refused = details(Some(Terminal::ObservedStop), &observed).unwrap();
        assert!(refused.completed.is_none());
        assert_eq!(refused.refusal, Some(Msg::DebuggerEvidenceActionStop));
        assert!(details(Some(Terminal::Completed), &observed).is_none());
        assert_ne!(
            terminal_label(Some(Terminal::PublicationWithheld(Withheld::StopAccepted))),
            terminal_label(Some(Terminal::ObservedStop))
        );
    }
}
