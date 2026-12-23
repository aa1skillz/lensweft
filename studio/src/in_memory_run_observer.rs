//! The live step list of one running visit. It shows received events only:
//! no value, no inferred step and nothing from a visit that ended.
use super::*;

/// Enough to follow a run. The terminal trace has every event.
const SHOWN: usize = 6;

impl Active {
    pub(super) fn observe(&mut self, update: StepUpdate) {
        self.loops.observe_live(update.ordinal, &update.event);
        let expected = self.latest().map_or(0, |last| last.ordinal + 1);
        self.missed_events |= update.ordinal > expected;
        if self.observed.len() == SHOWN {
            self.observed.pop_front();
        }
        self.observed.push_back(update);
    }
}

impl Panel {
    pub(super) fn observer_available(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.report.is_none() && !active.disconnected)
    }
}

impl Studio {
    fn toggle_observer(
        &mut self,
        identity: RunIdentity,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && &panel.observe == painted
                    && panel.observer_available()
                    && panel
                        .active
                        .as_ref()
                        .is_some_and(|active| active.identity == identity)
            });
        if valid && let Some(panel) = &mut self.in_memory {
            panel.observing = !panel.observing;
            panel.setup_scroll.set_offset(point(px(0.), px(0.)));
            w.focus(painted, c);
            c.notify();
        }
    }

    pub(super) fn observer_toggle(
        &self,
        panel: &Panel,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !panel.observer_available() {
            return None;
        }
        let identity = panel.active.as_ref()?.identity;
        let title = self.locale.label(if panel.observing {
            Msg::Source("Hide steps", "Ẩn các bước")
        } else {
            Msg::Source("Watch steps", "Theo dõi bước")
        });
        let (click, key) = (panel.observe.clone(), panel.observe.clone());
        Some(
            button(
                theme,
                (ElementId::from(&panel.observe), "runtime-v1-observe"),
            )
            .debug_selector(|| "runtime-v1-observe".into())
            .track_focus(&panel.observe)
            .aria_label(title)
            .aria_expanded(panel.observing)
            .aria_keyshortcuts("Enter Space")
            .px_2()
            .child(title)
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, _, w, c| s.toggle_observer(identity, &click, w, c)))
            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                if key.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    if !e.is_held {
                        s.toggle_observer(identity, &key, w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }
            })),
        )
    }

    /// Newest first, so the short dock of a small window shows it.
    pub(super) fn observed_steps(&self, active: &Active, theme: Theme) -> Stateful<Div> {
        let l = self.locale;
        let msg = |en, vi| l.label(Msg::Source(en, vi));
        let title = msg("Received step events", "Sự kiện bước đã nhận");
        let list = div()
            .id("runtime-v1-observer")
            .debug_selector(|| "runtime-v1-observer".into())
            .role(Role::List)
            .aria_label(title)
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .child(run_rows::heading(
                theme,
                title,
                Some(msg("newest first", "mới nhất trước")),
            ));
        if active.observed.is_empty() {
            return list.child(run_rows::note(
                theme,
                msg("No step reported yet", "Chưa ghi nhận bước nào"),
            ));
        }
        let draft = self.document.editable();
        let rows = active.observed.iter().rev().map(|update| {
            let id = &update.event.node;
            let title = draft
                .and_then(|draft| Some(draft.localized_title(draft.node(id)?, l)))
                .unwrap_or(id.as_str())
                .to_owned();
            let phase = run_results::phase_label(update.event.phase, l);
            let number = l.quantity(update.ordinal + 1);
            run_rows::row(
                theme,
                ("runtime-v1-observed", update.ordinal),
                format!("runtime-v1-observed-{}", update.ordinal + 1),
                format!("{number} · {title} · {} · {phase}", id.as_str()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(number),
            )
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(run_rows::badge(theme, phase, theme.muted))
        });
        list.children(rows).when(active.missed_events, |list| {
            list.child(run_rows::note(
                theme,
                msg(
                    "Some events were not received. The final trace lists every event.",
                    "Một số sự kiện không nhận được. Dấu vết cuối liệt kê mọi sự kiện.",
                ),
            ))
        })
    }
}

/// Holds the real worker after one event until the test lets it go on.
#[cfg(test)]
pub(super) struct WorkerPause {
    pub(super) after: usize,
    pub(super) reached: mpsc::Sender<()>,
    pub(super) resume: mpsc::Receiver<()>,
}

#[cfg(test)]
impl WorkerPause {
    pub(super) fn pass(&self, ordinal: usize) {
        if ordinal == self.after {
            let _ = self.reached.send(());
            // A failed test drops its sender; the worker then just finishes.
            let _ = self.resume.recv();
        }
    }
}
