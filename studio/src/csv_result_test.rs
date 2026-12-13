//! Synthetic host only. Studio has no trusted coordinator, display policy or
//! run dispatch yet. Never construct a grant from an open draft in production.
use super::*;
use crate::csv_preview::Preview;
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::csv::host::{self, DisplayApproval, PendingDisplay};
use lensweft_runtime::{Bound, ReadGrant, ReadRequest, csv};
use lensweft_wait::{StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[path = "../../crates/lensweft-runtime/tests/support/mod.rs"]
mod support;
use support::Fixture;

fn scope(draft: &Draft) -> Option<Scope> {
    let Node::Action {
        id,
        action: action @ Action::Catalog(node),
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != ("csv.read", 1) {
        return None;
    }
    Some(Scope {
        workflow: draft.document().id().clone(),
        revision: draft.document().revision(),
        node: id.clone(),
        destination: node.bindings().outputs.get("table")?.clone(),
    })
}

// The token lives in this open draft only. Reopening identical bytes or
// starting a second request for the same revision invalidates the first.
struct Pending<'a> {
    token: Arc<[u8; 32]>,
    target: Scope,
    request: ReadRequest<'a>,
}

impl<'a> Pending<'a> {
    fn begin(draft: &mut Draft, request: ReadRequest<'a>) -> Option<Self> {
        let target = scope(draft)?;
        if request.workflow != draft.workflow_bytes() {
            return None;
        }
        let token: Arc<[u8; 32]> = Arc::new(Sha256::digest(request.workflow).into());
        draft.csv_request = Some(token.clone());
        draft.csv_preview = None;
        Some(Self {
            token,
            target,
            request,
        })
    }

    // Host side. Only the bounded, display-approved projection leaves here.
    fn run(self, display: Option<&'a DisplayApproval<'a>>) -> Delivery<'a> {
        let control = self.request.control;
        let deadline = self.request.deadline;
        let preview = host::prepare(self.request, display, |bound, columns| {
            project(&self.target, bound, columns)
        })
        .ok();
        Delivery {
            token: self.token,
            target: self.target,
            control,
            deadline,
            preview,
        }
    }
}

fn project(target: &Scope, bound: &Bound<csv::DataTable>, columns: &[bool]) -> Option<Preview> {
    if bound.node_id != target.node || bound.destination != target.destination {
        return None;
    }
    Some(Preview::from_visible_table(
        Scope {
            workflow: target.workflow.clone(),
            revision: target.revision,
            node: bound.node_id.clone(),
            destination: bound.destination.clone(),
        },
        bound.value.columns().map(|c| (c.name, c.ty, c.nullable)),
        bound.value.rows().iter().map(|row| row.cells()),
        columns,
    ))
}

struct Delivery<'a> {
    token: Arc<[u8; 32]>,
    target: Scope,
    control: &'a WaitControl,
    deadline: lensweft_wait::Deadline,
    preview: Option<PendingDisplay<'a, Preview>>,
}

impl Delivery<'_> {
    fn apply(self, draft: &mut Draft) -> bool {
        if !draft
            .csv_request
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(t, &self.token))
        {
            return false;
        }
        draft.csv_request = None;
        let Some(current) = scope(draft) else {
            return false;
        };
        // Stop or cancellation may arrive after runtime publication but before
        // the UI handles the callback. Never resurrect that completed sample.
        if current != self.target
            || <[u8; 32]>::from(Sha256::digest(draft.workflow_bytes())) != *self.token
            || self.deadline.remaining().is_zero()
            || self.control.check().is_err()
        {
            return false;
        }
        let preview = match self.preview {
            Some(pending) => match pending.release() {
                Ok(sample) => sample,
                Err(_) => return false,
            },
            None => Preview::failed(current),
        };
        draft.csv_preview = Some(preview);
        true
    }
}

fn published(f: &Fixture) -> (Vec<u8>, ReadGrant) {
    let OpenedWorkflow::Editable(workflow) = decode(&f.wire("csv.read")).unwrap() else {
        panic!("expected a synthetic CSV workflow");
    };
    let wire = workflow.to_bytes().unwrap();
    let grant = f.grant(&wire);
    (wire, grant)
}

