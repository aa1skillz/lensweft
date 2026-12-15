use super::*;
use lensweft_runtime::live_observation::{Delivery, Retirement};

#[test]
fn simultaneous_receivers_remain_independent_and_share_one_terminal() {
    let mut session = LabSession::new();
    let identity = session.identity();
    let expiry = session.original_expiry();
    let old = session.attach(Presentation::Studio);
    let pending = session.attach(Presentation::Floating);
    assert_eq!(pending.presentation(), Presentation::Floating);
    assert!(old.same_session(&pending));
    assert_eq!(old.observation().view(), View::Awaiting);
    assert_eq!(pending.observation().view(), View::Awaiting);
    assert!(session.run_once());
    assert!(!session.run_once());
    assert!(session.refresh(&old) && session.refresh(&pending));
    for view in [&old, &pending] {
        let (frame, snapshot) = view.observation().debugger();
        assert!(matches!(
            frame,
            View::Observed(Observation {
                terminal: Some(Terminal::Completed),
                ..
            })
        ));
        let snapshot = snapshot.unwrap();
        assert_eq!(
            snapshot.value_availability(),
            lensweft_runtime::debugger_observation::ValueAvailability::BoundText
        );
        assert_eq!(snapshot.history().len(), 1);
        assert_eq!(snapshot.history()[0].node().as_str(), "cleanCode");
    }
    old.detach();
    assert_eq!(old.observation().view(), View::Detached);
    assert_eq!(
        pending.observation().view(),
        View::Observed(Observation {
            stop: StopRequest::Unobserved,
            terminal: Some(Terminal::Completed),
            effect: Effect::Unreported,
        })
    );
    assert!(session.identity() == identity && session.original_expiry() == expiry);
}

#[test]
fn rejects_equal_identity_and_superseded_delivery_and_clears_debugger_after_disconnect() {
    let mut original = LabSession::new();
    let old = original.attach(Presentation::Studio);
    original.request_stop_for_fixture();
    assert!(original.refresh(&old));
    assert_eq!(
        old.observation().debugger().0,
        View::Observed(Observation {
            stop: StopRequest::Requested,
            terminal: None,
            effect: Effect::Unreported,
        })
    );
    let pending: Delivery = original
        .observation
        .borrow()
        .source
        .capture(&old.binding)
        .unwrap();
    assert!(original.run_once());
    assert_eq!(old.observation().view(), View::Awaiting);
    assert!(
        !old.observer
            .0
            .borrow_mut()
            .receiver
            .deliver(pending.clone())
    );
    let replacement = LabSession::with_identity(original.identity());
    let restored = replacement.attach(Presentation::Studio);
    assert!(!old.same_session(&restored));
    assert!(!original.refresh(&restored));
    assert!(!restored.observer.0.borrow_mut().receiver.deliver(pending));
    assert!(original.refresh(&old));
    assert!(matches!(
        old.observation().view(),
        View::Observed(Observation {
            stop: StopRequest::Requested,
            terminal: Some(Terminal::ObservedStop),
            ..
        })
    ));
    assert!(old.observation().debugger().1.is_some());
    original
        .observation
        .borrow_mut()
        .source
        .retire(Retirement::Disconnected);
    assert_eq!(old.observation().view(), View::Disconnected);
    assert!(old.observation().debugger().1.is_none());
    assert_eq!(restored.observation().view(), View::Awaiting);
}

#[test]
fn dropped_attachment_hides_cloned_reader_without_retiring_live_source() {
    let mut session = LabSession::new();
    let studio = session.attach(Presentation::Studio);
    let pending = session.attach(Presentation::Floating);
    let pending_reader = pending.observation();
    assert!(session.run_once());
    assert!(session.refresh(&studio) && session.refresh(&pending));
    assert!(pending_reader.debugger().1.is_some());
    drop(pending);
    assert_eq!(pending_reader.view(), View::Detached);
    assert!(pending_reader.debugger().1.is_none());
    assert!(matches!(studio.observation().view(), View::Observed(_)));
    let replacement = session.attach(Presentation::Floating);
    assert_eq!(replacement.observation().view(), View::Awaiting);
    assert!(session.refresh(&replacement));
    assert!(matches!(
        replacement.observation().view(),
        View::Observed(_)
    ));
    assert_eq!(pending_reader.view(), View::Detached);
}

#[test]
fn exact_wave_m_synthetic_raw_pin_and_measured_leaf_are_not_normalized() {
    const PIN: [u8; 32] = [
        0x60, 0xbb, 0x34, 0x61, 0xb3, 0x99, 0xd0, 0x2f, 0x08, 0xcc, 0xda, 0xe2, 0xbe, 0x00, 0xec,
        0x41, 0xc5, 0xd3, 0x0c, 0xc8, 0x1b, 0xea, 0xe6, 0x27, 0x3c, 0xe7, 0x0d, 0x1a, 0x46, 0x69,
        0x2a, 0xed,
    ];
    let captured = include_bytes!("fixtures/wave_m_saved_synthetic.lwflow");
    let mut changed = captured.to_vec();
    changed.push(b'\n');
    assert!(LabSession::from_editor_witness(changed, PIN).is_none());

    let mut host = LabSession::from_editor_witness(captured.to_vec(), PIN).unwrap();
    let reader = host.attach(Presentation::Studio);
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    assert!(host.run_once());
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    assert!(host.refresh(&reader));
    let facts = reader.observation().evidence();
    assert!(matches!(
        facts.view,
        View::Observed(Observation {
            terminal: Some(Terminal::Completed),
            ..
        })
    ));
    assert!(facts.adapter_elapsed.is_some());
    reader.detach();
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    assert!(!host.run_once());
}

#[test]
fn wave_m_unready_after_loss_cannot_select_until_fresh_attestation() {
    let mut host = LabSession::new();
    assert!(host.run_once());
    let incumbent = host.attach(Presentation::Studio);
    let selected = host.attach(Presentation::Floating);
    assert!(selected.select_visible(&incumbent));
    let old = selected.observation();
    selected.lose_selected();

    let checks = std::cell::Cell::new(0);
    assert!(
        selected
            .recover_visible_studio(|| {
                checks.set(checks.get() + 1);
                false
            })
            .is_none()
    );
    assert_eq!(checks.get(), 1);
    assert_eq!(old.view(), View::Detached);

    let recovered = selected
        .recover_visible_studio(|| {
            checks.set(checks.get() + 1);
            true
        })
        .unwrap();
    assert_eq!(checks.get(), 2);
    assert_eq!(recovered.presentation(), Presentation::Studio);
    assert!(matches!(
        recovered.observation().view(),
        View::Observed(Observation {
            terminal: Some(Terminal::Completed),
            ..
        })
    ));
    assert_eq!(old.view(), View::Detached);
    assert!(!host.run_once());
}
