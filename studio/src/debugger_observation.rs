//! Redacted Wave K rendering. An observation is read once per frame from
//! the exact host attachment; the view never stores host state or snapshots.
use super::*;
use crate::wave_k_presentation::{PaintEvidence, elapsed_text};
use lensweft_runtime::{
    debugger_observation::{CompletedKind, Snapshot, Source, State, ValueAvailability},
    live_observation::{Effect, StopRequest, Terminal, View, Withheld},
    portable_text::Error as TextError,
    run_control::{Evidence as TerminalEvidence, Terminal as OwnerTerminal, TerminalKind},
    studio_evidence::{AdapterRefusal, Debugger as RedactedDebugger, Frame},
    terminal_history::HistoryView,
};
use lensweft_wait::WaitError;

#[path = "terminal_history_view.rs"]
mod history_view;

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

fn historical_label(fact: OwnerTerminal) -> Msg {
    let reason = match fact.evidence {
        TerminalEvidence::Adapter => match fact.kind {
            TerminalKind::Completed => Terminal::Completed,
            TerminalKind::ObservedStop => Terminal::ObservedStop,
            TerminalKind::Cancelled => Terminal::Cancelled,
            TerminalKind::TimedOut => Terminal::TimedOut,
            TerminalKind::StaleRevision => Terminal::StaleRevision,
            TerminalKind::Refused => Terminal::Refused,
        },
        TerminalEvidence::OwnerGate => Terminal::PublicationWithheld(match fact.kind {
            TerminalKind::ObservedStop => Withheld::StopAccepted,
            TerminalKind::Cancelled => Withheld::Cancelled,
            TerminalKind::TimedOut => Withheld::TimedOut,
            _ => Withheld::Refused,
        }),
    };
    terminal_label(Some(reason))
}

