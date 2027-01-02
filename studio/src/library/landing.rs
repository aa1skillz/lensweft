//! A prospective action uses the form's existing insertion geometry. The
//! original gap stays live even if centering the wider graph moves the card.
use super::*;

pub(in crate::studio) struct Landing {
    pub(in crate::studio) target: Target,
    entry: &'static Entry,
    gap: Bounds<Pixels>,
    card: Rc<Cell<Bounds<Pixels>>>,
}

impl Studio {
    pub(in crate::studio) fn watch_library_drag(
        &self,
        canvas: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        canvas
            .on_drag_move(cx.listener(Self::aim_library_drag))
            .on_scroll(cx.listener(|s, _, _, c| {
                if s.landing.take().is_some() {
                    c.notify();
                }
            }))
    }

    fn aim_library_drag(
        &mut self,
        event: &gpui::DragMoveEvent<LibraryDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = event.event.position;
        let drag = event.drag(cx);
        let valid = self.library_pressed
            && window.is_window_active()
            && self.clear_view().contains(&at)
            && !self.over_buttons(at)
            && !self.list_waits(cx)
            && self.document.editable().is_some_and(|d| {
                d.view == View::Flowchart
                    && d.document().id() == &drag.workflow
                    && d.document().revision() == drag.revision
            });
        if valid
            && self
                .landing
                .as_ref()
                .is_some_and(|l| l.gap.contains(&at) || l.card.get().contains(&at))
        {
            return;
        }
        let next = if valid {
            self.canvas_controls.borrow().values().find_map(|control| {
                let gap = control.bounds.get();
                let target = control.target.as_ref()?;
                (control.drawn
                    && gap.contains(&at)
                    && target.slot.workflow == drag.workflow
                    && target.slot.revision == drag.revision
                    && (!drag.entry.needs_loop() || target.in_loop()))
                .then(|| Landing {
                    target: target.clone(),
                    entry: drag.entry,
                    // Bridge the five world units from the edge of the
                    // 28-unit target to the end of its 38-unit wire.
                    gap: gap
                        .dilate(px(5. * self.flow_zoom() + 1.))
                        .intersect(&self.clear_view()),
                    card: Rc::default(),
                })
            })
        } else {
            None
        };
        if next.is_some() || self.landing.is_some() {
            self.landing = next;
            cx.notify();
        }
    }

    pub(in crate::studio) fn landing_card(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let landing = self.landing.as_ref()?;
        let bounds = landing.card.clone();
        let label = self.locale.label(landing.entry.title);
        let card = div()
            .id("action-landing")
            .debug_selector(|| "action-landing".into())
            .relative()
            .size_full()
            .rounded(px(metrics::CARD_RADIUS))
            .border_2()
            .border_dashed()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .flex()
            .items_center()
            .justify_center()
            .px_2()
            .overflow_hidden()
            .child(div().truncate().child(label))
            .child(
                gpui::canvas(move |b, _, _| bounds.set(b), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            );
        Some(
            self.library_gap(card, landing.target.clone(), None, theme, cx)
                .into_any_element(),
        )
    }

    pub(in crate::studio) fn landing_gap(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let landing = self.landing.as_ref()?;
        let gap = landing.gap;
        let origin = gap.origin - self.scroll.bounds().origin;
        let anchor = div()
            .id("action-landing-anchor")
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .w(gap.size.width)
            .h(gap.size.height);
        Some(self.library_gap(anchor, landing.target.clone(), None, theme, cx))
    }
}
