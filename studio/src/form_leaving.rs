//! Leaving a form for another place. A form that nothing was changed in goes at
//! once. A changed one keeps what is in it until the user has decided.
use super::*;
use crate::parts::{Button, Density, Parts};
use gpui_component::live_region::LiveRegion;

/// Where the press that leaves a form goes on to.
#[derive(Clone)]
pub(super) enum Destination {
    Step(Id),
    Canvas,
    /// Another action from the list, at the place that was chosen for this one.
    Action(&'static Entry, Option<Box<Target>>),
}

type PointerPress = std::cell::Cell<Option<(Point<Pixels>, bool)>>;

#[derive(Default)]
pub(super) struct Leaving {
    /// What the fields said when the form opened. A form on a table keeps its
    /// own, because it knows which of its settings mean the same.
    answers: Option<Vec<String>>,
    /// The place of the new step was brought into sight.
    placed: bool,
    pub(super) pending: Option<Destination>,
    pub(super) blocked_press: bool,
    pub(super) discard: Option<FocusHandle>,
    previous: Option<FocusHandle>,
    pointer: Rc<PointerPress>,
}

impl Picker {
    fn answers(&self, cx: &App) -> Vec<String> {
        // Validate and Remove duplicates came before the phases.
        if let Some(predicate) = &self.predicate {
            return predicate.answers(cx);
        }
        if let Some(grouping) = &self.grouping {
            return grouping.answers();
        }
        match &self.phase {
            Phase::Search(_) => Vec::new(),
            Phase::Bindings(form) => form.answers(cx),
            Phase::Configure(_, form) => vec![form.answer(cx)],
            Phase::Loop(form) => form.answers(cx),
            Phase::Call(form) => form.answers(cx),
        }
    }

    /// True once for each form that adds a step.
    pub(super) fn takes_place(&mut self) -> bool {
        !std::mem::replace(&mut self.leaving.placed, true)
    }

    /// The form that opened since the last frame says what it starts with.
    pub(super) fn settle_answers(&mut self, cx: &App) {
        let table = self.predicate.is_some() || self.grouping.is_some();
        if matches!(self.phase, Phase::Search(_)) && !table {
            self.leaving.answers = None;
        } else if self.leaving.answers.is_none() {
            self.leaving.answers = Some(self.answers(cx));
        }
    }

    pub(super) fn changed(&self, cx: &App) -> bool {
        match &self.table_form {
            Some(form) => form.changed(cx),
            None => {
                let before = self.leaving.answers.as_ref();
                self.is_composing(cx) || before.is_some_and(|before| *before != self.answers(cx))
            }
        }
    }

    /// The form puts a new step into the workflow.
    pub(super) fn adds(&self) -> bool {
        self.saved_table.is_none()
            && match &self.phase {
                Phase::Search(_) => true,
                Phase::Configure(_, form) => !form.changes_step(),
                Phase::Bindings(form) => !form.of_step(),
                Phase::Loop(form) => !form.editing(),
                Phase::Call(_) => false,
            }
    }
}

/// What was pressed was painted before the form changed. The press comes again
/// once everything is painted anew.
pub(super) fn press_again(event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App) {
    let press = gpui::PlatformInput::MouseDown(event.clone());
    window.refresh();
    window.defer(cx, move |window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_event(press, cx);
    });
}

impl Studio {
    fn form_canvas(&self, window: &Window) -> Option<(Bounds<Pixels>, bool)> {
        self.form_start(window)?;
        let steps = self.document.editable()?.view == View::Steps;
        let bounds = if steps {
            self.scroll.bounds()
        } else {
            self.clear_view()
        };
        Some((bounds, steps))
    }

