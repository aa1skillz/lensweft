//! Preserve keyboard context when a real viewport change clips its owner.
use super::*;

pub(in crate::studio) struct ResizeFocus {
    draft: DraftPin,
    node: Id,
    focus: FocusHandle,
    selection: Option<Id>,
    aperture: Bounds<Pixels>,
    pose: CameraPose,
}

fn reveal_fitting_axis(start: Pixels, end: Pixels, low: Pixels, high: Pixels) -> Pixels {
    if end - start > high - low {
        return px(0.);
    }
    (low - start).max(px(0.)) - (end - high).max(px(0.))
}

impl Studio {
    fn resize_focus_is_current(&self, p: &ResizeFocus, w: &Window, c: &App) -> bool {
        if !self.reveal_transfer_available(w, c)
            || !p.draft.matches(self)
            || !p.focus.is_focused(w)
            || !self
                .document
                .editable()
                .is_some_and(|draft| draft.view == View::Flowchart && draft.selected == p.selection)
        {
            return false;
        }
        let pose = self.camera_pose();
        let max = self.scroll.max_offset();
        let expected = point(
            p.pose.offset.x.clamp(-max.x, px(0.)),
            p.pose.offset.y.clamp(-max.y, px(0.)),
        );
        // Only native geometry clamping is compatible with this transition.
        // Never replace a newer pan, reset, scale, focus or document.
        pose.camera == p.pose.camera
            && (pose.offset.x - expected.x).abs() <= px(0.02)
            && (pose.offset.y - expected.y).abs() <= px(0.02)
    }

    fn resize_card_bounds(
        &self,
        node: &Id,
        focus: &FocusHandle,
        w: &Window,
    ) -> Option<Bounds<Pixels>> {
        self.canvas_controls
            .borrow()
            .get(&format!("node-{}", node.as_str()))
            .filter(|card| {
                card.drawn
                    && card.node.as_ref() == Some(node)
                    && card.focus == *focus
                    && card.focus.is_rendered(w)
            })
            .map(|card| card.bounds.get())
            .filter(|bounds| {
                !bounds.is_empty()
                    && [bounds.left(), bounds.right(), bounds.top(), bounds.bottom()]
                        .into_iter()
                        .all(|edge| f32::from(edge).is_finite())
            })
    }

    pub(in crate::studio) fn capture_resize_focus(
        &mut self,
        w: &Window,
        c: &App,
    ) -> Option<Rc<ResizeFocus>> {
        if !self.reveal_transfer_available(w, c) {
            return None;
        }
        // A resize drag may deliver another notification after an intermediate
        // frame already clipped the tracked card. Preserve the prior exact
        // visible owner only if its focus, document and pose still agree.
        if let Some(pending) = self.navigation.resize_focus.take()
            && self.resize_focus_is_current(&pending, w, c)
        {
            return Some(pending);
        }
        // Focus and selection are deliberately independent in the Designer:
        // native Tab may leave the selected row and its Properties unchanged.
        // Only an authored card with the actual window focus owns this receipt.
        let aperture = self.flow_bounds()?;
        let (node, focus) = self
            .canvas_controls
            .borrow()
            .values()
            .find(|card| card.drawn && card.node.is_some() && card.focus.is_focused(w))
            .and_then(|card| Some((card.node.clone()?, card.focus.clone())))?;
        let bounds = self.resize_card_bounds(&node, &focus, w)?;
        aperture
            .contains(&bounds.center())
            .then_some(Rc::new(ResizeFocus {
                draft: DraftPin::current(self)?,
                node,
                focus,
                selection: self.document.editable()?.selected.clone(),
                aperture,
                pose: self.camera_pose(),
            }))
    }

    pub(in crate::studio) fn finish_resize_focus(
        &mut self,
        pending: Option<Rc<ResizeFocus>>,
        w: &mut Window,
        c: &Context<Self>,
    ) {
        let Some(pending) = pending else { return };
        let visit = self.navigation.fit_visit.clone();
        self.navigation.resize_focus = Some(pending.clone());
        after_designer_layout(w, c, move |s, w, c| {
            s.resolve_resize_focus(pending, visit, true, w, c)
        });
    }

    fn resolve_resize_focus(
        &mut self,
        pending: Rc<ResizeFocus>,
        visit: Rc<()>,
        retry_unmeasured: bool,
        w: &mut Window,
        c: &Context<Self>,
    ) {
        if !Rc::ptr_eq(&self.navigation.fit_visit, &visit)
            || !self
                .navigation
                .resize_focus
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, &pending))
        {
            return;
        }
        if !self.resize_focus_is_current(&pending, w, c) {
            self.navigation.resize_focus = None;
            return;
        }

        // A short live window may temporarily leave the Designer no space
        // under its chrome. Wait for the next native viewport notification
        // without polling, recentering against zero, or consuming ownership.
        let Some(area) = self.flow_bounds() else {
            return;
        };
        if area.size.width >= pending.aperture.size.width
            && area.size.height >= pending.aperture.size.height
        {
            self.navigation.resize_focus = None;
            return;
        }
        let bounds = self.resize_card_bounds(&pending.node, &pending.focus, w);
        let Some(bounds) = bounds else {
            // The aperture and the exact card may be measured on adjacent
            // frames. Allow one bounded retry for the same active visit only.
            if retry_unmeasured {
                after_designer_layout(w, c, move |s, w, c| {
                    s.resolve_resize_focus(pending, visit, false, w, c)
                });
            } else {
                self.navigation.resize_focus = None;
            }
            return;
        };

        self.navigation.resize_focus = None;
        if !area.contains(&bounds.center()) {
            // The existing Camera knows the measured clamp. Do not
            // acquire focus, change zoom or arm a reveal round trip.
            self.reveal_camera_bounds(area, bounds, w);
        } else {
            // A focused card can remain centered but be unreadable behind
            // a clipped edge. If it fits, move only enough to expose it.
            // An oversize axis with a visible center must not be recentered.
            let delta = point(
                reveal_fitting_axis(bounds.left(), bounds.right(), area.left(), area.right()),
                reveal_fitting_axis(bounds.top(), bounds.bottom(), area.top(), area.bottom()),
            );
            self.scroll_to(self.scroll.offset() + delta, w);
        }
    }
}
