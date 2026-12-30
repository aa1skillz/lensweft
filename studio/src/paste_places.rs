//! After Copy or Cut every place that can take the steps shows itself, in any
//! branch and outside of it. The arrow keys go from place to place and Enter
//! puts the steps there; so does a press. Cut steps stay where they are, pale,
//! until a place is chosen for them, so Escape never loses one.
//!
//! The chosen place is the one with the keyboard. There is no second notion of
//! it, and a press on a step gives the keyboard back to the steps as ever.
use super::*;
use crate::catalog::Msg;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{InsertionSlot, Orientation};
use palette::Command as Cmd;
use std::collections::{HashMap, HashSet};
use step_groups::steps_word;

/// How wide the words of a place are on the canvas, before zoom.
pub(super) const PILL: f32 = 150.;
/// What the line with the keys covers at the bottom of the canvas.
const DOCK: f32 = 88.;
/// Farther than this to the side is another branch.
const ASIDE: f32 = 20.;

pub(super) const MOVE: Msg = Msg::Source("Move to another place", "Chuyển sang chỗ khác");

pub(super) struct Placing {
    session: Rc<()>,
    revision: u64,
    /// The steps that were copied or cut, not the copies.
    taken: Vec<Id>,
    pub(super) moves: Option<Moves>,
    aim: Option<Aim>,
    /// What the place below a step with branches is called.
    after: HashMap<Id, Msg>,
    /// Enter went down here. Without that its release belongs to something
    /// else, such as the menu that Copy was chosen from.
    pressed: bool,
}

pub(super) struct Moves {
    steps: Vec<Id>,
    /// With everything inside of them.
    all: HashSet<Id>,
    /// They stand one after another, so beside them nothing would change.
    whole: bool,
}

/// The place with the keyboard, and what choosing it would do.
struct Aim {
    place: String,
    /// The table that the steps work on there instead, or why they cannot go.
    answer: Result<Option<String>, String>,
}

/// One place while the steps look for theirs.
pub(super) struct Offer {
    pub(super) words: String,
    pub(super) aimed: bool,
}

impl Placing {
    fn takes(&self, slot: &InsertionSlot) -> bool {
        slot.revision == self.revision
            && self.moves.as_ref().is_none_or(|moves| {
                let beside = |id: &Option<Id>| id.as_ref().is_some_and(|id| moves.all.contains(id));
                !slot
                    .scope
                    .iter()
                    .any(|step| moves.all.contains(&step.parent))
                    && !(moves.whole && (beside(&slot.left) || beside(&slot.right)))
            })
    }
}

#[cfg(test)]
impl Placing {
    pub(super) fn told(&self) -> Option<Result<Option<String>, String>> {
        self.aim.as_ref().map(|aim| aim.answer.clone())
    }
}

impl Draft {
    /// Every place in reading order. A folded branch shows none.
    fn places(&self) -> Vec<Target> {
        let level = steps_indent::Indent::root(900);
        steps_projection::rows(self.root(), &self.folds(), level)
            .into_iter()
            .filter_map(|row| match row {
                steps_projection::Row::Slot { target, .. } => Some(target),
                _ => None,
            })
            .collect()
    }

    fn to_move(&self, steps: Vec<Id>) -> Moves {
        fn inside(node: &Node, all: &mut HashSet<Id>) {
            all.insert(node.id().clone());
            for (_, nodes) in node.arms() {
                nodes.iter().for_each(|node| inside(node, all));
            }
        }
        let mut all = HashSet::new();
        let found: Vec<_> = { steps.iter() }
            .filter_map(|id| self.root().locate(id))
            .collect();
        for (sequence, at) in &found {
            inside(&sequence.nodes[*at], &mut all);
        }
        let whole = found
            .windows(2)
            .all(|two| two[0].0.scope == two[1].0.scope && two[0].1 + 1 == two[1].1);
        Moves { steps, all, whole }
    }
}

