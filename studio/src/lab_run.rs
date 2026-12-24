//! Test-only UI admission and ready-before-replace presentation rendezvous.
//! Source and actual execution remain in the isolated trusted fixture host.
use super::run_presentation::RunPresentation;
use crate::wave_k_presentation::LabAttachment;
use lensweft_runtime::live_observation::{Presentation, View};
use std::rc::Rc;

pub(super) type Launch = Box<dyn FnOnce() -> Option<LabAttachment>>;

#[derive(Clone)]
pub(super) struct Ticket(Rc<()>);

pub(super) struct Run {
    active: LabAttachment,
    pending: Option<(Ticket, LabAttachment)>,
    selected_window: Option<gpui::WindowId>,
    recovering: bool,
    pub(super) requested: RunPresentation,
}

fn attached(attachment: &LabAttachment) -> bool {
    matches!(
        attachment.observation().view(),
        View::Awaiting | View::Observed(_)
    )
}

impl Run {
    pub(super) fn new(active: LabAttachment, requested: RunPresentation) -> Option<Self> {
        (active.presentation() == Presentation::Studio && attached(&active)).then_some(Self {
            active,
            pending: None,
            selected_window: None,
            recovering: false,
            requested,
        })
    }

    pub(super) fn active(&self) -> &LabAttachment {
        &self.active
    }

    pub(super) fn begin(&mut self, replacement: LabAttachment) -> Option<Ticket> {
        if self.recovering
            || !self.active.same_session(&replacement)
            || self.active.presentation() == replacement.presentation()
            || !attached(&replacement)
        {
            return None;
        }
        let ticket = Ticket(Rc::new(()));
        if let Some((_, previous)) = self.pending.replace((ticket.clone(), replacement)) {
            previous.detach();
        }
        Some(ticket)
    }

    /// Called only after the matching replacement actually mounts and offers
    /// a reachable view. Awaiting is an attached read-only view, not Running.
    /// This does not hide a window or authorize a control such as Stop.
    pub(super) fn finish(&mut self, ticket: &Ticket, mounted: bool) -> bool {
        if !self
            .pending
            .as_ref()
            .is_some_and(|(expected, _)| Rc::ptr_eq(&expected.0, &ticket.0))
        {
            return false;
        }
        let (_, next) = self.pending.take().expect("matching pending surface");
        if !mounted || !attached(&next) {
            next.detach();
            return false;
        }
        let old = std::mem::replace(&mut self.active, next);
        old.detach();
        true
    }

    fn window_lost(&mut self, window: gpui::WindowId) {
        if self.selected_window != Some(window) {
            // An unselected Controller can fail without touching Studio.
            if self
                .pending
                .as_ref()
                .is_some_and(|(_, next)| next.presentation() == Presentation::Floating)
            {
                self.pending.take();
            }
            return;
        }
        self.selected_window = None;
        self.active.lose_selected();
        self.pending.take();
        self.recovering = true;
    }

    fn recover_visible(
        &mut self,
        attest_ready: impl FnOnce() -> bool,
    ) -> Option<crate::wave_k_presentation::LabObservation> {
        if !self.recovering {
            return None;
        }
        let restored = self.active.recover_visible_studio(attest_ready)?;
        let observer = restored.observation();
        self.active = restored;
        self.recovering = false;
        Some(observer)
    }
}

impl super::Studio {
    /// Keep the incumbent receiver while the second GPUI window mounts. This
    /// wiring is available only to the explicit lab harness, never to F5,
    /// Queue, or the default Floating Controller preview.
    pub(super) fn finish_lab_presentation(
        &mut self,
        ticket: &Ticket,
        window: &gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        use super::live_presentation::Evidence;
        let Some((pending, next)) = self.lab_run.as_ref().and_then(|run| run.pending.as_ref())
        else {
            return false;
        };
        if !Rc::ptr_eq(&pending.0, &ticket.0) {
            return false;
        }
        let presentation = next.presentation();
        let observer = next.observation();
        let selected_window = (presentation == Presentation::Floating)
            .then(|| self.floating_window_id(cx))
            .flatten();
        let mounted = attached(next)
            && match presentation {
                Presentation::Studio => window.is_visible() && self.live_presentation.is_some(),
                Presentation::Floating => selected_window.is_some(),
                // No real tray/restore capability has been admitted.
                Presentation::Tray => false,
            };
        let ready = mounted
            && match presentation {
                Presentation::Studio => {
                    let run = self.lab_run.as_ref().expect("trusted pending run");
                    next.select_visible(run.active())
                }
                Presentation::Floating => {
                    next.defer_display();
                    let feed = observer.clone();
                    let installed = self.set_floating_feed(
                        Rc::new(move |_| Some(Evidence::WaveK(feed.view()))),
                        cx,
                    );
                    installed
                        && self
                            .lab_run
                            .as_ref()
                            .and_then(|run| {
                                run.pending
                                    .as_ref()
                                    .map(|(_, next)| next.select_visible(run.active()))
                            })
                            .unwrap_or(false)
                }
                Presentation::Tray => false,
            };
        let finished = self.lab_run.as_mut().is_some_and(|run| {
            if run.finish(ticket, ready) {
                run.selected_window = selected_window;
                true
            } else {
                false
            }
        });
        if finished && presentation == Presentation::Studio {
            self.set_wave_k_observation(Some(observer), cx);
        }
        cx.notify();
        finished
    }