    pub(super) fn scroll_beside_form(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((bounds, steps)) = self.form_canvas(window) else {
            return;
        };
        if event.modifiers.control
            || !bounds.contains(&event.position)
            || (!steps && self.over_buttons(event.position))
        {
            return;
        }
        let before = self.scroll.offset();
        if !steps {
            self.wheel_sideways(event, window, cx);
            if self.scroll.offset() != before {
                self.retire_focus_camera_return();
                return;
            }
        }
        let delta = event.delta.pixel_delta(px(metrics::ROW_COMFORTABLE));
        let max = self.scroll.max_offset();
        let next = before + delta;
        self.scroll.set_offset(point(
            next.x.clamp(-max.x, px(0.)),
            next.y.clamp(-max.y, px(0.)),
        ));
        self.retire_focus_camera_return();
        cx.stop_propagation();
        cx.notify();
    }

    fn connection_at(&self, point: Point<Pixels>) -> bool {
        let Some(draft) = self.document.editable() else {
            return false;
        };
        let Some(origin) = self.world_to_screen((0., 0.)) else {
            return false;
        };
        let Some(unit) = self.world_to_screen((1., 1.)) else {
            return false;
        };
        let scale = f32::from(unit.x - origin.x);
        let p = point - origin;
        let (px, py) = (f32::from(p.x), f32::from(p.y));
        self.flow_graph(draft).segments.iter().any(|line| {
            let ((ax, ay), (bx, by)) = (line.from, line.to);
            let (ax, ay, bx, by) = (ax * scale, ay * scale, bx * scale, by * scale);
            let (dx, dy) = (bx - ax, by - ay);
            let length = dx * dx + dy * dy;
            let t = if length == 0. {
                0.
            } else {
                (((px - ax) * dx + (py - ay) * dy) / length).clamp(0., 1.)
            };
            (px - ax - dx * t).hypot(py - ay - dy * t) <= 4.
        })
    }

    pub(super) fn press_beside_form(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() || !self.form_is_open() {
            return;
        }
        let destination = if let Some((bounds, steps)) = self.form_canvas(window)
            && bounds.contains(&position)
            && (steps || !self.over_buttons(position))
        {
            let controls = self.canvas_controls.borrow();
            let hit = |control: &&CanvasControl| {
                control.drawn
                    && control.focus.is_rendered(window)
                    && control.bounds.get().contains(&position)
            };
            let mut hits = controls.values().filter(hit).peekable();
            let empty = hits.peek().is_none();
            hits.find_map(|control| control.node.clone())
                .map(Destination::Step)
                .or_else(|| {
                    (!steps && empty && !self.connection_at(position))
                        .then_some(Destination::Canvas)
                })
        } else {
            None
        };
        if let Some(destination) = destination {
            self.leave_form(destination, window, cx);
        } else if let Some(picker) = self.picker.as_mut() {
            picker.leaving.blocked_press = true;
            cx.notify();
        }
    }

    pub(super) fn leave_form(
        &mut self,
        mut destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let own = self
            .document
            .editable()
            .and_then(|draft| draft.selected.as_ref());
        if matches!(&destination, Destination::Step(id) if !picker.adds() && own == Some(id)) {
            return;
        }
        if !picker.changed(cx) {
            self.close_picker(window, cx);
            self.finish_form_leave(destination, window, cx);
            return;
        }
        // Plain fields keep themselves, and ask nothing.
        if self.shows_step_form() && picker.keeps_itself() {
            let revision =
                |studio: &Self| { studio.document.editable() }.map(|d| d.document().revision());
            let before = revision(self);
            if self.keep_step_form(window, cx) {
                // Keeping a field moves no step, so a place that was there is
                // the same one afterwards.
                let now = revision(self);
                if let Destination::Action(_, Some(target)) = &mut destination
                    && Some(target.slot.revision) == before
                    && let Some(now) = now
                {
                    target.slot.revision = now;
                }
                self.finish_form_leave(destination, window, cx);
            }
            return;
        }
        // Keep the original field as the return point if another step is
        // pressed while the question is showing.
        let picker = self.picker.as_mut().expect("the form is open");
        if picker.leaving.pending.is_none() {
            picker.leaving.previous = window.focused(cx);
            picker.leaving.discard = Some(cx.focus_handle().tab_stop(true));
        }
        picker.leaving.pending = Some(destination);
        picker.leaving.blocked_press = false;
        if !picker.is_composing(cx) {
            window.focus(&picker.cancel, cx);
        }
        cx.notify();
    }