impl Studio {
    pub(super) fn start_placing(
        &mut self,
        moves: Option<Vec<Id>>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // An earlier choice of a place is over, whatever comes of this one.
        self.placing = None;
        let Some((draft, (_, taken))) =
            { self.document.editable() }.and_then(|draft| Some((draft, draft.chosen().ok()?)))
        else {
            return;
        };
        let placing = Placing {
            session: self.document_session.clone(),
            revision: draft.document().revision(),
            taken,
            moves: moves.map(|steps| draft.to_move(steps)),
            aim: None,
            after: below_branches(draft.document().body()),
            pressed: false,
        };
        // The place after the steps, or the nearest one that would change something.
        let after = draft.after_chosen();
        let places = draft.places();
        let here = { places.iter() }.position(|place| place.slot == after);
        let (before, later) = places.split_at(here.unwrap_or(0));
        let mut near = later.iter().chain(before.iter().rev());
        let first = near.find(|place| placing.takes(&place.slot));
        let Some(first) = first.map(Target::key) else {
            if placing.moves.is_some() {
                self.copied_steps = None;
            }
            self.set_notice(
                Msg::Source(
                    "There is no other place for these steps.",
                    "Không có chỗ nào khác cho các bước này.",
                ),
                true,
            );
            c.notify();
            return;
        };
        self.placing = Some(placing);
        self.toast.hidden = true;
        self.focus_place(&first, w, c);
        c.notify();
    }

    fn focus_place(&self, name: &str, w: &mut Window, c: &mut Context<Self>) {
        let Some(place) = self.canvas_controls.borrow().get(name).cloned() else {
            return;
        };
        w.focus(&place.focus, c);
        // Its words may take more room than it had before.
        c.on_next_frame(w, move |s, w, _| {
            if s.placing.is_some() && place.focus.is_focused(w) {
                let mut room = place.bounds.get();
                room.size.height += px(DOCK);
                s.reveal(room, w);
            }
        });
    }

    /// Any edit, another workflow and a run end it.
    pub(super) fn reconcile_placing(&mut self, w: &Window) {
        let Some(placing) = &self.placing else { return };
        let still = self.in_memory.is_none()
            && Rc::ptr_eq(&placing.session, &self.document_session)
            && { self.document.editable() }
                .is_some_and(|draft| draft.document().revision() == placing.revision);
        if !still {
            self.end_placing();
            return;
        }
        let target = self.place_with_keys(w);
        let name = target.as_ref().map(Target::key);
        if name.as_ref() == placing.aim.as_ref().map(|aim| &aim.place) {
            return;
        }
        let aim = target.zip(name).map(|(target, place)| Aim {
            place,
            answer: self.answer_of(&target.slot),
        });
        if let Some(placing) = &mut self.placing {
            placing.aim = aim;
            placing.pressed = false;
            // The line below speaks of this place now, not of the last refusal.
            self.toast.hidden = true;
        }
    }

    fn answer_of(&self, slot: &InsertionSlot) -> Result<Option<String>, String> {
        let (Some(draft), Some(placing)) = (self.document.editable(), &self.placing) else {
            return Ok(None);
        };
        let answer = match (&placing.moves, &self.copied_steps) {
            (Some(moves), _) => draft.would_move(&moves.steps, slot).map(|()| None),
            (None, Some(steps)) => draft.would_paste(steps, slot),
            (None, None) => Ok(None),
        };
        answer.map_err(|error| draft.refusal_before(error, self.locale))
    }

    fn place_with_keys(&self, w: &Window) -> Option<Target> {
        let placing = self.placing.as_ref()?;
        let controls = self.canvas_controls.borrow();
        let mut places = controls.values().filter(|one| one.target.is_some());
        let target = places.find(|one| one.focus.is_focused(w))?.target.clone()?;
        placing.takes(&target.slot).then_some(target)
    }

    /// The keys of a card work from a place as well, while the steps that the
    /// line below speaks of are still the chosen ones.
    pub(super) fn place_has_keys(&self, w: &Window) -> bool {
        let chosen = self.document.editable().and_then(|d| d.chosen().ok());
        self.place_with_keys(w).is_some() && { self.placing.as_ref().zip(chosen) }
            .is_some_and(|(placing, (_, chosen))| placing.taken == chosen)
    }

    fn end_placing(&mut self) {
        let placing = self.placing.take();
        if placing.is_some_and(|placing| placing.moves.is_some()) {
            // Paste after a stopped move would be a copy that nobody asked for.
            self.copied_steps = None;
        }
    }

