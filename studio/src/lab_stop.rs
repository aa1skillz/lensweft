//! Explicit synthetic test-host command port for an already mounted GPUI
//! Controller. A passive reader or frame cannot create or call this route.
use super::{Studio, live_presentation::Evidence};
use gpui::{App, Context, FocusHandle, Window, WindowId};
use lensweft_runtime::live_observation::{Observation, StopRequest, View};
use std::rc::Rc;

/// A fixture composes these separately from its existing trusted owner. The
/// closures must stay scoped to that exact selection; None is never inferred as
/// a live commandable run. Request is not acceptance or a terminal result.
pub(super) struct StopPort {
    pub(super) read: Rc<dyn Fn() -> View>,
    pub(super) can_request: Box<dyn Fn() -> bool>,
    pub(super) request: Box<dyn Fn() -> bool>,
    /// Retire the exact old ticket. The owner may return a fresh Studio port
    /// only after sampling the supplied mounted attestation at strict commit.
    pub(super) lost: LostStop,
}

impl StopPort {
    fn eligible(&self) -> bool {
        matches!(
            (self.read)(),
            View::Observed(Observation {
                stop: StopRequest::Unobserved | StopRequest::Requested,
                terminal: None,
                ..
            })
        ) && (self.can_request)()
    }
}

/// Optional, host-supplied readiness recovery after the old lease has been
/// retired. It may prepare and select a fresh same-owner Studio attachment;
/// it cannot request Stop or use the retired ticket.
#[allow(dead_code, reason = "constructed by the authorized isolated host")]
pub(super) enum RecoveryAttempt {
    Waiting,
    /// Only affirmative terminal or retirement facts from the same owner.
    Retired,
    Restored(StopPort),
}
pub(super) type LostStop = Box<dyn FnOnce(&dyn Fn() -> bool) -> Option<StopPort>>;
pub(super) type RecoverStop = Box<dyn Fn(&dyn Fn() -> bool) -> RecoveryAttempt>;
pub(super) type Resample = Box<dyn Fn(&dyn Fn() -> bool) -> bool>;

pub(super) struct PendingRestore {
    window: WindowId,
    mount: Mount,
    focus: FocusHandle,
    recover: RecoverStop,
    resample: Option<Resample>,
    failed: bool,
}

#[derive(Clone)]
pub(super) struct Mount(Rc<()>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Floating,
    Studio,
}

pub(super) struct MountedStop {
    window: WindowId,
    mount: Mount,
    surface: Surface,
    focus: Option<FocusHandle>,
    port: StopPort,
    recover: Option<RecoverStop>,
    resample: Option<Resample>,
}

