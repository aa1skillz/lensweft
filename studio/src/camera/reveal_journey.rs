//! One optional round trip after explicit Camera Reveal. Draft selection
//! and the live scroll handle remain the only document and viewport owners.
use super::*;

struct Anchor {
    pin: DraftPin,
    node: Id,
    pose: CameraPose,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    visit: Rc<()>,
}

pub(in crate::studio) struct ViewSwitch {
    anchor: Rc<Anchor>,
    to: View,
}

pub(super) enum Journey {
    Revealed(ViewSwitch),
    Pending(ViewSwitch),
    InSteps(ViewSwitch),
}

impl Anchor {
    fn is_current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
            && studio
                .document
                .editable()
                .and_then(|doc| doc.selected.as_ref())
                == Some(&self.node)
    }
}

impl Studio {
    pub(super) fn remember_revealed_camera(
        &mut self,
        paint: &FitSelectionPaint,
        viewport: Bounds<Pixels>,
    ) {
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let visit = self.navigation.fit_visit.clone();
        self.navigation.reveal_journey = Some(Journey::Revealed(ViewSwitch {
            anchor: Rc::new(Anchor {
                pin,
                node: paint.node.clone(),
                pose: self.camera_pose(),
                viewport,
                extent: self.navigation.extent.get(),
                visit,
            }),
            to: View::Steps,
        }));
    }

    pub(super) fn reveal_transfer_available(&self, w: &Window, cx: &App) -> bool {
        w.is_window_active()
            && !self.blocked(cx)
            && self.workbench.drawer.is_none()
            && self.workbench.drag.is_none()
            && self.navigation.pan.is_none()
            && self.navigation.pinch.is_none()
            && !self.navigation.space
            && self.reorder.is_none()
            && !cx.has_active_drag()
            && self.debugger.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
    }

    pub(in crate::studio) fn cancel_navigation_for_viewport(
        &mut self,
        dimensions_changed: bool,
        w: &Window,
        cx: &App,
    ) {
        // Only a fully parked Steps visit can survive a genuine resize.
        // Retire every other camera, press and pending view-switch receipt.
        let preserve = dimensions_changed
            && self.steps_focus.is_focused(w)
            && self.reveal_transfer_available(w, cx)
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.view == View::Steps)
            && self
                .navigation
                .reveal_journey
                .as_ref()
                .is_some_and(|journey| {
                    matches!(journey, Journey::InSteps(switch)
                    if switch.to == View::Flowchart
                        && self.camera == switch.anchor.pose.camera
                        && switch.anchor.is_current(self))
                });
        let parked = if preserve {
            self.navigation.reveal_journey.take()
        } else {
            None
        };
        self.cancel_navigation();
        self.navigation.reveal_journey = parked;
    }

    pub(in crate::studio) fn take_reveal_view_switch(
        &mut self,
        to: View,
        w: &Window,
        cx: &App,
    ) -> Option<ViewSwitch> {
        let previous = self.document.editable()?.view;
        if previous == to {
            return None;
        }
        let continuation = self.navigation.reveal_journey.take()?;
        if !self.reveal_transfer_available(w, cx) {
            return None;
        }
        let result = match (previous, to, continuation) {
            (View::Flowchart, View::Steps, Journey::Revealed(change)) => {
                let a = &change.anchor;
                let pose = self.camera_pose();
                // Deliberate manual panning/zooming after Reveal is newer intent.
                if !Rc::ptr_eq(&a.visit, &self.navigation.fit_visit)
                    || self.flow_bounds() != Some(a.viewport)
                    || self.navigation.extent.get() != a.extent
                    || pose.camera != a.pose.camera
                    || (pose.offset.x - a.pose.offset.x).abs() > px(0.02)
                    || (pose.offset.y - a.pose.offset.y).abs() > px(0.02)
                {
                    return None;
                }
                change
            }
            (View::Steps, View::Flowchart, Journey::InSteps(change)) => change,
            _ => return None,
        };
        (result.anchor.is_current(self) && result.to == to).then_some(result)
    }

    pub(in crate::studio) fn finish_reveal_view_switch(
        &mut self,
        switch: Option<ViewSwitch>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(switch) = switch.filter(|s| s.anchor.is_current(self)) else {
            return;
        };
        let anchor = switch.anchor.clone();
        let to = switch.to;
        let visit = self.navigation.fit_visit.clone();
        let focused = w.focused(cx);
        self.navigation.reveal_journey = Some(Journey::Pending(switch));
        cx.on_next_frame(w, move |_, w, c| {
            // Callbacks are delivered before layout. The following frame has
            // the destination view's physical row/scroll geometry.
            c.on_next_frame(w, move |s, w, c| {
                if !s.navigation.reveal_journey.as_ref().is_some_and(|state| {
                    matches!(state, Journey::Pending(current)
                        if current.to == to && Rc::ptr_eq(&current.anchor, &anchor))
                }) {
                    return;
                }
                s.navigation.reveal_journey = None;
                if !Rc::ptr_eq(&visit, &s.navigation.fit_visit)
                    || !s.reveal_transfer_available(w, c)
                    || !anchor.is_current(s)
                    || s.document.editable().is_none_or(|doc| doc.view != to)
                    || w.focused(c) != focused
                    || s.scroll.offset() != Point::default()
                {
                    return;
                }
                let row = s
                    .canvas_controls
                    .borrow()
                    .get(&format!("node-{}", anchor.node.as_str()))
                    .filter(|row| {
                        row.drawn
                            && row.node.as_ref() == Some(&anchor.node)
                            && row.focus.is_rendered(w)
                    })
                    .map(|row| row.bounds.get());
                if let Some(bounds) = row.filter(|bounds| !bounds.is_empty()) {
                    if to == View::Steps {
                        s.reveal(bounds, w);
                        s.navigation.reveal_journey = Some(Journey::InSteps(ViewSwitch {
                            anchor,
                            to: View::Flowchart,
                        }));
                    } else if s.navigation.extent.get() == anchor.extent
                        && s.camera == anchor.pose.camera
                        && let Some(viewport) = s.flow_bounds()
                    {
                        if viewport == anchor.viewport {
                            s.scroll_to(anchor.pose.offset, w);
                        } else if !viewport.contains(&bounds.center()) {
                            // Steps changed the aperture. Reveal the exact live
                            // card, not the previous viewport's pixel offset.
                            s.reveal_camera_bounds(viewport, bounds, w);
                        }
                    }
                }
            });
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "reveal_journey_test.rs"]
mod tests;