    pub(super) fn stop_placing(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        if self.placing.is_none() {
            return false;
        }
        self.end_placing();
        self.focus_selection(w, c);
        c.notify();
        true
    }

    /// The cut steps go to this place, with one Undo.
    pub(super) fn move_to(&mut self, slot: &InsertionSlot, w: &mut Window, c: &mut Context<Self>) {
        let locale = self.locale;
        let placing = self.placing.as_ref();
        let moves = placing.and_then(|placing| placing.moves.as_ref());
        let (Some(moves), Some(draft)) = (moves, self.document.editable_mut()) else {
            return;
        };
        let before = draft.document().revision();
        let done = draft.edit_steps(lensweft_editor::Command::MoveSteps {
            slot: slot.clone(),
            nodes: moves.steps.clone(),
        });
        if done.is_ok() && draft.document().revision() == before {
            // They stand there already.
            return;
        }
        let steps = steps_word(moves.steps.len(), locale);
        if done.is_ok() {
            let mut moved = moves.steps.iter().cloned();
            draft.selected = moved.next();
            draft.additional_steps = moved.collect();
            self.placing = None;
        }
        let says = match locale {
            Locale::En => format!("{steps} moved · Ctrl+Z to undo"),
            Locale::Vi => format!("Đã chuyển {steps} · Ctrl+Z để hoàn tác"),
        };
        self.end_group_edit(done, says, w, c);
    }

    /// True when the press on a place put the steps there.
    pub(super) fn put_in_place(
        &mut self,
        target: &Target,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let takes = { self.placing.as_ref() }.is_some_and(|one| one.takes(&target.slot));
        if !takes || self.blocked(c) {
            return false;
        }
        self.paste_copied(Some(target.slot.clone()), w, c);
        true
    }