impl Studio {
    /// Called only by the authorized offscreen test composition after it has
    /// selected its exact mounted presentation in Runtime. An existing route
    /// is never silently replaced. No native reachability guarantee.
    #[allow(
        dead_code,
        reason = "called by the separately installed exact synthetic GPUI probe"
    )]
    pub(super) fn install_mounted_lab_stop(
        &mut self,
        port: StopPort,
        cx: &mut Context<Self>,
    ) -> bool {
        self.install_floating_lab_stop(port, None, None, cx)
    }

    #[allow(dead_code, reason = "authorized external GPUI lab fixture only")]
    pub(super) fn install_mounted_lab_stop_with_recovery(
        &mut self,
        port: StopPort,
        recover: RecoverStop,
        studio: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.lab_floating_fallback_ready(studio, cx) {
            return false;
        }
        self.install_floating_lab_stop(port, Some(recover), None, cx)
    }

    #[allow(dead_code, reason = "authorized external GPUI lab fixture only")]
    pub(super) fn install_mounted_lab_stop_with_readiness(
        &mut self,
        port: StopPort,
        recover: RecoverStop,
        resample: Resample,
        studio: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.lab_floating_fallback_ready(studio, cx) {
            return false;
        }
        self.install_floating_lab_stop(port, Some(recover), Some(resample), cx)
    }

    /// A trusted composition checks this in its transfer attestation too,
    /// before turning the mounted Floating candidate into the selected route.
    pub(super) fn lab_floating_fallback_ready(&self, studio: &Window, cx: &App) -> bool {
        self.mounted_lab_stop.is_none()
            && self.pending_lab_stop.is_none()
            && self.lab_summary_mounted(studio)
            && self.floating_window_id(cx).is_some()
    }

    fn install_floating_lab_stop(
        &mut self,
        port: StopPort,
        recover: Option<RecoverStop>,
        resample: Option<Resample>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(window) = self.floating_window_id(cx) else {
            return false;
        };
        if self.mounted_lab_stop.is_some() || self.pending_lab_stop.is_some() {
            return false;
        }
        let read = Rc::clone(&port.read);
        if !self.set_floating_feed(Rc::new(move |_| Some(Evidence::WaveK(read()))), cx) {
            return false;
        }
        self.retired_lab_stop = false;
        self.mounted_lab_stop = Some(MountedStop {
            window,
            mount: Mount(Rc::new(())),
            surface: Surface::Floating,
            focus: None,
            port,
            recover,
            resample,
        });
        cx.notify();
        true
    }

    pub(super) fn lab_blocks_floating_close(&self, target: WindowId, _studio: &Window) -> bool {
        // A painted fallback alone is not an already-selected command route.
        // Refuse voluntary closure of the incumbent while it is active.
        // Actual window loss is handled separately by the recovery gate.
        self.mounted_lab_stop.as_ref().is_some_and(|route| {
            route.window == target
                && route.surface == Surface::Floating
                && matches!(
                    (route.port.read)(),
                    View::Awaiting | View::Observed(Observation { terminal: None, .. })
                )
        })
    }

    pub(super) fn lab_owner_overlay_active(&self) -> bool {
        self.mounted_lab_stop.is_some() || self.pending_lab_stop.is_some() || self.retired_lab_stop
    }

    pub(super) fn lab_summary_guarded(&self) -> bool {
        self.pending_lab_stop.is_some()
            || self.mounted_lab_stop.as_ref().is_some_and(|route| {
                matches!(
                    (route.port.read)(),
                    View::Awaiting | View::Observed(Observation { terminal: None, .. })
                )
            })
    }

    pub(super) fn lab_details_blocked(&self) -> bool {
        self.lab_summary_guarded()
            || self.retired_lab_stop
            || self.mounted_lab_stop.as_ref().is_some_and(|route| {
                route.surface == Surface::Studio
                    && !matches!((route.port.read)(), View::Observed(_))
            })
    }

    pub(super) fn studio_lab_recovery(&self, w: &Window) -> Option<(Mount, FocusHandle)> {
        let pending = self.pending_lab_stop.as_ref()?;
        // The Restore button must be painted on the *first* paint of a
        // reopened Summary. Paint is not authority: the separate gesture
        // checks the real mounted Summary before consulting the owner.
        (pending.window == w.window_handle().window_id() && self.lab_summary_visible(w))
            .then(|| (pending.mount.clone(), pending.focus.clone()))
    }

    pub(super) fn lab_recovery_status(&self) -> Option<bool> {
        self.pending_lab_stop.as_ref().map(|p| p.failed)
    }

    fn retain_lab_recovery(
        &mut self,
        recover: Option<RecoverStop>,
        resample: Option<Resample>,
        studio: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(recover) = recover {
            self.pending_lab_stop = Some(PendingRestore {
                window: studio.window_handle().window_id(),
                mount: Mount(Rc::new(())),
                focus: cx.focus_handle().tab_stop(true),
                recover,
                resample,
                failed: false,
            });
            self.restore_live_summary(cx);
        }
    }

    fn install_studio_lab_stop(
        &mut self,
        port: StopPort,
        recover: Option<RecoverStop>,
        resample: Option<Resample>,
        studio: &Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let focus = cx.focus_handle().tab_stop(true);
        self.mounted_lab_stop = Some(MountedStop {
            window: studio.window_handle().window_id(),
            mount: Mount(Rc::new(())),
            surface: Surface::Studio,
            focus: Some(focus.clone()),
            port,
            recover,
            resample,
        });
        cx.notify();
        focus
    }

    pub(super) fn restore_studio_lab_stop(
        &mut self,
        studio: &mut Window,
        mount: &Mount,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mounted_lab_stop.is_some() || !self.lab_summary_mounted(studio) {
            return false;
        }
        let Some(pending) = self.pending_lab_stop.as_ref() else {
            return false;
        };
        if pending.window != studio.window_handle().window_id()
            || !Rc::ptr_eq(&pending.mount.0, &mount.0)
        {
            return false;
        }
        let mounted = || self.lab_summary_mounted(studio);
        let port = match (pending.recover)(&mounted) {
            RecoveryAttempt::Restored(port)
                if mounted() && matches!((port.read)(), View::Observed(_)) =>
            {
                Some(port)
            }
            RecoveryAttempt::Restored(port) => {
                let _ = (port.lost)(&|| false);
                None
            }
            RecoveryAttempt::Waiting => None,
            RecoveryAttempt::Retired => {
                let pending = self.pending_lab_stop.take().expect("same pending restore");
                self.retired_lab_stop = true;
                if pending.focus.is_focused(studio)
                    && let Some(focus) = self.live_summary_recovery_focus()
                {
                    studio.focus(&focus, cx);
                }
                cx.notify();
                return false;
            }
        };
        let Some(port) = port else {
            self.pending_lab_stop
                .as_mut()
                .expect("same pending restore")
                .failed = true;
            cx.notify();
            return false;
        };
        let pending = self.pending_lab_stop.take().expect("same pending restore");
        let was_focused = pending.focus.is_focused(studio);
        let focus =
            self.install_studio_lab_stop(port, Some(pending.recover), pending.resample, studio, cx);
        if was_focused {
            let target = self
                .studio_lab_stop(studio)
                .map(|_| focus)
                .or_else(|| self.live_summary_recovery_focus());
            if let Some(target) = target {
                studio.focus(&target, cx);
            }
        }
        true
    }

    pub(super) fn lose_hidden_studio_lab_stop(&mut self, studio: &Window, cx: &mut Context<Self>) {
        let Some(old) = self.take_lab_stop(studio.window_handle().window_id(), Surface::Studio)
        else {
            return;
        };
        // Invoke only the exact loss callback; do not try to replace a hidden
        // surface, accept its old request, or start another run.
        if let Some(returned) = (old.port.lost)(&|| false) {
            let _ = (returned.lost)(&|| false);
        }
        self.retain_lab_recovery(old.recover, old.resample, studio, cx);
        cx.notify();
    }

    fn resample_mount(&self, id: WindowId, surface: Surface) -> Option<&MountedStop> {
        self.mounted_lab_stop.as_ref().filter(|route| {
            route.window == id
                && route.surface == surface
                && route.resample.is_some()
                && (route.port.read)() == View::Awaiting
        })
    }

    pub(super) fn floating_lab_refresh(&self, id: WindowId) -> Option<Mount> {
        self.resample_mount(id, Surface::Floating)
            .map(|route| route.mount.clone())
    }

    pub(super) fn studio_lab_refresh(&self, studio: &Window) -> Option<(Mount, FocusHandle)> {
        if !self.lab_summary_mounted(studio) {
            return None;
        }
        let route = self.resample_mount(studio.window_handle().window_id(), Surface::Studio)?;
        Some((route.mount.clone(), route.focus.clone()?))
    }

    pub(super) fn refresh_floating_lab_observation(
        &self,
        id: WindowId,
        mount: &Mount,
        mounted: &dyn Fn() -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let refreshed = self.refresh_current_lab_observation(id, Surface::Floating, mount, mounted);
        cx.notify();
        refreshed
    }

    pub(super) fn refresh_studio_lab_observation(
        &self,
        studio: &Window,
        mount: &Mount,
        cx: &mut Context<Self>,
    ) -> bool {
        let mounted = || self.lab_summary_mounted(studio);
        let refreshed = self.refresh_current_lab_observation(
            studio.window_handle().window_id(),
            Surface::Studio,
            mount,
            &mounted,
        );
        cx.notify();
        refreshed
    }

    fn refresh_current_lab_observation(
        &self,
        id: WindowId,
        surface: Surface,
        mount: &Mount,
        mounted: &dyn Fn() -> bool,
    ) -> bool {
        let Some(route) = self.resample_mount(id, surface) else {
            return false;
        };
        if !Rc::ptr_eq(&route.mount.0, &mount.0) || !mounted() {
            return false;
        }
        // Only fresh current evidence from the same owner is requested.
        (route.resample.as_ref().expect("resample mount verified"))(mounted)
    }

    pub(super) fn enabled_lab_stop(&self, window: WindowId) -> Option<Mount> {
        let route = self.mounted_lab_stop.as_ref()?;
        (route.surface == Surface::Floating && route.window == window && route.port.eligible())
            .then(|| route.mount.clone())
    }

    pub(super) fn studio_lab_view(&self, w: &Window) -> Option<View> {
        let route = self.mounted_lab_stop.as_ref()?;
        (route.surface == Surface::Studio && route.window == w.window_handle().window_id())
            .then(|| (route.port.read)())
    }

    pub(super) fn studio_lab_stop(&self, w: &Window) -> Option<(Mount, FocusHandle)> {
        let route = self.mounted_lab_stop.as_ref()?;
        if route.surface != Surface::Studio
            || route.window != w.window_handle().window_id()
            || !self.lab_summary_mounted(w)
            || !route.port.eligible()
        {
            return None;
        }
        Some((route.mount.clone(), route.focus.clone()?))
    }

    pub(super) fn request_studio_lab_stop(
        &mut self,
        w: &Window,
        mount: &Mount,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.lab_summary_mounted(w) {
            return false;
        }
        self.request_lab_stop(w.window_handle().window_id(), Surface::Studio, mount, cx)
    }

    /// Apply the revalidated user gesture, not a cached render decision.
    pub(super) fn request_mounted_lab_stop(
        &mut self,
        window: WindowId,
        mount: &Mount,
        cx: &mut Context<Self>,
    ) -> bool {
        self.request_lab_stop(window, Surface::Floating, mount, cx)
    }

    fn request_lab_stop(
        &mut self,
        window: WindowId,
        surface: Surface,
        mount: &Mount,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(route) = self.mounted_lab_stop.as_ref() else {
            return false;
        };
        if route.window != window
            || route.surface != surface
            || !Rc::ptr_eq(&route.mount.0, &mount.0)
            || !route.port.eligible()
        {
            return false;
        }
        // The trusted owner rechecks its exact receipt and deadline again.
        // No outcome is synthesized from the return value.
        let requested = (route.port.request)();
        cx.notify();
        requested
    }

    fn take_lab_stop(&mut self, window: WindowId, surface: Surface) -> Option<MountedStop> {
        self.mounted_lab_stop
            .as_ref()
            .is_some_and(|route| route.window == window && route.surface == surface)
            .then(|| self.mounted_lab_stop.take())
            .flatten()
    }

    pub(super) fn lost_floating_lab_stop(
        &mut self,
        lost: WindowId,
        studio: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(old) = self.take_lab_stop(lost, Surface::Floating) else {
            return;
        };
        let mounted = || self.lab_summary_mounted(studio);
        let Some(port) = (old.port.lost)(&mounted) else {
            self.retain_lab_recovery(old.recover, old.resample, studio, cx);
            cx.notify();
            return;
        };
        if !mounted() || !matches!((port.read)(), View::Observed(_)) {
            // Do not expose a just-retired recovery port even if the owner
            // observed readiness at its earlier commit boundary.
            let _ = (port.lost)(&|| false);
            self.retain_lab_recovery(old.recover, old.resample, studio, cx);
            cx.notify();
            return;
        }
        self.install_studio_lab_stop(port, old.recover, old.resample, studio, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_runtime::live_observation::{Effect, Terminal};
    use std::cell::Cell;

    #[test]
    fn passive_state_is_not_sufficient_for_a_stop_request() {
        let current = Rc::new(Cell::new(View::Awaiting));
        let permission = Rc::new(Cell::new(false));
        let port = StopPort {
            read: {
                let value = current.clone();
                Rc::new(move || value.get())
            },
            can_request: {
                let value = permission.clone();
                Box::new(move || value.get())
            },
            request: Box::new(|| panic!("an observation may not request Stop")),
            lost: Box::new(|_| panic!("an observation may not retire a surface")),
        };
        let live = Observation {
            stop: StopRequest::Unobserved,
            terminal: None,
            effect: Effect::Unreported,
        };
        current.set(View::Observed(live));
        assert!(!port.eligible());
        permission.set(true);
        for view in [
            View::Awaiting,
            View::Detached,
            View::Disconnected,
            View::Revoked,
            View::Expired,
            View::Observed(Observation {
                stop: StopRequest::Accepted,
                ..live
            }),
            View::Observed(Observation {
                terminal: Some(Terminal::Completed),
                ..live
            }),
        ] {
            current.set(view);
            assert!(!port.eligible());
        }
        current.set(View::Observed(Observation {
            stop: StopRequest::Requested,
            ..live
        }));
        permission.set(false);
        assert!(!port.eligible()); // duplicate or stale ticket refused by owner
        permission.set(true);
        assert!(port.eligible()); // owner can authorize a new exact ticket
        current.set(View::Observed(live));
        assert!(port.eligible()); // only availability, never acceptance
    }
    #[gpui::test]
    fn mounted_preview_loses_only_its_exact_lab_port_and_never_infers_a_request(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::{bind_keys, floating_window};
        use gpui::{Modifiers, VisualTestContext, px, size};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let losses = Rc::new(Cell::new(0));
        let live = Rc::new(Cell::new(View::Awaiting));
        let allow = Rc::new(Cell::new(false));
        let captured = Rc::new(Cell::new(0));
        let port = || StopPort {
            read: {
                let live = live.clone();
                Rc::new(move || live.get())
            },
            can_request: {
                let allow = allow.clone();
                Box::new(move || allow.get())
            },
            request: {
                let count = captured.clone();
                Box::new(move || {
                    count.set(count.get() + 1);
                    false
                })
            },
            lost: {
                let count = losses.clone();
                Box::new(move |_| {
                    count.set(count.get() + 1);
                    None
                })
            },
        };
        cx.update(|_, c| {
            studio.update(c, |s, c| {
                // A detached or failed native mount cannot receive authority.
                assert!(!s.install_mounted_lab_stop(port(), c));
            })
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();
        let controller = cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(s.floating_window_ready(c) && w.is_visible());
                assert!(s.install_mounted_lab_stop(port(), c));
                let floating_window::Slot::Open(controller) = s.floating_window else {
                    panic!("expected the mounted controller")
                };
                controller
            })
        });
        let mut controller_cx = VisualTestContext::from_window(controller.into(), &cx.cx);
        controller_cx.run_until_parked();
        let stop = controller_cx
            .debug_bounds("floating-stop")
            .unwrap()
            .center();
        controller_cx.simulate_click(stop, Modifiers::default());
        assert_eq!(captured.get(), 0);

        let live_view = View::Observed(Observation {
            stop: StopRequest::Unobserved,
            terminal: None,
            effect: Effect::Unreported,
        });
        live.set(live_view);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                assert!(s.enabled_lab_stop(controller.window_id()).is_none());
                allow.set(true); // Test cannot manufacture an actual request result.
                let first = s.enabled_lab_stop(controller.window_id()).unwrap();
                let wrong = w.window_handle().window_id();
                assert!(!s.request_mounted_lab_stop(wrong, &first, c));
                s.lost_floating_lab_stop(controller.window_id(), w, c);
                assert!(s.install_mounted_lab_stop(port(), c));
                assert!(!s.request_mounted_lab_stop(controller.window_id(), &first, c));
                live.set(View::Expired);
                c.notify();
            })
        });
        controller_cx.run_until_parked();
        controller_cx.simulate_click(stop, Modifiers::default());
        assert_eq!(captured.get(), 0);
        assert_eq!(losses.get(), 1);
        cx.update(|w, c| {
            assert!(w.is_visible());
            controller.update(c, |_, w, _| w.remove_window()).unwrap();
        });
        cx.run_until_parked();
        assert_eq!(losses.get(), 2);
        assert_eq!(captured.get(), 0);
        assert!(cx.update(|w, c| {
            w.is_visible()
                && studio
                    .read(c)
                    .enabled_lab_stop(controller.window_id())
                    .is_none()
        }));
    }
}