// Synthetic independent display policy. Nothing in the workflow or CSV
// chooses visible columns. Unlisted positions must stay masked.
fn display_for<'a>(f: &Fixture, wire: &[u8], grant: &'a ReadGrant) -> DisplayApproval<'a> {
    DisplayApproval::from_authority(f.key(wire), grant, &[true, true]).unwrap()
}

fn open(wire: &[u8]) -> Draft {
    let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
        panic!("expected an editable synthetic workflow");
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(Id::new("read").unwrap());
    draft
}

#[gpui::test]
fn completed_table_reaches_properties_and_denial_replaces_it(cx: &mut gpui::TestAppContext) {
    let f = Fixture::new("id,note,hidden\r\n007,\"Đỗ, An\",private".as_bytes());
    let (wire, grant) = published(&f);
    let display = display_for(&f, &wire, &grant);
    let draft = open(&wire);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1366.), px(900.)));
    studio.update(cx, |s, cx| {
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::Vi;
        cx.notify();
    });
    let destination = Id::new("result").unwrap();
    for denied in [false, true] {
        let mut request = f.request(&wire, &grant);
        if denied {
            request.grant = None;
        }
        let pending = studio.update(cx, |s, cx| {
            let draft = s.document.editable_mut().unwrap();
            let pending = Pending::begin(draft, request).unwrap();
            assert!(visible_preview(draft, Some(&destination)).is_none());
            cx.notify();
            pending
        });
        cx.run_until_parked();
        debug_assert!(cx.debug_bounds("csv-preview-table").is_none());
        let delivery = pending.run(Some(&display));
        studio.update(cx, |s, cx| {
            assert!(delivery.apply(s.document.editable_mut().unwrap()));
            cx.notify();
        });
        cx.run_until_parked();
        debug_assert_eq!(cx.debug_bounds("csv-preview-table").is_some(), !denied);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let view = visible_preview(draft, Some(&destination)).unwrap();
            if denied {
                assert!(view.is_err());
            } else {
                let sample = view.unwrap();
                assert_eq!(sample.headers, ["\"id\"", "\"note\"", "•••"]);
                assert_eq!(sample.rows[0], ["\"007\"", "\"Đỗ, An\"", "•••"]);
            }
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());
        });
    }
}

#[test]
fn late_results_cannot_replace_a_newer_request_or_cross_reopen() {
    let f = Fixture::new(b"id\n007");
    let (wire, grant) = published(&f);
    let display = display_for(&f, &wire, &grant);
    let mut draft = open(&wire);
    let request = || f.request(&wire, &grant);
    let first = Pending::begin(&mut draft, request())
        .unwrap()
        .run(Some(&display));
    let second = Pending::begin(&mut draft, request())
        .unwrap()
        .run(Some(&display));
    assert!(!first.apply(&mut draft));
    assert!(second.apply(&mut draft));
    let late = Pending::begin(&mut draft, request())
        .unwrap()
        .run(Some(&display));
    let mut reopened = open(&wire);
    let current = Pending::begin(&mut reopened, request())
        .unwrap()
        .run(Some(&display));
    assert!(!late.apply(&mut reopened));
    assert!(current.apply(&mut reopened));
}

#[test]
fn different_wire_revision_or_output_is_never_accepted() {
    let f = Fixture::new(b"id\n007");
    let (wire, grant) = published(&f);
    let display = display_for(&f, &wire, &grant);
    let mut draft = open(&wire);
    // The same workflow ID and revision do not prove the same published bytes.
    let mut changed = open(&wire);
    let queued = Pending::begin(&mut changed, f.request(&wire, &grant))
        .unwrap()
        .run(Some(&display));
    changed.orient(Orientation::Horizontal);
    assert_eq!(changed.document().revision(), draft.document().revision());
    assert_ne!(changed.workflow_bytes(), wire);
    assert!(!queued.apply(&mut changed));
    assert!(Pending::begin(&mut changed, f.request(&wire, &grant)).is_none());
    for wrong_node in [true, false] {
        let mut target = scope(&draft).unwrap();
        let wrong = Id::new("wrong").unwrap();
        if wrong_node {
            target.node = wrong;
        } else {
            target.destination = wrong;
        }
        let mut slot = None;
        csv::execute(f.request(&wire, &grant), &mut slot).unwrap();
        assert!(project(&target, &slot.unwrap(), &[true]).is_none());
    }
    let late = Pending::begin(&mut draft, f.request(&wire, &grant))
        .unwrap()
        .run(Some(&display));
    let before = scope(&draft).unwrap();
    draft
        .set_binding(
            &draft.binding_target().unwrap(),
            Binding::Field {
                action: "csv.read".into(),
                version: 1,
                change: Change::Input {
                    key: "delimiter".into(),
                    value: Some(Input::Text(";".into())),
                },
            },
        )
        .unwrap();
    assert_ne!(before.revision, scope(&draft).unwrap().revision);
    assert!(!late.apply(&mut draft));
    assert!(draft.csv_preview.is_none());
}