    pub(super) fn placing_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.modifiers != gpui::Modifiers::default() || self.blocked(c) {
            return false;
        }
        let Some(now) = self.place_with_keys(w) else {
            return false;
        };
        let (Some(draft), Some(placing)) = (self.document.editable(), &mut self.placing) else {
            return false;
        };
        let across = draft.view == View::Flowchart
            && draft.editor().orientation() == Orientation::Horizontal;
        let pressed = event.keystroke.key.as_str();
        let (along, later) = match pressed {
            "enter" | "space" => {
                placing.pressed |= !event.is_held;
                return true;
            }
            "home" | "end" => (true, pressed == "end"),
            "up" | "down" => (!across, pressed == "down"),
            "left" | "right" => (across, pressed == "right"),
            _ => return false,
        };
        let mut places = draft.places();
        places.retain(|place| placing.takes(&place.slot));
        let names: Vec<_> = places.iter().map(Target::key).collect();
        let now = Target::key(&now);
        let Some(at) = names.iter().position(|one| *one == now) else {
            return true;
        };
        let next = match pressed {
            "home" => Some(0),
            "end" => names.len().checked_sub(1),
            _ if along => at.checked_add_signed(if later { 1 } else { -1 }),
            _ => self.place_beside(&places, &names, at, across, later),
        };
        if let Some(next) = next.and_then(|next| names.get(next)) {
            self.focus_place(next, w, c);
            c.notify();
        }
        true
    }

    /// The nearest place in the branch beside this one.
    fn place_beside(
        &self,
        places: &[Target],
        names: &[String],
        at: usize,
        across: bool,
        later: bool,
    ) -> Option<usize> {
        let controls = self.canvas_controls.borrow();
        let middle = |name: &String| {
            let middle = controls.get(name)?.bounds.get().center();
            Some((f32::from(middle.x), f32::from(middle.y)))
        };
        let from = middle(&names[at])?;
        let away = |name: &String| {
            let to = middle(name)?;
            let (x, y) = (to.0 - from.0, to.1 - from.1);
            let aside = if across { y } else { x };
            let aside = if later { aside } else { -aside };
            (aside > ASIDE).then_some(x.abs() + y.abs())
        };
        let here = &places[at].slot.scope;
        let nearest = |branches: bool| {
            let near = places.iter().zip(names).enumerate();
            near.filter(|(_, (place, _))| {
                let scope = &place.slot.scope;
                !branches || !(scope.starts_with(here) || here.starts_with(scope))
            })
            .filter_map(|(at, (_, name))| Some((at, away(name)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(at, _)| at)
        };
        // The line after an If is in the middle, nearer than its other branch.
        nearest(true).or_else(|| nearest(false))
    }

    pub(super) fn placing_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if !matches!(event.keystroke.key.as_str(), "enter" | "space") {
            return false;
        }
        let Some(target) = self.place_with_keys(w) else {
            return false;
        };
        let pressed = { self.placing.as_mut() }.is_some_and(|one| std::mem::take(&mut one.pressed));
        if pressed {
            self.put_in_place(&target, w, c);
        }
        true
    }

    pub(super) fn moves_away(&self, id: &Id) -> bool {
        let moves = self.placing.as_ref().and_then(|one| one.moves.as_ref());
        moves.is_some_and(|moves| moves.all.contains(id))
    }

    /// The words on a place that can take the steps.
    pub(super) fn offer(&self, target: &Target) -> Option<Offer> {
        let placing = self.placing.as_ref()?;
        if !placing.takes(&target.slot) {
            return None;
        }
        let slot = &target.slot;
        let locale = self.locale;
        let vi = locale == Locale::Vi;
        let verb = match (placing.moves.is_some(), vi) {
            (false, false) => "Paste",
            (false, true) => "Dán",
            (true, false) => "Move",
            (true, true) => "Chuyển",
        };
        let after = slot.left.as_ref().and_then(|left| placing.after.get(left));
        let arm = slot.scope.last().map(|step| match step.branch {
            Branch::Body => Msg::Source("the loop", "vòng lặp"),
            Branch::Then => Msg::FlowThen,
            Branch::Else => Msg::FlowElse,
            Branch::Try => crate::model::TRY_ARM,
            Branch::Catch => crate::model::CATCH_ARM,
        });
        let arm = arm.map(|arm| locale.label(arm));
        let last = slot.right.is_none();
        let empty = last && slot.left.is_none();
        let words = match (arm, after) {
            (_, Some(after)) => locale.label(*after).to_owned(),
            (Some(arm), _) if empty && vi => format!("{verb} vào {arm}"),
            (Some(arm), _) if empty => format!("{verb} in {arm}"),
            (Some(arm), _) if last && vi => format!("Cuối {arm}"),
            (Some(arm), _) if last => format!("End of {arm}"),
            _ if vi => format!("{verb} vào đây"),
            _ => format!("{verb} here"),
        };
        let name = Target::key(target);
        let aimed = { placing.aim.as_ref() }.is_some_and(|aim| aim.place == name);
        Some(Offer { words, aimed })
    }

    /// What was taken, what the place with the keyboard does with it, and the
    /// keys. It stands where news stands.
    pub(super) fn placing_dock(
        &self,
        shell: &Shell,
        reserve: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let placing = self.placing.as_ref()?;
        // A refusal is news, and covers this until it is closed.
        let refused = self.error && !self.toast.hidden;
        if shell.layout.drawer.is_some() || refused {
            return None;
        }
        let locale = self.locale;
        let steps = steps_word(placing.taken.len(), locale);
        let moving = placing.moves.is_some();
        let taken = match (moving, locale) {
            (false, Locale::En) => format!("{steps} copied"),
            (false, Locale::Vi) => format!("Đã sao chép {steps}"),
            (true, Locale::En) => format!("Moving {steps}"),
            (true, Locale::Vi) => format!("Đang chuyển {steps}"),
        };
        let aim = placing.aim.as_ref();
        let problem = aim.is_some_and(|aim| aim.answer.is_err());
        let place = aim.and_then(|aim| match &aim.answer {
            Err(reason) => Some(reason.clone()),
            Ok(Some(table)) => Some(match locale {
                Locale::En => format!("Will work on “{table}” there"),
                Locale::Vi => format!("Ở đó sẽ làm việc trên «{table}»"),
            }),
            Ok(None) => {
                let controls = self.canvas_controls.borrow();
                let target = controls.get(&aim.place)?.target.as_ref()?;
                Some(target.description(locale))
            }
        });
        let canvas = shell.layout.canvas;
        let inset = 12.;
        let room = (canvas.w as f32 - 2. * inset).max(0.);
        let word = |en, vi| locale.label(Msg::Source(en, vi));
        let (cancel, explanation) = if moving {
            (
                word("Cancel move", "Hủy chuyển"),
                word("Leave the steps where they are", "Giữ các bước ở vị trí cũ"),
            )
        } else {
            (
                word("Cancel paste", "Hủy dán"),
                word(
                    "Exit placement and keep the copy",
                    "Thoát chọn vị trí và giữ bản sao",
                ),
            )
        };
        let hint = aim.filter(|_| !cx.has_active_drag()).map(|_| {
            let arrows = word(
                "Arrows to choose a place",
                "Dùng phím mũi tên để chọn vị trí",
            );
            if problem {
                return arrows.to_owned();
            }
            let put = if moving {
                word("Ctrl+V or Enter to move", "Ctrl+V hoặc Enter để chuyển")
            } else {
                word("Ctrl+V or Enter to paste", "Ctrl+V hoặc Enter để dán")
            };
            if room >= 580. {
                format!("{arrows} · {put}")
            } else {
                format!("↑ ↓ ← → · {put}")
            }
        });
        let mut spoken = match &place {
            Some(place) => format!("{taken}. {place}"),
            None => taken.clone(),
        };
        if let Some(keys) = &hint {
            spoken.push_str(". ");
            spoken.push_str(keys);
        }
        Some(
            div()
                .absolute()
                .left(px(canvas.x as f32 + inset))
                .w(px(room))
                .bottom(px(shell.layout.chrome.status as f32
                    + reserve
                    + shell.control_edges().1
                    + inset))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("placing-dock")
                        .debug_selector(|| "placing-dock".into())
                        .role(Role::Status)
                        .aria_label(spoken)
                        .occlude()
                        .flex()
                        .items_center()
                        .gap_3()
                        .min_w_0()
                        .max_w(px(room))
                        .min_h(px(shell.control() + 10.))
                        .pl_3()
                        .pr_1()
                        .rounded(px(metrics::CARD_RADIUS))
                        .border_1()
                        .border_color(rgb(theme.border))
                        .bg(rgb(theme.workspace))
                        .shadow_md()
                        .text_size(px(shell.font))
                        .line_height(px(shell.line))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate()
                                                .child(taken),
                                        )
                                        .children(place.map(|place| {
                                            div()
                                                .id("placing-says")
                                                .debug_selector(|| "placing-says".into())
                                                .min_w_0()
                                                .max_w(px(if problem { 520. } else { 320. }))
                                                .line_clamp(2)
                                                .tooltip(rail::status_tip(theme, &place))
                                                .text_color(rgb(if problem {
                                                    theme.danger
                                                } else {
                                                    theme.muted
                                                }))
                                                .child(place)
                                        })),
                                )
                                .children(hint.map(|keys| {
                                    div()
                                        .debug_selector(|| "placing-keys".into())
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.ink))
                                        .child(keys)
                                })),
                        )
                        .child(
                            Parts::new(theme, Density::Compact)
                                .button("placing-stop", Button::Quiet, cancel, None)
                                .aria_description(explanation)
                                .tooltip(commands::tip(theme, explanation))
                                .debug_selector(|| "placing-stop".into())
                                .flex_none()
                                // The place keeps the keyboard, so the line
                                // does not change under the pointer.
                                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                                .when(aim.is_some() && !cx.has_active_drag(), |button| {
                                    button.child(key_cap("Esc", theme))
                                })
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.stop_placing(w, c);
                                })),
                        ),
                ),
        )
    }

    /// What several chosen steps can do together, each with its key.
    pub(super) fn group_commands(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let parts = Parts::new(theme, Density::Compact);
        let row = |id: &'static str, cmd: Cmd, icon: Icon| {
            let words = match cmd {
                Cmd::Duplicate => self.locale.label(Msg::Source("Duplicate", "Nhân đôi")),
                _ => cmd.label(self.locale),
            };
            parts
                .button(id, Button::Quiet, words, Some(icon))
                .debug_selector(move || id.into())
                .w_full()
                .justify_start()
                .child(div().flex_1())
                .child(key_cap(cmd.shortcut(), theme))
                .map(|row| match self.reason(cmd) {
                    Some(reason) => row
                        .opacity(0.5)
                        .aria_description(reason)
                        .tooltip(commands::tip(theme, reason)),
                    None => row.on_click(cx.listener(move |s, _, w, c| s.execute(cmd, w, c))),
                })
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(row("group-copy", Cmd::CopySteps, Icon::CopyFile))
            .child(row("group-duplicate", Cmd::Duplicate, Icon::Combine))
            .child(row("group-move", Cmd::CutSteps, Icon::MoveFile))
            .child(row("group-delete", Cmd::Delete, Icon::Close))
    }
}