/// Render a borrowed, live-gated history from the trusted Runtime owner.
/// Never save a frame in Studio or infer history by watching current states.
fn terminal_history_card(
    history: Option<HistoryView<'_>>,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let l = |en, vi| locale.label(Msg::Source(en, vi));
    let card = div()
        .id("debugger-terminal-history")
        .debug_selector(|| "debugger-terminal-history".into())
        .flex()
        .flex_col()
        .gap_1()
        .text_color(rgb(theme.muted))
        .child(l(
            "Terminal history · Observation only",
            "Lịch sử kết quả · Chỉ quan sát",
        ));
    let Some(history) = history else {
        let message = l(
            "No authorized history feed",
            "Chưa có lịch sử được cấp quyền",
        );
        return card.child(
            div()
                .id("debugger-history-unavailable")
                .role(Role::Status)
                .aria_label(message)
                .child(message),
        );
    };
    // Count rendered rows in the same pass that checks their display fences.
    // A second read could have a different scope. Positions are not run IDs.
    let mut list = div()
        .id("debugger-terminal-history-list")
        .debug_selector(|| "debugger-terminal-history-list".into())
        .role(Role::List)
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0();
    let mut shown = 0;
    for (i, frame) in history_view::recent(&history).enumerate() {
        shown = i + 1;
        let outcome = locale.label(historical_label(frame.terminal));
        let title = format!("{shown} · {outcome}");
        let completed = frame.completed_steps.map(|count| {
            let observed = l("Completed steps observed", "Số bước đã quan sát hoàn tất");
            format!("{observed} · {count}")
        });
        let bound = frame
            .text_bound
            .then(|| locale.label(Msg::DebuggerEvidenceBound));
        let row_label = [Some(title.as_str()), completed.as_deref(), bound]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let mut row = div()
            .id(("debugger-historical-terminal", i))
            .debug_selector(move || format!("debugger-historical-terminal-{i}"))
            .role(Role::ListItem)
            .aria_label(row_label)
            .aria_position_in_set(i)
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .border_t_1()
            .border_color(rgb(theme.border))
            .pt_1()
            .child(
                div()
                    .text_color(rgb(theme.ink))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        if let Some(completed) = completed {
            row = row.child(completed);
        }
        if let Some(bound) = bound {
            row = row.child(bound);
        }
        list = list.child(row);
    }
    if shown == 0 {
        let message = l(
            "No terminal evidence in this display scope",
            "Chưa có kết quả quan sát trong phạm vi hiển thị",
        );
        return card.child(
            div()
                .id("debugger-history-authorized-empty")
                .role(Role::Status)
                .aria_label(message)
                .child(message),
        );
    }
    let order = l("Newest first", "Mới nhất trước");
    let visible = l("Shown", "Đang hiển thị");
    let summary = format!("{visible} · {shown} · {order}");
    card.child(summary.clone())
        .child(list.aria_label(summary).aria_size_of_set(shown))
}

// Display time only for the actual adapter return identified by this accepted
// observation and snapshot. No deadline arithmetic, veto, or preview timing.
pub(in crate::studio) fn measured_elapsed(evidence: &PaintEvidence) -> Option<std::time::Duration> {
    let View::Observed(observed) = evidence.view else {
        return None;
    };
    if observed.effect == Effect::Unknown {
        return None;
    }
    details(observed.terminal, evidence.debugger.as_deref()?)?;
    evidence.adapter_elapsed
}

pub(super) fn card(
    observed: Option<&PaintEvidence>,
    history: Option<HistoryView<'_>>,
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
    let elapsed = observed.and_then(measured_elapsed);
    let view = observed.map(|evidence| (evidence.view, evidence.debugger.as_deref()));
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
                } else if let Some(refused) = detail.refusal
                    && refused != terminal_label(observed.terminal)
                {
                    details_body = details_body.child(
                        div()
                            .id("debugger-observed-refusal")
                            .debug_selector(|| "debugger-observed-refusal".into())
                            .child(l(refused)),
                    );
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
    .when_some(elapsed, |d, elapsed| {
        let label = locale.label(Msg::Source("Adapter elapsed", "Thời gian chạy bộ xử lý"));
        d.child(
            div()
                .id("debugger-adapter-elapsed")
                .debug_selector(|| "debugger-adapter-elapsed".into())
                .text_color(rgb(theme.muted))
                .child(format!("{label} · {}", elapsed_text(elapsed))),
        )
    })
    .child(terminal_history_card(history, locale, theme))
}

fn adapter_refusal_label(reason: AdapterRefusal) -> Msg {
    match reason {
        AdapterRefusal::InvalidBinding => Msg::DebuggerEvidenceInvalidBinding,
        AdapterRefusal::Unsupported => Msg::DebuggerEvidenceUnsupported,
        AdapterRefusal::EmptyPattern => Msg::DebuggerEvidenceEmptyPattern,
        AdapterRefusal::EmptyFilename => Msg::DebuggerEvidenceEmptyFilename,
        AdapterRefusal::TooLarge => Msg::DebuggerEvidenceTooLarge,
        AdapterRefusal::Occupied => Msg::DebuggerEvidenceOccupied,
        AdapterRefusal::StaleRevision => Msg::DebuggerEvidenceStalePin,
        AdapterRefusal::ObservedStop => Msg::DebuggerEvidenceActionStop,
        AdapterRefusal::Cancelled => Msg::DebuggerEvidenceCancelled,
        AdapterRefusal::TimedOut => Msg::DebuggerEvidenceTimedOut,
        AdapterRefusal::Other => Msg::DebuggerEvidenceRefused,
    }
}

fn sealed_metadata(
    frame: RedactedDebugger,
    reason: Option<AdapterRefusal>,
    locale: Locale,
    status: Msg,
) -> Div {
    let count = locale.label(Msg::Source(
        "Observed completed steps",
        "Số bước đã quan sát hoàn tất",
    ));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(format!("{count} · {}", frame.completed_steps))
        .when(frame.values == ValueAvailability::BoundText, |d| {
            d.child(locale.label(Msg::DebuggerEvidenceBound))
        })
        .when_some(
            reason
                .map(adapter_refusal_label)
                .filter(|&label| label != status),
            |d, msg| d.child(locale.label(msg)),
        )
}

/// Read the selected, host-issued Runtime frame and optional original-scope
/// history synchronously. No legacy Snapshot, run identity, clock estimate,
/// UI control or authoritative action payload enters this path.
#[allow(
    dead_code,
    reason = "used by the trusted selected-surface lab bridge only"
)]
pub(in crate::studio) fn sealed_card(
    frame: Frame,
    history: Option<HistoryView<'_>>,
    locale: Locale,
    theme: Theme,
) -> impl IntoElement {
    let l = |key| locale.label(key);
    let mut card = div()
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
    let status = match frame.view {
        View::Detached => Msg::DebuggerEvidenceDetached,
        View::Awaiting => Msg::DebuggerEvidenceAwaiting,
        View::Disconnected => Msg::DebuggerEvidenceDisconnected,
        View::Expired => Msg::DebuggerEvidenceExpired,
        View::Revoked => Msg::DebuggerEvidenceRevoked,
        View::Observed(observed) => {
            let status = terminal_label(observed.terminal);
            card = card
                .when_some(
                    match observed.stop {
                        StopRequest::Unobserved => None,
                        StopRequest::Requested => Some(Msg::DebuggerEvidenceStopRequested),
                        StopRequest::Accepted => Some(Msg::DebuggerEvidenceStopAccepted),
                    },
                    |d, message| d.child(l(message)),
                )
                .when(observed.effect == Effect::Unknown, |d| {
                    d.child(
                        div()
                            .id("debugger-sealed-unknown-effect")
                            .role(Role::Alert)
                            .text_color(rgb(theme.danger))
                            .child(l(Msg::DebuggerEvidenceUnknown)),
                    )
                })
                .when_some(frame.debugger, |d, detail| {
                    d.child(
                        div()
                            .id("debugger-sealed-current-detail")
                            .debug_selector(|| "debugger-sealed-current-detail".into())
                            .child(sealed_metadata(
                                detail,
                                frame.adapter_refusal(),
                                locale,
                                status,
                            )),
                    )
                });
            if let Some(history) = history {
                let rows = history.frames().take(8).enumerate().map(|(i, item)| {
                    let status = historical_label(item.terminal);
                    div()
                        .id(("debugger-sealed-history", i))
                        .debug_selector(move || format!("debugger-sealed-history-{i}"))
                        .role(Role::ListItem)
                        .flex()
                        .flex_col()
                        .child(l(status))
                        .when_some(item.debugger, |d, detail| {
                            d.child(sealed_metadata(
                                detail,
                                item.adapter_refusal(),
                                locale,
                                status,
                            ))
                        })
                });
                card = card.child(
                    div()
                        .id("debugger-sealed-session-evidence")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(l(Msg::Source(
                            "Terminal history · Observation only",
                            "Lịch sử kết quả · Chỉ quan sát",
                        )))
                        .children(rows),
                );
            }
            status
        }
    };
    card.child(
        div()
            .id("debugger-observed-status")
            .debug_selector(|| "debugger-observed-status".into())
            .font_weight(FontWeight::MEDIUM)
            .child(l(status)),
    )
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
    fn adapter_elapsed_requires_current_matching_terminal_without_unknown_effect() {
        use lensweft_runtime::live_observation::Observation;
        let snapshot = Rc::new(snapshot(&StopSignal::default().control()));
        let elapsed = Duration::from_millis(1);
        let facts = |terminal, effect| {
            View::Observed(Observation {
                stop: StopRequest::Unobserved,
                terminal,
                effect,
            })
        };
        let accepted = facts(Some(Terminal::Completed), Effect::Unreported);
        let gates = |view| {
            measured_elapsed(&PaintEvidence {
                view,
                debugger: Some(snapshot.clone()),
                adapter_elapsed: Some(elapsed),
            })
        };
        assert_eq!(gates(accepted), Some(elapsed));
        for closed in [
            View::Awaiting,
            View::Detached,
            View::Revoked,
            View::Disconnected,
            View::Expired,
            facts(None, Effect::Unreported),
            facts(Some(Terminal::Completed), Effect::Unknown),
            facts(Some(Terminal::ObservedStop), Effect::Unreported),
            facts(
                Some(Terminal::PublicationWithheld(Withheld::StopAccepted)),
                Effect::Unreported,
            ),
        ] {
            assert_eq!(gates(closed), None);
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