#[test]
fn stop_and_cancel_before_execution_or_after_completion_discard_the_sample() {
    let f = Fixture::new(b"id\n007");
    let (wire, grant) = published(&f);
    let display = display_for(&f, &wire, &grant);
    let mut draft = open(&wire);
    for stop in [true, false] {
        let signal = StopSignal::default();
        let control = signal.control();
        let request = || ReadRequest {
            control: &control,
            ..f.request(&wire, &grant)
        };
        let late = Pending::begin(&mut draft, request())
            .unwrap()
            .run(Some(&display));
        if stop {
            signal.stop()
        } else {
            control.cancel()
        }
        assert!(!late.apply(&mut draft));
        let interrupted = Pending::begin(&mut draft, request())
            .unwrap()
            .run(Some(&display));
        assert!(!interrupted.apply(&mut draft));
        assert!(draft.csv_preview.is_none());
    }
}

#[test]
fn malformed_tail_never_exposes_earlier_valid_rows() {
    let f = Fixture::new(b"id\n007\n\"unfinished");
    let (wire, grant) = published(&f);
    let display = display_for(&f, &wire, &grant);
    let mut draft = open(&wire);
    let result = Pending::begin(&mut draft, f.request(&wire, &grant))
        .unwrap()
        .run(Some(&display));
    assert!(result.apply(&mut draft));
    let target = scope(&draft).unwrap();
    assert!(matches!(
        visible_preview(&draft, Some(&target.destination)),
        Some(Err(()))
    ));
}

#[test]
fn display_permission_is_positional_and_missing_policy_clears_the_prior_sample() {
    let f = Fixture::new(b"hidden,id,other\nprivate,007,private");
    let (wire, grant) = published(&f);
    let display = DisplayApproval::from_authority(f.key(&wire), &grant, &[false, true]).unwrap();
    let mut draft = open(&wire);
    let destination = scope(&draft).unwrap().destination;
    let request = || f.request(&wire, &grant);
    let allowed = Pending::begin(&mut draft, request())
        .unwrap()
        .run(Some(&display));
    assert!(allowed.apply(&mut draft));
    let sample = visible_preview(&draft, Some(&destination))
        .unwrap()
        .unwrap();
    assert_eq!(sample.headers, ["•••", "\"id\"", "•••"]);
    assert_eq!(sample.rows[0], ["•••", "\"007\"", "•••"]);

    let denied = Pending::begin(&mut draft, request()).unwrap().run(None);
    assert!(draft.csv_preview.is_none());
    assert!(denied.apply(&mut draft));
    assert!(matches!(
        visible_preview(&draft, Some(&destination)),
        Some(Err(()))
    ));
}

#[test]
fn queued_preview_rechecks_both_authorities_held_resource_and_deadline() {
    for fault in ["read", "display", "replace", "timeout"] {
        let f = Fixture::new(b"id\n007");
        let (wire, grant) = published(&f);
        let display = display_for(&f, &wire, &grant);
        let mut draft = open(&wire);
        let mut request = f.request(&wire, &grant);
        if fault == "timeout" {
            request.deadline =
                lensweft_wait::Deadline::after(std::time::Duration::from_millis(200)).unwrap();
        }
        let deadline = request.deadline;
        let queued = Pending::begin(&mut draft, request)
            .unwrap()
            .run(Some(&display));
        assert!(queued.preview.is_some(), "{fault}");
        match fault {
            "read" => grant.revoke(),
            "display" => display.revoke(),
            "replace" => {
                std::fs::rename(&f.path, f.path.with_extension("old")).unwrap();
                std::fs::write(&f.path, &f.bytes).unwrap();
            }
            _ => std::thread::sleep(deadline.remaining()),
        }
        assert!(!queued.apply(&mut draft), "{fault}");
        assert!(draft.csv_preview.is_none() && draft.csv_request.is_none());
    }
}