fn below_branches(nodes: &[Node]) -> HashMap<Id, Msg> {
    let mut words = HashMap::new();
    let mut rest: Vec<&Node> = nodes.iter().collect();
    while let Some(node) = rest.pop() {
        let mut arms = node.arms().peekable();
        if arms.peek().is_some() {
            let below = match node {
                Node::ForEach { .. } => Msg::Source("After the loop", "Sau vòng lặp"),
                Node::Try { .. } => Msg::Source("After Try", "Sau khối Thử"),
                _ => Msg::Source("After the If", "Sau khối If"),
            };
            words.insert(node.id().clone(), below);
        }
        arms.for_each(|(_, nodes)| rest.extend(nodes));
    }
    words
}

fn key_cap(keys: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(metrics::CHIP_RADIUS))
        .bg(rgb(theme.hover))
        .text_color(rgb(theme.muted))
        .text_size(px(metrics::CAPTION))
        .child(keys.into())
}

/// On the canvas there is room for words only on a line that goes down.
pub(super) fn worded(zoom: f32, orientation: Orientation) -> bool {
    orientation == Orientation::Vertical && flowchart_paint::show_detail(zoom)
}

/// The place on the canvas or at the end of a list, with its words when there
/// is room for them.
pub(super) fn offered(
    element: Stateful<Div>,
    offer: &Offer,
    zoom: f32,
    words: bool,
    theme: Theme,
) -> Stateful<Div> {
    // The one with the keyboard stands out, the others only ask.
    let (ground, ink, edge) = if offer.aimed {
        (theme.accent, theme.accent_on, theme.accent)
    } else {
        (theme.workspace, theme.muted, theme.control_outline)
    };
    element
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .gap(px(6. * zoom))
        .px(px(4.))
        .bg(rgb(ground))
        .border_1()
        .border_color(rgb(edge))
        .text_color(rgb(ink))
        .text_size(px(flowchart_paint::caption_size(metrics::CAPTION, zoom)))
        .when(!offer.aimed, |place| place.border_dashed())
        .when(offer.aimed, |place| {
            // The slot already owns its hover style. Keep the active fill
            // above that background and below the clipboard and label.
            place
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().absolute().inset_0().rounded_full().bg(rgb(ground)))
        })
        .whitespace_nowrap()
        .child(
            Icon::ClipboardRead
                .glyph(ink)
                .size(px(14. * zoom.max(0.85)))
                .flex_none(),
        )
        .when(words, |place| {
            place.child(div().min_w_0().truncate().child(offer.words.clone()))
        })
}