    pub(super) fn keep_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        picker.leaving.pending = None;
        picker.leaving.discard = None;
        picker.leaving.blocked_press = false;
        let before = picker.leaving.previous.take();
        let first = || match &picker.table_form {
            Some(form) => form.stops(cx).into_iter().find(|f| f.is_rendered(window)),
            None => Some(picker.phase.focus_handle(cx)),
        };
        let focus = before
            .filter(|focus| focus.is_rendered(window))
            .or_else(first)
            .unwrap_or_else(|| picker.cancel.clone());
        window.focus(&focus, cx);
        if let Some(form) = &picker.table_form {
            form.reveal_focus(window, cx);
        }
        cx.notify();
    }

    /// What the button beside Add does: it takes the question back, and without
    /// one it gives up the form.
    pub(super) fn cancel_or_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = self.picker.as_ref();
        if picker.is_some_and(|picker| picker.leaving.pending.is_some()) {
            self.keep_form(window, cx);
        } else {
            self.cancel_picker(window, cx);
        }
    }

    pub(super) fn discard_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(destination) = self.picker.as_ref().and_then(|p| p.leaving.pending.clone()) {
            // The empty canvas chooses nothing, as it does without a question.
            let nothing = self.shows_step_form() && matches!(destination, Destination::Canvas);
            self.close_picker(window, cx);
            if nothing && let Some(draft) = self.document.editable_mut() {
                draft.additional_steps.clear();
                draft.selected = None;
            }
            self.finish_form_leave(destination, window, cx);
        }
    }

    pub(super) fn finish_form_leave(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match destination {
            Destination::Step(id) => self.switch_to_step_form(&id, window, cx),
            Destination::Canvas => window.focus(&self.focus, cx),
            Destination::Action(entry, target) => {
                let Some(draft) = self.document.editable() else {
                    return;
                };
                let revision = draft.document().revision();
                let target = match target.map(|target| draft.drop_target(*target, revision)) {
                    None => draft.target_after_selection(),
                    Some(Ok(target)) => target,
                    Some(Err(message)) => return self.refuse_drop(message, cx),
                };
                // Escape goes back to the action that was chosen in the list.
                let row = self.library_rows.get(&(entry.id, entry.version));
                if let Some(row) = row.filter(|row| row.is_rendered(window)) {
                    window.focus(&row.clone(), cx);
                }
                self.stage_entry(entry, target, window, cx);
            }
        }
    }

    /// Escape takes the question away and not the form.
    pub(super) fn escape_question(
        &mut self,
        _: &Dismiss,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = self.picker.as_ref().is_some_and(|picker| {
            let list = picker.table_form.as_ref();
            picker.leaving.pending.is_some()
                && !picker.is_composing(cx)
                && list.is_none_or(|form| !form.menu_open())
        });
        if asked {
            self.keep_form(window, cx);
        } else {
            cx.propagate();
        }
    }

    /// What lies over the workflow while a form is open: a press goes to a step
    /// or to the canvas, and nothing there changes. The list of actions stays
    /// free, so another action can be chosen at once.
    pub(super) fn beside_layer(
        &self,
        picker: &Picker,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        if !self.form_waits(cx) {
            return Vec::new();
        }
        let compact = Self::compact(window);
        let list = !compact && self.show_panel(Panel::Actions, window);
        let bar = match self.own_frame {
            true => px(0.),
            false => px(self.bar_height.get()),
        };
        let left = match list {
            true => self.scroll.bounds().left().max(px(0.)),
            false => px(0.),
        };
        let part = |id: &'static str| {
            let pointer = picker.leaving.pointer.clone();
            let press = pointer.clone();
            let motion = pointer.clone();
            let track = gpui::canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let motion = motion.clone();
                    window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, _| {
                        if phase == gpui::DispatchPhase::Capture
                            && let Some((from, false)) = motion.get()
                            && moved(event.position - from)
                        {
                            motion.set(Some((from, true)));
                        }
                    });
                },
            )
            .absolute()
            .size_0();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .absolute()
                .occlude()
                .cursor(gpui::CursorStyle::Arrow)
                .child(track)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |studio, event: &gpui::MouseDownEvent, window, cx| {
                        window.prevent_default();
                        if studio.form_waits(cx) {
                            press.set(Some((event.position, false)));
                        } else {
                            // The form went back to what the workflow holds
                            // since this was painted: nothing is in the way.
                            cx.stop_propagation();
                            press_again(event, window, cx);
                        }
                    }),
                )
                .on_scroll(cx.listener(Self::scroll_beside_form))
                .on_click(
                    cx.listener(move |studio, event: &gpui::ClickEvent, window, cx| {
                        let dragged = pointer.take().is_some_and(|(_, dragged)| dragged);
                        let far = matches!(event, gpui::ClickEvent::Mouse(mouse)
                        if moved(mouse.up.position - mouse.down.position));
                        if !dragged && !far {
                            studio.press_beside_form(event.position(), window, cx);
                        }
                    }),
                )
        };
        vec![
            part("beside-form-bar").top_0().left_0().right_0().h(bar),
            part("beside-form").top(bar).left(left).right_0().bottom_0(),
        ]
    }

    /// Asked before a changed form is left.
    pub(super) fn leave_form_question(&self, picker: &Picker) -> Option<Stateful<Div>> {
        picker.leaving.pending.as_ref()?;
        let locale = picker.filter.locale;
        let name = match &picker.table_form {
            Some(form) => self.table_form_heading(picker, form).0,
            None => self.picker_head(picker, self.theme()).1,
        };
        let words = match picker.adds() {
            true => Msg::Source("Add {step} first?", "Thêm {step} trước chứ?"),
            false => Msg::Source("Keep your changes to {step}?", "Giữ thay đổi cho {step}?"),
        };
        let words = locale.label(words).replace("{step}", &name);
        Some(
            div()
                .id("form-leave-question")
                .debug_selector(|| "form-leave-question".into())
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(LiveRegion::new("leave-question", words)),
        )
    }

    /// Why a press on something else did nothing.
    pub(super) fn blocked_note(&self, picker: &Picker) -> Option<Stateful<Div>> {
        let leaving = &picker.leaving;
        leaving.blocked_press.then(|| {
            let words = picker.filter.locale.label(match leaving.pending {
                Some(_) => Msg::TableFormAnswerFirst,
                None => Msg::TableFormBlocked,
            });
            div()
                .id("form-blocked")
                .debug_selector(|| "form-blocked".into())
                .child(LiveRegion::new("blocked-press", words))
        })
    }

    pub(super) fn discard_button(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let focus = picker.leaving.discard.as_ref()?;
        let words = picker.filter.locale.label(Msg::TableFormDiscard);
        Some(
            Parts::new(theme, Density::Comfortable)
                .button("form-discard", Button::Secondary, words, None)
                .debug_selector(|| "form-discard".into())
                .track_focus(focus)
                .key_context("ActivateChoice")
                .on_action(cx.listener(|studio, _: &ActivateChoice, window, cx| {
                    studio.discard_form(window, cx);
                }))
                .on_click(cx.listener(|studio, _, window, cx| {
                    studio.discard_form(window, cx);
                })),
        )
    }
}

/// Further than a press that means one place.
fn moved(by: Point<Pixels>) -> bool {
    let slop = px(metrics::SPACE_8);
    by.x.abs() > slop || by.y.abs() > slop
}
