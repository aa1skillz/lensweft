use lensweft_editor::{Action, Id, Node, WorkflowDocument};
use lensweft_runtime::{
    debugger_observation::{
        CompletedKind, CurrentStep, MissingEvidence, Snapshot, Source, State, ValueAvailability,
    },
    portable_text::{execute, Error, Request},
    simulation::{Plan, Status},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const TRIM: &[u8] = include_bytes!("../examples/text/trim.lwflow");
const RAW: &str = "sentinel private Text 2026";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

#[test]
fn preview_observes_only_completed_ticks_and_keeps_earlier_snapshots_immutable() {
    let log = |name| Node::Action {
        id: id(name),
        action: Action::Log {
            message: RAW.into(),
        },
    };
    let doc = WorkflowDocument::new(
        id("draft"),
        12,
        vec![
            Node::If {
                id: id("choose"),
                condition: false,
                then_body: vec![log("skipped")],
                else_body: vec![log("taken")],
            },
            log("tail"),
        ],
    )
    .unwrap();
    let stop = StopSignal::default();
    let mut sim = Plan::validate(&doc, &[RAW]).unwrap().start(&stop);
    let initial = Snapshot::from_preview(&sim);
    assert_eq!(initial.source(), Source::DraftSimulation { revision: 12 });
    assert_eq!(initial.state(), &State::Preview(Status::Running));
    assert_eq!(initial.current_step(), CurrentStep::NoActiveFrameObserved);
    assert!(initial.history().is_empty());
    assert_eq!(sim.advance(), Status::Running);
    let branch = Snapshot::from_preview(&sim);
    assert_eq!(branch.history().len(), 1);
    assert_eq!(branch.history()[0].node(), &id("choose"));
    assert_eq!(branch.history()[0].kind(), CompletedKind::PreviewBranch);
    assert_eq!(sim.advance(), Status::Running);
    let prefix = Snapshot::from_preview(&sim);
    assert_eq!(prefix.history().len(), 2);
    assert_eq!(prefix.history()[1].node(), &id("taken"));
    assert_eq!(prefix.history()[1].kind(), CompletedKind::PreviewLog);
    assert_eq!(prefix.value_availability(), ValueAvailability::NotReported);
    assert!(!format!("{prefix:?}").contains(RAW));

    stop.stop();
    // A stop request is not a terminal observation until the engine reports it.
    assert_eq!(Snapshot::from_preview(&sim), prefix);
    assert_eq!(sim.advance(), Status::Stopped);
    let stopped = Snapshot::from_preview(&sim);
    assert_eq!(stopped.state(), &State::Preview(Status::Stopped));
    assert_eq!(stopped.history(), prefix.history());
    assert_eq!(stopped.current_step(), CurrentStep::NoActiveFrameObserved);
    assert!(initial.history().is_empty());
    assert_eq!(branch.history().len(), 1);

    let mut fresh = Plan::validate(&doc, &[RAW])
        .unwrap()
        .start(&StopSignal::default());
    assert_eq!(fresh.advance(), Status::Running);
    assert_eq!(fresh.advance(), Status::Running);
    assert_eq!(fresh.advance(), Status::Complete);
    let complete = Snapshot::from_preview(&fresh);
    assert_eq!(complete.state(), &State::Preview(Status::Complete));
    assert_eq!(complete.history()[..2], *prefix.history());
    assert_eq!(complete.history()[2].node(), &id("tail"));
}

fn request<'a>(
    wire: &'a [u8],
    control: &'a WaitControl,
    selected_revision: [u8; 32],
    inputs: &'a HashMap<Id, lensweft_editor::Input>,
) -> Request<'a> {
    Request {
        workflow: wire,
        inputs,
        control,
        revision_hash: selected_revision,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    }
}