/// Between two rows there is only a line; the place with the keyboard says its
/// words over it.
pub(super) fn offered_row(
    element: Stateful<Div>,
    offer: &Offer,
    level: steps_indent::Indent,
    theme: Theme,
) -> Stateful<Div> {
    let middle = steps_place::THIN / 2.;
    let from = px(level.rail());
    let thickness = if offer.aimed { 3. } else { 1. };
    let line = div()
        .absolute()
        .left(from)
        .right_0()
        .top(px(middle - thickness / 2.))
        .h(px(thickness))
        .bg(rgb(if offer.aimed {
            theme.accent
        } else {
            theme.control_outline
        }))
        .when(!offer.aimed, |line| line.opacity(0.5));
    let pill = offer.aimed.then(|| {
        gpui::deferred(
            div()
                .absolute()
                .left(from + px(12.))
                .top(px(middle - 12.))
                .h(px(24.))
                .px_3()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .bg(rgb(theme.accent))
                .text_color(rgb(theme.accent_on))
                .text_size(px(metrics::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(Icon::ClipboardRead.glyph(theme.accent_on).size(px(14.)))
                .child(offer.words.clone()),
        )
    });
    element
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .h(px(steps_place::THIN))
        // The words over the line are the mark of the keyboard.
        .focus_visible(|style| style)
        .child(line)
        .children(pill)
}