    pub(super) fn lost_lab_controller(
        &mut self,
        lost: gpui::WindowId,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(run) = &mut self.lab_run {
            run.window_lost(lost);
            if run.recovering {
                // Clear the old view before recovery. Neither a closed nor an
                // unavailable surface conveys any Stop result or permission.
                self.set_wave_k_observation(None, cx);
                self.recover_lab_in_studio(window, cx);
            }
        }
    }

    pub(super) fn recover_lab_in_studio(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if !window.is_visible() || !self.lab_run.as_ref().is_some_and(|run| run.recovering) {
            return;
        }
        if let Some(focus) = self.lab_recovery_focus() {
            if focus.is_rendered(window) {
                self.recover_mounted_lab_studio(window, cx);
            } else {
                // The remount can be requested before GPUI has painted its
                // dispatch tree. Check again after the paint, not as a retry
                // for a missing receipt, and never give the window focus.
                cx.on_next_frame(window, |_, w, c| {
                    c.on_next_frame(w, |s, w, c| s.recover_mounted_lab_studio(w, c))
                });
            }
        }
    }

    fn lab_recovery_focus(&self) -> Option<gpui::FocusHandle> {
        self.live_summary_recovery_focus()
            .or_else(|| self.live_operation_recovery_focus())
    }

    fn recover_mounted_lab_studio(&mut self, window: &gpui::Window, cx: &mut gpui::Context<Self>) {
        let Some(focus) = self.lab_recovery_focus() else {
            return;
        };
        if let Some(observer) = self.lab_run.as_mut().and_then(|run| {
            run.recover_visible(|| window.is_visible() && focus.is_rendered(window))
        }) {
            self.restore_live_summary(cx);
            self.set_wave_k_observation(Some(observer), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{Locale, Msg},
        studio::{Studio, bind_keys, run_presentation::PresentationPreference},
        wave_k_presentation::LabSession,
    };
    use gpui::{TestAppContext, px, size};
    use lensweft_runtime::live_observation::{Observation, Terminal};
    use std::cell::{Cell, RefCell};

    #[gpui::test]
    fn lab_run_choice_cancel_refusal_and_one_real_attempt(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_accessibility_activation();
        let calls = Rc::new(Cell::new(0));
        let host = Rc::new(RefCell::new(LabSession::new()));
        let mut cancelled_bytes = None;

        for (en, accepted, keys) in [
            (true, false, "space tab tab space escape"),
            (false, false, "space tab tab space tab tab enter"),
            // The repeated Enter may open the restored View menu.
            // Escape closes that menu; it must never relaunch the lab.
            (
                false,
                true,
                "space tab tab space tab tab enter enter escape",
            ),
        ] {
            cx.update(|w, c| {
                studio.update(c, |s, c| {
                    let calls = calls.clone();
                    let host = host.clone();
                    s.locale = if en { Locale::En } else { Locale::Vi };
                    w.focus(&s.file_trigger, c);
                    s.open_lab_run(
                        Box::new(move || {
                            calls.set(calls.get() + 1);
                            if !accepted {
                                return None;
                            }
                            let mut host = host.borrow_mut();
                            assert!(host.run_once());
                            let ready = host.attach(Presentation::Studio);
                            assert_eq!(ready.observation().view(), View::Awaiting);
                            assert!(host.refresh(&ready));
                            Some(ready)
                        }),
                        w,
                        c,
                    );
                })
            });
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.as_ref().unwrap().controls[0].is_focused(w));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["label"] == s.locale.label(Msg::RunPresentationLabTitle)
                }));
            });
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
                assert_eq!(s.lab_run.is_some(), accepted);
                let now = s.document.editable().unwrap().workflow_bytes();
                assert_eq!(cancelled_bytes.get_or_insert_with(|| now.clone()), &now);
                assert_eq!(
                    s.run_presentation_preference(),
                    if accepted {
                        PresentationPreference::Hidden
                    } else {
                        PresentationPreference::Ask
                    }
                );
                assert!(s.test_panel.is_none());
                if accepted {
                    let run = s.lab_run.as_ref().unwrap();
                    assert_eq!(run.requested, RunPresentation::Hidden);
                    assert_eq!(run.active().presentation(), Presentation::Studio);
                    assert!(matches!(
                        run.active().observation().view(),
                        View::Observed(Observation {
                            terminal: Some(Terminal::Completed),
                            ..
                        })
                    ));
                } else if !en {
                    assert_eq!(
                        s.status_text().as_ref(),
                        s.locale.label(Msg::RunPresentationLabRefused)
                    );
                }
            });
        }
        assert_eq!(
            calls.get(),
            2,
            "Escape and repeated confirmation must not reach host"
        );
        assert!(
            !host.borrow_mut().run_once(),
            "retain original execution owner"
        );
    }

    #[gpui::test]
    fn mounted_floating_without_receipt_preserves_the_original_awaiting_surface(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        let host = Rc::new(RefCell::new(LabSession::new()));
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let host = host.clone();
                s.open_lab_run(
                    Box::new(move || Some(host.borrow().attach(Presentation::Studio))),
                    w,
                    c,
                );
            })
        });
        cx.simulate_keystrokes("space tab tab tab tab enter");
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(w.is_visible() && s.floating_window_ready(c));
                let replacement = host.borrow().attach(Presentation::Floating);
                let rejected = replacement.observation();
                let run = s.lab_run.as_mut().unwrap();
                let incumbent = run.active().observation();
                let ticket = run.begin(replacement).unwrap();
                assert!(!s.finish_lab_presentation(&ticket, w, c));
                assert_eq!(incumbent.view(), View::Awaiting);
                assert_eq!(rejected.view(), View::Detached);
                assert_eq!(
                    s.lab_run.as_ref().unwrap().active().presentation(),
                    Presentation::Studio
                );
            })
        });
        assert!(cx.debug_bounds("execution-summary").is_some());
        // Neither the chooser nor the failed selection executed the absent receipt.
        assert!(host.borrow_mut().run_once());
    }

    #[gpui::test]
    fn lab_run_real_floating_mount_retains_studio_until_ready(cx: &mut TestAppContext) {
        use gpui::{Modifiers, VisualTestContext};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let owner = cx.update(|w, _| w.window_handle());
        let host = Rc::new(RefCell::new(LabSession::new()));
        let identity = host.borrow().identity();
        let deadline = host.borrow().original_expiry();
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let host = host.clone();
                s.open_lab_run(
                    Box::new(move || {
                        let mut host = host.borrow_mut();
                        assert!(host.run_once());
                        Some(host.attach(Presentation::Studio))
                    }),
                    w,
                    c,
                );
            })
        });
        cx.simulate_keystrokes("space tab tab tab tab enter");
        cx.run_until_parked();
        let initial = studio.read_with(cx, |s, _| {
            s.lab_run.as_ref().unwrap().active().observation()
        });
        assert_eq!(initial.view(), View::Awaiting);

        // No mounted replacement: installing the real Floating binding
        // fails, and the initial receiver stays attached and reachable.
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let unattached = host.borrow().attach(Presentation::Floating);
                let observation = unattached.observation();
                let rejected = s.lab_run.as_mut().unwrap().begin(unattached).unwrap();
                assert!(!s.floating_window_ready(c));
                assert!(!s.finish_lab_presentation(&rejected, w, c));
                assert_eq!(observation.view(), View::Detached);
                assert_eq!(initial.view(), View::Awaiting);
                assert!(w.is_visible());
            })
        });

        let (pending, floating) = cx.update(|w, c| {
            studio.update(c, |s, _| {
                let next = host.borrow().attach(Presentation::Floating);
                let observation = next.observation();
                let ticket = s.lab_run.as_mut().unwrap().begin(next).unwrap();
                assert!(w.is_visible());
                assert_eq!(observation.view(), View::Awaiting);
                (ticket, observation)
            })
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();

        let secondary = cx.update(|w, c| {
            assert!(w.is_visible());
            assert_eq!(initial.view(), View::Awaiting);
            assert!(studio.read(c).floating_window_ready(c));
            assert_eq!(c.windows().len(), 2);
            c.windows().into_iter().find(|h| *h != owner).unwrap()
        });
        let mut floating_cx = VisualTestContext::from_window(secondary, &cx.cx);
        floating_cx.run_until_parked();
        let show = floating_cx.debug_bounds("floating-show-studio").unwrap();
        assert!(floating_cx.update(|w, _| w.is_visible()));

        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(w.is_visible());
                let run = s.lab_run.as_mut().unwrap();
                assert!(host.borrow().refresh(run.active()));
                assert!(host.borrow().refresh(&run.pending.as_ref().unwrap().1));
                assert_eq!(initial.view(), floating.view());
                assert!(matches!(
                    floating.view(),
                    View::Observed(Observation {
                        terminal: Some(Terminal::Completed),
                        ..
                    })
                ));
                assert!(s.finish_lab_presentation(&pending, w, c));
                assert!(
                    !s.finish_lab_presentation(&pending, w, c),
                    "stale readiness callback"
                );
                assert_eq!(initial.view(), View::Detached);
                assert_eq!(
                    s.lab_run.as_ref().unwrap().active().presentation(),
                    Presentation::Floating
                );
            })
        });
        cx.run_until_parked();

        // Deliberate Show Studio is a real GPUI control, not an executor
        // callback. Keep the controller attached until Studio is ready too.
        floating_cx.simulate_click(show.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("execution-summary").is_some());
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let next = host.borrow().attach(Presentation::Studio);
                assert!(host.borrow().refresh(&next));
                let run = s.lab_run.as_mut().unwrap();
                let restore = run.begin(next).unwrap();
                assert!(w.is_visible());
                assert!(matches!(floating.view(), View::Observed(_)));
                assert!(s.finish_lab_presentation(&restore, w, c));
            })
        });
        assert_eq!(floating.view(), View::Detached);
        assert!(host.borrow().identity() == identity);
        assert_eq!(host.borrow().original_expiry(), deadline);
        assert!(!host.borrow_mut().run_once());
    }

    #[gpui::test]
    fn selected_controller_close_recovers_fresh_studio_receipt_without_restarting(
        cx: &mut TestAppContext,
    ) {
        use gpui::VisualTestContext;
        use sha2::{Digest, Sha256};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let original = cx.update(|w, _| w.window_handle());
        let bytes = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");
        let expected = Sha256::digest(bytes).into();
        assert!(LabSession::from_editor_witness(bytes.to_vec(), [0; 32]).is_none());
        assert!(LabSession::from_editor_witness(b"invalid".to_vec(), expected).is_none());
        let host = Rc::new(RefCell::new(
            LabSession::from_editor_witness(bytes.to_vec(), expected).unwrap(),
        ));
        let identity = host.borrow().identity();
        let deadline = host.borrow().original_expiry();
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let host = host.clone();
                s.open_lab_run(
                    Box::new(move || {
                        assert!(host.borrow_mut().run_once());
                        Some(host.borrow().attach(Presentation::Studio))
                    }),
                    w,
                    c,
                );
            })
        });
        cx.simulate_keystrokes("space tab tab tab tab enter");
        let incumbent = studio.read_with(cx, |s, _| {
            s.lab_run.as_ref().unwrap().active().observation()
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();
        let controller = cx.update(|w, c| {
            assert!(w.is_visible());
            c.windows().into_iter().find(|id| *id != original).unwrap()
        });
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                // The observing view must already be painted when the
                // replacement is selected, not merely allocated.
                assert!(host.borrow().refresh(s.lab_run.as_ref().unwrap().active()));
                s.open_live_operation_detail(w, c);
            })
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("debugger-review").is_some());
        let (floating, superseded, stale) = cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(
                    s.live_operation_recovery_focus()
                        .is_some_and(|focus| focus.is_rendered(w))
                        && s.live_presentation.is_none()
                );
                let next = host.borrow().attach(Presentation::Floating);
                let floating = next.observation();
                let ready = s.lab_run.as_mut().unwrap().begin(next).unwrap();
                assert!(s.finish_lab_presentation(&ready, w, c));
                let next = host.borrow().attach(Presentation::Studio);
                assert!(host.borrow().refresh(&next));
                let superseded = next.observation();
                let stale = s.lab_run.as_mut().unwrap().begin(next).unwrap();
                (floating, superseded, stale)
            })
        });
        assert_eq!(incumbent.view(), View::Detached);
        assert!(matches!(
            floating.view(),
            View::Observed(Observation {
                terminal: Some(Terminal::Completed),
                ..
            })
        ));
        assert!(matches!(superseded.view(), View::Observed(_)));
        let mut floating_cx = VisualTestContext::from_window(controller, &cx.cx);
        floating_cx.update(|w, _| w.remove_window());
        cx.run_until_parked();

        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(w.is_visible());
                assert!(!s.floating_window_ready(c));
                assert_eq!(c.windows().len(), 1);
                assert!(!s.finish_lab_presentation(&stale, w, c));
                let recovered = s.lab_run.as_ref().unwrap().active();
                assert_eq!(recovered.presentation(), Presentation::Studio);
                assert!(matches!(
                    recovered.observation().view(),
                    View::Observed(Observation {
                        terminal: Some(Terminal::Completed),
                        ..
                    })
                ));
            })
        });
        assert!(cx.debug_bounds("debugger-review").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("execution-summary").is_some());
        for old in [incumbent, floating, superseded] {
            assert_eq!(old.view(), View::Detached);
        }
        assert!(host.borrow().identity() == identity);
        assert_eq!(host.borrow().original_expiry(), deadline);
        assert!(!host.borrow_mut().run_once());
    }

    #[test]
    fn selected_controller_loss_never_resumes_an_unavailable_source() {
        let mut host = LabSession::new();
        assert!(host.run_once());
        let active = host.attach(Presentation::Studio);
        assert!(host.refresh(&active));
        let mut run = Run::new(active, RunPresentation::Hidden).unwrap();
        let next = host.attach(Presentation::Floating);
        assert!(next.select_visible(run.active()));
        let read = next.observation();
        let ticket = run.begin(next).unwrap();
        assert!(run.finish(&ticket, true));
        drop(host);
        run.active.lose_selected();
        run.recovering = true;
        assert!(run.recover_visible(|| true).is_none());
        assert_eq!(read.view(), View::Detached);
    }

    #[test]
    fn lab_run_switch_rejects_stale_failure_and_foreign_without_losing_studio() {
        let mut host = LabSession::new();
        let before = host.identity();
        let deadline = host.original_expiry();
        let first = host.attach(Presentation::Studio);
        let first_view = first.observation();
        let mut ui = Run::new(first, RunPresentation::Hidden).unwrap();

        let other = LabSession::new();
        assert!(ui.begin(other.attach(Presentation::Floating)).is_none());
        let floating = host.attach(Presentation::Floating);
        let floating_view = floating.observation();
        let failed = ui.begin(floating).unwrap();
        assert_eq!(first_view.view(), View::Awaiting);
        assert_eq!(floating_view.view(), View::Awaiting);
        assert!(!ui.finish(&failed, false));
        assert_eq!(floating_view.view(), View::Detached);
        assert_eq!(ui.active().presentation(), Presentation::Studio);
        assert_eq!(first_view.view(), View::Awaiting);

        let stale = ui.begin(host.attach(Presentation::Floating)).unwrap();
        let tray = host.attach(Presentation::Tray);
        let tray_view = tray.observation();
        let ready = ui.begin(tray).unwrap();
        assert!(!ui.finish(&stale, true));
        assert_eq!(first_view.view(), View::Awaiting);
        assert_eq!(ui.active().presentation(), Presentation::Studio);

        // The leaf really completed while a replacement was pending. Neither
        // switching nor rerendering invokes it. Both live attachments can
        // observe the same authoritative result before the old one detaches.
        assert!(host.run_once());
        assert!(host.refresh(ui.active()));
        assert!(host.refresh(&ui.pending.as_ref().unwrap().1));
        assert_eq!(first_view.view(), tray_view.view());
        assert!(matches!(
            tray_view.view(),
            View::Observed(Observation {
                terminal: Some(Terminal::Completed),
                ..
            })
        ));
        assert!(ui.finish(&ready, true));
        assert_eq!(first_view.view(), View::Detached);
        assert_eq!(ui.active().presentation(), Presentation::Tray);
        assert!(!ui.finish(&ready, true));
        assert!(host.identity() == before);
        assert_eq!(host.original_expiry(), deadline);
        assert!(!host.run_once());

        let studio = host.attach(Presentation::Studio);
        assert!(host.refresh(&studio));
        let restore = ui.begin(studio).unwrap();
        assert!(ui.finish(&restore, true));
        assert_eq!(tray_view.view(), View::Detached);
        assert_eq!(ui.active().presentation(), Presentation::Studio);
    }
}