#[test]
fn observes_actual_text_completion_including_empty_text_without_exposing_values() {
    let control = StopSignal::default().control();
    let inputs = HashMap::new();
    for text in [RAW, " \t"] {
        let mut wire: serde_json::Value = serde_json::from_slice(TRIM).unwrap();
        wire["body"][0]["inputs"]["text"] =
            json!({"kind":"literal","value":{"type":"Text","value":text}});
        let wire = serde_json::to_vec(&wire).unwrap();
        let revision = Sha256::digest(&wire).into();
        let mut slot = None;
        let was_empty = slot.is_none();
        let result = execute(request(&wire, &control, revision, &inputs), &mut slot);
        assert_eq!(result, Ok(()));
        let node = slot.as_ref().map(|binding| &binding.node_id);
        let snap = Snapshot::from_text_return(revision, revision, was_empty, result, node).unwrap();

        assert_eq!(slot.unwrap().value, text.trim());
        assert_eq!(
            snap.source(),
            Source::PortableText {
                selected_revision: revision
            }
        );
        assert_eq!(snap.state(), &State::TextCompleted);
        assert_eq!(snap.current_step(), CurrentStep::NoActiveFrameObserved);
        assert_eq!(snap.value_availability(), ValueAvailability::BoundText);
        assert_eq!(snap.history().len(), 1);
        assert_eq!(snap.history()[0].node(), &id("cleanCode"));
        assert_eq!(snap.history()[0].kind(), CompletedKind::BoundText);
        assert!(!format!("{snap:?}").contains(RAW));
    }
}

#[test]
fn refuses_stale_success_evidence_and_never_relabels_old_values_as_new() {
    let control = StopSignal::default().control();
    let inputs = HashMap::new();
    let revision: [u8; 32] = Sha256::digest(TRIM).into();
    let mut changed = revision;
    changed[0] ^= 1;
    for (current, drop_node, already_occupied, missing) in [
        (changed, false, false, MissingEvidence::SelectionChanged),
        (revision, true, false, MissingEvidence::NoNewBinding),
        (revision, false, true, MissingEvidence::SlotWasOccupied),
    ] {
        let mut slot = None;
        let was_empty = slot.is_none();
        let result = execute(request(TRIM, &control, revision, &inputs), &mut slot);
        assert_eq!(result, Ok(()));
        let completed_node = slot.as_ref().map(|binding| &binding.node_id);
        assert!(completed_node.is_some());
        assert_eq!(
            Snapshot::from_text_return(
                revision,
                current,
                was_empty && !already_occupied,
                result,
                if drop_node { None } else { completed_node },
            ),
            Err(missing)
        );
    }

    let mut occupied = Some(Bound {
        node_id: id("older"),
        destination: id("olderResult"),
        value: RAW.into(),
    });
    let was_empty = occupied.is_none();
    let result = execute(request(TRIM, &control, revision, &inputs), &mut occupied);
    assert_eq!(result, Err(Error::Occupied));
    let old_node = occupied.as_ref().map(|binding| &binding.node_id);
    let refused =
        Snapshot::from_text_return(revision, revision, was_empty, result, old_node).unwrap();
    assert_eq!(refused.state(), &State::TextRefused(Error::Occupied));
    assert_eq!(refused.value_availability(), ValueAvailability::NotProduced);
    assert!(refused.history().is_empty());
    assert!(!format!("{refused:?}").contains("older"));
    assert_eq!(occupied.unwrap().value, RAW);

    let mut empty = None;
    let result = execute(request(TRIM, &control, changed, &inputs), &mut empty);
    assert_eq!(result, Err(Error::StaleRevision));
    let snap = Snapshot::from_text_return(changed, changed, true, result, None).unwrap();
    assert_eq!(snap.state(), &State::TextRefused(Error::StaleRevision));
    assert!(snap.history().is_empty());
    assert!(empty.is_none());
}

#[test]
fn preserves_actual_wait_refusals_without_a_current_frame_or_completion() {
    let inputs = HashMap::new();
    let revision = Sha256::digest(TRIM).into();
    for reason in [
        WaitError::Stopped,
        WaitError::Cancelled,
        WaitError::TimedOut,
    ] {
        let stop = StopSignal::default();
        let control = stop.control();
        let mut req = request(TRIM, &control, revision, &inputs);
        match reason {
            WaitError::Stopped => {
                control.cancel();
                stop.stop();
            }
            WaitError::Cancelled => control.cancel(),
            WaitError::TimedOut => {
                req.deadline = Deadline::after(Duration::from_millis(1)).unwrap();
                std::thread::sleep(req.deadline.remaining());
            }
            _ => unreachable!(),
        }
        let mut slot = None;
        let result = execute(req, &mut slot);
        assert_eq!(result, Err(Error::Wait(reason)));
        let snapshot = Snapshot::from_text_return(revision, revision, true, result, None).unwrap();
        assert_eq!(snapshot.state(), &State::TextRefused(Error::Wait(reason)));
        assert_eq!(snapshot.current_step(), CurrentStep::NoActiveFrameObserved);
        assert_eq!(
            snapshot.value_availability(),
            ValueAvailability::NotProduced
        );
        assert!(snapshot.history().is_empty());
        assert!(slot.is_none());
    }
}
