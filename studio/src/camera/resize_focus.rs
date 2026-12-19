//! Preserve keyboard context when a real viewport change clips its owner.
use super::*;

pub(in crate::studio) struct ResizeFocus {
    source: FitSelectionPaint,
    aperture: Bounds<Pixels>,
    pose: CameraPose,
}

impl Studio {
    fn resize_focus_is_current(&self, p: &ResizeFocus, w: &Window, c: &App) -> bool {
        if !self.reveal_transfer_available(w, c)
            || !p.source.draft.matches(self)
            || !p.source.focus.is_focused(w)
            || !self.document.editable().is_some_and(|draft| {
                draft.view == View::Flowchart && draft.selected.as_ref() == Some(&p.source.node)
            })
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
        let source = self.fit_selection_paint(c)?;
        if !source.focus.is_focused(w) {
            return None;
        }
        let aperture = self.flow_bounds()?;
        let bounds = self.current_fit_selection_bounds(&source, w, c)?;
        (!bounds.is_empty() && aperture.contains(&bounds.center())).then(|| {
            Rc::new(ResizeFocus {
                source,
                aperture,
                pose: self.camera_pose(),
            })
        })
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
        let bounds = self
            .fit_selection_paint(c)
            .filter(|paint| paint.focus == pending.source.focus)
            .and_then(|paint| self.current_fit_selection_bounds(&paint, w, c))
            .filter(|bounds| !bounds.is_empty());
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
        }
    }
}
