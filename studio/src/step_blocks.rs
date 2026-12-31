//! Steps that the user put together under a name. A block folds to one card and
//! opens again, in the flowchart and in Steps. Folding is only a way to look at
//! the workflow; the block itself is saved with it and has Undo.
//!
//! A folded block stands where its first step would: that step's card key, focus
//! and place in the arrow keys. Choosing it chooses all of its steps, so copy,
//! move and delete need nothing of their own.
use super::*;
use crate::catalog::Msg;
use crate::graph::Folds;
use lensweft_editor::{Command as Edit, InsertionSlot, workflow::StepBlock};
use palette::Command as Cmd;
use std::collections::HashSet;

pub(super) const NOT_TOGETHER: Msg = Msg::Source(
    "Choose steps that stand directly after each other.",
    "Hãy chọn các bước đứng liền nhau.",
);
pub(super) const TOO_FEW: Msg =
    Msg::Source("Choose two or more steps.", "Hãy chọn từ hai bước trở lên.");
const IS_BLOCK: Msg = Msg::Source(
    "These steps are a block already.",
    "Các bước này đã là một khối.",
);
const NO_BLOCK: Msg = Msg::Source("Choose a block first.", "Hãy chọn một khối trước.");

/// What Ctrl+G would make: a new block, or a larger one with the same name.
type Plan = (Option<Id>, String, Vec<Id>);

/// What can be folded.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Fold {
    Step(Id),
    Block(Id),
}

pub(super) fn all_steps(nodes: &[Node]) -> usize {
    nodes.iter().map(|n| 1 + steps_fold::steps_inside(n)).sum()
}

impl Draft {
    pub(super) fn step_blocks(&self) -> Vec<StepBlock> {
        self.workflow_draft().blocks()
    }

    pub(super) fn folds(&self) -> Folds {
        let blocks = self.step_blocks().into_iter().map(|block| {
            let folded = self.folded_blocks.contains(&block.id);
            (block, folded)
        });
        Folds::new(self.folded.clone(), blocks.collect())
    }

    /// The folded block that this step is directly in.
    pub(crate) fn folded_block_of(&self, step: &Id) -> Option<StepBlock> {
        if self.folded_blocks.is_empty() {
            return None;
        }
        let mut blocks = self.step_blocks().into_iter();
        blocks.find(|one| self.folded_blocks.contains(&one.id) && one.steps.contains(step))
    }

    pub(super) fn chooses(&self, block: &StepBlock) -> bool {
        let count = usize::from(self.selected.is_some()) + self.additional_steps.len();
        count == block.steps.len() && block.steps.iter().all(|step| self.step_selected(step))
    }

    /// The block whose steps are chosen, all of them and no other. One step in
    /// an open block is only that step.
    pub(super) fn chosen_block(&self) -> Option<StepBlock> {
        self.selected.as_ref()?;
        let mut blocks = self.step_blocks().into_iter();
        blocks.find(|block| {
            self.chooses(block) && (block.steps.len() > 1 || self.folded_blocks.contains(&block.id))
        })
    }

    pub(super) fn choose_block(&mut self, block: &StepBlock) {
        self.selected = block.steps.first().cloned();
        self.additional_steps = block.steps.iter().skip(1).cloned().collect();
    }

    /// A folded block is chosen as a whole or not at all; its first step tells.
    pub(super) fn choose_folded_whole(&mut self) {
        if self.folded_blocks.is_empty() {
            return;
        }
        for block in self.step_blocks() {
            let Some((first, rest)) = block.steps.split_first() else {
                continue;
            };
            if !self.folded_blocks.contains(&block.id) {
                continue;
            }
            if self.step_selected(first) {
                let rest = rest.iter().filter(|id| self.selected.as_ref() != Some(id));
                self.additional_steps.extend(rest.cloned());
            } else {
                self.additional_steps.retain(|id| !rest.contains(id));
                if { self.selected.as_ref() }.is_some_and(|id| rest.contains(id)) {
                    self.selected = self.additional_steps.iter().next().cloned();
                    if let Some(id) = &self.selected {
                        self.additional_steps.remove(id);
                    }
                }
            }
        }
    }

    /// A place inside a folded block is not seen. The step goes past the block.
    /// A whole block goes past any other one, so both stay what they are.
    pub(super) fn past_folded(&self, slot: InsertionSlot, later: bool) -> InsertionSlot {
        let (Some(left), Some(right)) = (&slot.left, &slot.right) else {
            return slot;
        };
        let block = match self.chosen_block() {
            Some(_) => self
                .step_blocks()
                .into_iter()
                .find(|block| block.steps.contains(left)),
            None => self.folded_block_of(left),
        };
        let Some(block) = block.filter(|block| block.steps.contains(right)) else {
            return slot;
        };
        let end = if later {
            block.steps.last()
        } else {
            block.steps.first()
        };
        end.and_then(|id| self.root().locate(id))
            .map(|(sequence, at)| sequence.target(at + usize::from(later)).slot)
            .unwrap_or(slot)
    }

    fn block_plan(&self) -> Result<Plan, Msg> {
        if self.chosen_block().is_some() {
            return Err(IS_BLOCK);
        }
        let (_, ids) = self.chosen_run()?;
        let [first, .., last] = ids.as_slice() else {
            return Err(TOO_FEW);
        };
        // Steps chosen beside one block go into it.
        let blocks = self.step_blocks();
        let mut inside = blocks
            .iter()
            .filter(|block| block.steps.iter().all(|step| ids.contains(step)));
        if let (Some(block), None) = (inside.next(), inside.next()) {
            return Ok((Some(block.id.clone()), block.name.clone(), ids));
        }
        let title = |id: &Id| {
            let (sequence, at) = self.root().locate(id)?;
            Some(sequence.nodes[at].clone())
        };
        let name = [first, last].map(|id| {
            title(id).map_or_else(String::new, |node| {
                self.localized_title(&node, crate::catalog::Locale::default())
                    .to_owned()
            })
        });
        Ok((None, name.join(" → "), ids))
    }

    /// What the fold keys and commands act on: the chosen block, the chosen step
    /// with others inside it, or the block around the chosen step.
    pub(super) fn fold_target(&self) -> Option<(Fold, bool)> {
        if let Some(block) = self.chosen_block() {
            let folded = self.folded_blocks.contains(&block.id);
            return Some((Fold::Block(block.id), folded));
        }
        let id = self.selected.as_ref()?;
        let (sequence, at) = self.root().locate(id)?;
        if steps_fold::holds_steps(&sequence.nodes[at]) {
            return Some((Fold::Step(id.clone()), self.folded.contains(id)));
        }
        let mut blocks = self.step_blocks().into_iter();
        let block = blocks.find(|block| block.steps.contains(id))?;
        let folded = self.folded_blocks.contains(&block.id);
        Some((Fold::Block(block.id), folded))
    }

    fn set_block(
        &mut self,
        block: Option<Id>,
        name: String,
        steps: Vec<Id>,
    ) -> Result<(), lensweft_editor::workflow::DraftEditError> {
        self.edit_steps(Edit::SetBlock {
            workflow: self.document().id().clone(),
            revision: self.document().revision(),
            block,
            name,
            steps,
        })
    }

    pub(super) fn rename_block(
        &mut self,
        id: &Id,
        name: String,
    ) -> Result<(), lensweft_editor::workflow::DraftEditError> {
        let mut blocks = self.step_blocks().into_iter();
        let steps = blocks
            .find(|block| block.id == *id)
            .map(|block| block.steps);
        self.set_block(Some(id.clone()), name, steps.unwrap_or_default())
    }
}

/// Where a block is drawn.
#[derive(Clone, Copy)]
pub(super) enum BlockFace {
    /// One card on the canvas for all its steps.
    Card { zoom: f32, passed: bool },
    /// The name over its steps on the canvas.
    Name { zoom: f32 },
    /// A row of Steps, folded or not.
    Row,
}

/// A block, its steps, whether it is folded, and the number of its first step.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) block: &'a StepBlock,
    pub(super) steps: &'a [Node],
    pub(super) folded: bool,
    pub(super) ordinal: usize,
}

impl Studio {
    pub(super) fn count_words(&self, count: usize) -> String {
        match (self.locale, count) {
            (Locale::En, 1) => "1 step".into(),
            (Locale::En, _) => format!("{count} steps"),
            (Locale::Vi, _) => format!("{count} bước"),
        }
    }

    /// Why a command on blocks does nothing now.
    pub(super) fn block_reason(&self, cmd: Cmd) -> Option<&'static str> {
        let draft = self.document.editable()?;
        let words = match cmd {
            Cmd::MakeBlock => draft.block_plan().err(),
            Cmd::TakeApart => draft.chosen_block().is_none().then_some(NO_BLOCK),
            _ => None,
        };
        words.map(|words| self.locale.label(words))
    }

    pub(super) fn block_command(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || self.property.is_some() {
            return;
        }
        if let Some(reason) = self.block_reason(cmd) {
            self.set_status(reason, true);
            c.notify();
            return;
        }
        let locale = self.locale;
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if cmd == Cmd::TakeApart {
            let Some(block) = draft.chosen_block() else {
                return;
            };
            let done = draft.set_block(Some(block.id), String::new(), Vec::new());
            let says = locale.label(Msg::Source(
                "Block taken apart, its steps stay · Ctrl+Z to undo",
                "Đã tháo khối, các bước vẫn còn · Ctrl+Z để hoàn tác",
            ));
            self.end_group_edit(done, says.into(), w, c);
            return;
        }
        let Ok((block, name, steps)) = draft.block_plan() else {
            return;
        };
        let name: String = name.chars().take(step_name::LONGEST).collect();
        let new = block.is_none();
        let first = steps[0].clone();
        let done = draft.set_block(block, name, steps);
        let made = done.is_ok();
        if made {
            let mut blocks = draft.step_blocks().into_iter();
            if let Some(block) = blocks.find(|block| block.steps.contains(&first)) {
                draft.choose_block(&block);
                draft.folded_blocks.insert(block.id);
            }
        }
        let says = locale.label(Msg::Source(
            "Steps put together · Ctrl+Z to undo",
            "Đã gom các bước thành khối · Ctrl+Z để hoàn tác",
        ));
        self.end_group_edit(done, says.into(), w, c);
        if made && new {
            // The card is drawn first; the keyboard then goes to its name.
            c.on_next_frame(w, |_, w, c| {
                c.on_next_frame(w, |s, w, c| s.start_step_name(w, c));
            });
        }
    }

    pub(super) fn fold(&mut self, what: &Fold, fold: bool, w: &mut Window, c: &mut Context<Self>) {
        match what {
            Fold::Step(id) => self.fold_step(id, fold, w, c),
            Fold::Block(id) => {
                if self.blocked(c) {
                    return;
                }
                let Some(draft) = self.document.editable_mut() else {
                    return;
                };
                let mut blocks = draft.step_blocks().into_iter();
                let Some(block) = blocks.find(|block| block.id == *id) else {
                    return;
                };
                if fold {
                    draft.folded_blocks.insert(id.clone());
                    draft.choose_block(&block);
                } else {
                    draft.folded_blocks.remove(id);
                }
                self.focus_selection(w, c);
                c.on_next_frame(w, |s, w, c| s.focus_selection(w, c));
                c.notify();
            }
        }
    }

    /// One mark for the steps of a block, or for a folded step and those in it.
    pub(super) fn inside_mark(&self, nodes: &[Node]) -> Option<flowchart_card::RunMark> {
        use in_memory_run::{RunningMark, run_summary::TerminalMark};
        fn collect<'a>(nodes: &'a [Node], out: &mut Vec<&'a Id>) {
            for node in nodes {
                out.push(node.id());
                node.arms().for_each(|(_, nodes)| collect(nodes, out));
            }
        }
        let mut all = Vec::new();
        collect(nodes, &mut all);
        let theme = self.theme();
        let done = nodes
            .iter()
            .filter(|node| matches!(self.running_mark(node.id()), Some(RunningMark::Done)));
        let done = done.count();
        let running = if done == nodes.len() {
            Some(RunningMark::Done)
        } else {
            let marks = all.iter().filter_map(|id| self.running_mark(id));
            let marks: Vec<_> = marks.collect();
            let waits = marks.contains(&RunningMark::Next);
            (!marks.is_empty()).then_some(match waits {
                true => RunningMark::Next,
                false => RunningMark::Now,
            })
        };
        if let Some(mark) = running {
            return Some(flowchart_card::RunMark {
                kind: "node",
                label: mark.label(self.locale),
                glyph: mark.glyph(theme),
                ended: false,
            });
        }
        let marks: Vec<_> = all
            .iter()
            .filter_map(|id| self.run_terminal_mark(id))
            .collect();
        let find = |mark| marks.iter().copied().find(|one| *one == mark);
        let mark = { marks.iter().copied().find(|mark| mark.ended()) }
            .or_else(|| find(TerminalMark::Caught))
            .or_else(|| find(TerminalMark::Completed))
            .or_else(|| find(TerminalMark::NotTaken))?;
        Some(flowchart_card::RunMark {
            kind: "terminal",
            label: mark.label(self.locale),
            glyph: mark.glyph(theme),
            ended: mark.ended(),
        })
    }

    /// Folds and unfolds, on the edge where the line leaves the card. A folded
    /// step says how many others it holds; the card of a block has that inside.
    pub(super) fn fold_tag(
        &self,
        what: Fold,
        (folded, count): (bool, Option<usize>),
        (x, y): (f32, f32),
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        const ROOM: f32 = 96.;
        const TAG: f32 = 18.;
        let id = match &what {
            Fold::Step(id) | Fold::Block(id) => id.as_str(),
        };
        let selector = format!("flowchart-fold-{id}");
        let words = self.locale.label(if folded { UNFOLD } else { FOLD });
        let icon = if folded {
            Icon::Collapsed
        } else {
            Icon::Expanded
        };
        // Between two cards of a row there is only room for the number.
        let across = self
            .document
            .editable()
            .is_some_and(|draft| draft.editor().orientation() == Orientation::Horizontal);
        div()
            .absolute()
            .left(px(x - ROOM / 2.))
            .top(px(y - TAG / 2.))
            .w(px(ROOM))
            .h(px(TAG))
            .flex()
            .justify_center()
            .child(
                button_base(theme, selector.clone())
                    .debug_selector(move || selector)
                    // The card itself holds the keyboard.
                    .tab_stop(false)
                    .h(px(TAG))
                    .min_w(px(TAG))
                    .p_0()
                    .when(count.is_some(), |tag| tag.px(px(6.)))
                    .gap(px(2.))
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(theme.button_edge))
                    .bg(rgb(theme.workspace))
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .aria_label(words)
                    .aria_expanded(!folded)
                    .tooltip(commands::tip(theme, &format!("{words} (Ctrl+.)")))
                    .child(icon.glyph(theme.muted).size(px(12.)))
                    .children(count.map(|count| match across {
                        true => count.to_string(),
                        false => self.count_words(count),
                    }))
                    .on_click(cx.listener(move |studio, _, w, c| {
                        c.stop_propagation();
                        studio.fold(&what, !folded, w, c);
                    })),
            )
            .into_any_element()
    }

    /// The ground of an If, a Try or a loop, or the frame of an open block.
    pub(super) fn frame_under(
        &self,
        draft: &Draft,
        frame: &crate::graph::Frame<'_>,
        folds: &Folds,
        (z, passed): (f32, bool),
        theme: Theme,
    ) -> AnyElement {
        let (x, y, w, h) = (
            frame.origin.0 * z,
            frame.origin.1 * z,
            frame.size.0 * z,
            frame.size.1 * z,
        );
        let ground = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .rounded(px(metrics::DIALOG_RADIUS * z.max(0.5)));
        match frame.under {
            crate::graph::Under::Inside(node) => {
                let selector = format!("flowchart-ground-{}", node.id().as_str());
                let fill = gpui::Hsla::from(rgb(theme.tone(node_family(node)).fill));
                ground
                    .debug_selector(move || selector)
                    .bg(fill.opacity(if passed { 0.2 } else { 0.45 }))
            }
            crate::graph::Under::Block { block, .. } => {
                let block = &folds.blocks[block].0;
                let selector = format!("flowchart-block-{}", block.id.as_str());
                let chosen = draft.chooses(block);
                ground
                    .debug_selector(move || selector)
                    .bg(gpui::Hsla::from(rgb(theme.workspace)).opacity(0.7))
                    .border(px(if chosen { 2. } else { 1. }))
                    .border_color(rgb(if chosen {
                        theme.accent
                    } else {
                        theme.control_outline
                    }))
            }
        }
        .into_any_element()
    }

    /// A block in one of its faces. All of them choose, open, name, drag and
    /// have the menu of its steps.
    pub(super) fn block_face(
        &self,
        draft: &Draft,
        shown: Shown<'_>,
        face: BlockFace,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Shown {
            block,
            steps,
            folded,
            ordinal,
        } = shown;
        let first = &steps[0];
        let count = all_steps(steps);
        let zoom = match face {
            BlockFace::Card { zoom, .. } | BlockFace::Name { zoom } => zoom,
            BlockFace::Row => 1.,
        };
        let row = matches!(face, BlockFace::Row);
        let passed = matches!(face, BlockFace::Card { passed: true, .. });
        let chosen = draft.chooses(block);
        let mark = if folded {
            self.inside_mark(steps)
                .or_else(|| steps.iter().find_map(|node| self.check_mark(node, true)))
        } else {
            None
        };
        let key = if folded {
            format!("node-{}", first.id().as_str())
        } else {
            format!("block-{}", block.id.as_str())
        };
        let (element, control) =
            self.canvas_control(key.clone(), folded.then_some(first.id()), theme, cx);
        let element = self.reorder_source(element, first, &block.name, theme, cx);
        let words = self.count_words(count);
        let mut aloud = match self.locale {
            Locale::En => format!("Block {}. {words}", block.name),
            Locale::Vi => format!("Khối {}. {words}", block.name),
        };
        if let Some(mark) = mark {
            aloud.push_str(". ");
            aloud.push_str(mark.label);
        }
        let painted = DraftPin::for_draft(&self.document_session, draft);
        let view = draft.view;
        let first_id = first.id().clone();
        let held = block.clone();
        let menu_block = block.clone();
        let menu_step = first.id().clone();
        let clicked = block.clone();
        let naming = self.block_name_input(&block.id, cx);
        let writes = naming.is_some();
        let name_of = block.id.clone();
        let name_id = format!("block-name-{}", block.id.as_str());
        let name = naming.unwrap_or_else(|| {
            div()
                .id(name_id.clone())
                .debug_selector(move || name_id)
                .font_weight(FontWeight::SEMIBOLD)
                .min_w_0()
                .when(row, |name| name.max_w(gpui::relative(0.6)))
                .truncate()
                .child(block.name.clone())
                .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
                    if event.click_count() == 2 {
                        c.stop_propagation();
                        s.name_block(&name_of, w, c);
                    }
                }))
                .into_any_element()
        });
        let kinds = move |side: f32| {
            div()
                .flex()
                .flex_none()
                .gap(px(3. * zoom))
                .children(steps.iter().take(5).map(|node| {
                    let tone = theme.tone(node_family(node));
                    div()
                        .size(px(side))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(px(metrics::CHIP_RADIUS * zoom))
                        .bg(rgb(tone.fill))
                        .child(node_icon(node).glyph(tone.ink).size(px(side * 0.7)))
                }))
        };
        let caption = flowchart_paint::caption_size(metrics::CAPTION, zoom);
        let fold_id = Fold::Block(block.id.clone());
        let chevron = {
            let selector = format!("block-fold-{}", block.id.as_str());
            let words = self.locale.label(if folded { UNFOLD } else { FOLD });
            let icon = if folded {
                Icon::Collapsed
            } else {
                Icon::Expanded
            };
            button_base(theme, selector.clone())
                .debug_selector(move || selector)
                .tab_stop(false)
                .flex_none()
                .size(px(20. * zoom.max(0.75)))
                .p_0()
                .justify_center()
                .aria_label(words)
                .aria_expanded(!folded)
                .tooltip(commands::tip(theme, &format!("{words} (Ctrl+.)")))
                .child(icon.glyph(theme.muted).size(px(14. * zoom.max(0.75))))
                .on_click(cx.listener(move |s, _, w, c| {
                    c.stop_propagation();
                    s.fold(&fold_id, !folded, w, c);
                }))
        };
        let size = px(16. * zoom.max(0.75));
        let icon = Icon::Block.glyph(theme.ink).size(size);
        let element = element
            .aria_label(aloud)
            .aria_selected(chosen)
            .aria_expanded(!folded)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, event: &gpui::MouseDownEvent, _, c| {
                    // Dragged or not, the block goes as a whole.
                    if s.blocked(c) || event.modifiers.control || event.modifiers.shift {
                        return;
                    }
                    let Some(draft) = s.document.editable_mut() else {
                        return;
                    };
                    if !held.steps.iter().all(|step| draft.step_selected(step)) {
                        draft.choose_block(&held);
                        c.notify();
                    }
                    s.reorder_takes_selection();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, event: &gpui::MouseDownEvent, w, c| {
                    c.stop_propagation();
                    if s.blocked(c) {
                        return;
                    }
                    if let Some(draft) = s.document.editable_mut()
                        && !draft.step_selected(&menu_step)
                    {
                        draft.choose_block(&menu_block);
                    }
                    s.open_node_menu(Some((&menu_step, event.position)), w, c);
                }),
            )
            .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
                let mods = event.modifiers();
                let plain = !mods.control && !mods.shift;
                let was = s.document.editable().is_some_and(|d| d.chooses(&clicked));
                let opens = match event {
                    gpui::ClickEvent::Mouse(click) => click.down.click_count == 2,
                    _ => was,
                };
                if folded {
                    let card = (&first_id, view, &painted, &control.focus);
                    s.select_painted_card(mods, card, w, c);
                } else if !s.blocked(c) && s.property.is_none() {
                    if let Some(draft) = s.document.editable_mut() {
                        draft.choose_block(&clicked);
                    }
                    c.notify();
                }
                if opens && plain {
                    s.fold(&Fold::Block(clicked.id.clone()), !folded, w, c);
                }
            }))
            .w_full()
            .min_w_0();
        let tip = SharedString::from(format!("{} · {words}", block.name));
        let element = element.tooltip(commands::tip(theme, &tip));
        match face {
            BlockFace::Card { .. } => {
                let sheet = move |n: f32| {
                    div()
                        .absolute()
                        .left(px(6. * n * zoom))
                        .right(px(6. * n * zoom))
                        .bottom(px(-4. * n * zoom - 1.))
                        .h(px(4. * zoom))
                        .bg(rgb(theme.node))
                        .border_b_1()
                        .border_l_1()
                        .border_r_1()
                        .border_color(rgb(theme.border))
                        .rounded_b(px(metrics::CHIP_RADIUS * zoom))
                };
                let progress = self.block_progress(steps).unwrap_or(words);
                let last = ordinal + count - 1;
                let numbers = if last > ordinal {
                    format!("{ordinal}–{last}")
                } else {
                    ordinal.to_string()
                };
                let detailed = flowchart_paint::show_detail(zoom);
                let element = element
                    .h_full()
                    .px(px(10. * zoom))
                    .gap(px(10. * zoom))
                    .text_size(px(flowchart_paint::title_size(metrics::BODY, zoom)))
                    .line_height(px(18. * zoom.max(0.85)))
                    .child(sheet(2.))
                    .child(sheet(1.))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(34. * zoom.max(0.6)))
                            .rounded(px(metrics::CARD_RADIUS * zoom))
                            .bg(rgb(theme.selection))
                            .when(passed, |tile| tile.opacity(0.4))
                            .child(icon),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3. * zoom))
                            .when(passed, |text| text.opacity(0.7))
                            .child(
                                div()
                                    .min_w_0()
                                    .when(self.choices.numbers && !writes, |name| {
                                        name.pr(px(numbers.len() as f32 * 7. + 6.))
                                    })
                                    .child(name),
                            )
                            .when(detailed && !writes, |text| {
                                text.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6. * zoom))
                                        .min_w_0()
                                        .child(kinds(16. * zoom))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(caption))
                                                .text_color(rgb(theme.muted))
                                                .child(progress),
                                        ),
                                )
                            }),
                    )
                    .when(self.choices.numbers && detailed, |card| {
                        card.child(
                            div()
                                .absolute()
                                .top(px(5. * zoom))
                                .right(px(6. * zoom))
                                .px(px(5. * zoom))
                                .rounded(px(metrics::CHIP_RADIUS * zoom))
                                .bg(rgb(theme.hover))
                                .text_size(px(flowchart_paint::caption_size(11., zoom)))
                                .line_height(px(14. * zoom.max(0.85)))
                                .text_color(rgb(theme.muted))
                                .child(numbers),
                        )
                    });
                let element = flowchart_card::base(element, zoom, theme);
                let mark = mark.filter(|_| !passed);
                flowchart_card::state(element, first.id().as_str(), chosen, mark, zoom, theme)
                    .into_any_element()
            }
            BlockFace::Name { .. } => element
                .h_full()
                .border_color(gpui::transparent_black())
                .bg(gpui::transparent_black())
                .px(px(6. * zoom))
                .gap(px(6. * zoom))
                .text_size(px(caption))
                .line_height(px(16. * zoom.max(0.85)))
                .child(chevron)
                .child(div().flex_1().min_w_0().child(name))
                .when(!writes && flowchart_paint::show_detail(zoom), |title| {
                    title.child(
                        div()
                            .flex_none()
                            .text_color(rgb(theme.muted))
                            .child(count.to_string()),
                    )
                })
                .into_any_element(),
            BlockFace::Row => element
                .h(px(self.step_row_height()))
                .px(px(10.))
                .pr(px(30.))
                .gap(px(8.))
                .text_size(px(metrics::BODY))
                .when(chosen, |row| row.bg(rgb(theme.selection)))
                .child(chevron)
                .child(icon)
                .child(name)
                .when(!writes, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(words),
                    )
                    .when(folded, |row| row.child(kinds(20.)))
                })
                .children(mark.map(|mark| mark.view(first.id().as_str(), 1., theme)))
                .into_any_element(),
        }
    }

    /// While a run is on, how far it came in a folded block.
    fn block_progress(&self, steps: &[Node]) -> Option<String> {
        use in_memory_run::RunningMark;
        let marks = steps.iter().map(|node| self.running_mark(node.id()));
        let done = { marks.clone() }.filter(|mark| matches!(mark, Some(RunningMark::Done)));
        let done = done.count();
        marks.flatten().next()?;
        Some(match self.locale {
            Locale::En => format!("{done} of {} done", steps.len()),
            Locale::Vi => format!("Xong {done}/{}", steps.len()),
        })
    }

    fn name_block(&mut self, id: &Id, w: &mut Window, c: &mut Context<Self>) {
        if let Some(draft) = self.document.editable_mut() {
            let mut blocks = draft.step_blocks().into_iter();
            if let Some(block) = blocks.find(|block| block.id == *id) {
                draft.choose_block(&block);
            }
        }
        self.start_step_name(w, c);
    }

    /// What Properties offers for a chosen block, or for steps that can be one.
    pub(super) fn block_section(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        use crate::ui::parts::{Button, Density, Parts};
        let parts = Parts::new(theme, Density::Compact);
        let press = |id: &'static str, cmd: Cmd, words: Msg, icon: Icon| {
            let tip = format!("{} ({})", self.locale.label(words), cmd.shortcut());
            parts
                .button(id, Button::Secondary, self.locale.label(words), Some(icon))
                .debug_selector(move || id.into())
                .tooltip(commands::tip(theme, &tip))
                .on_click(cx.listener(move |s, _, w, c| s.execute(cmd, w, c)))
        };
        let Some(block) = draft.chosen_block() else {
            let ready = draft.block_plan().is_ok();
            let words = Msg::Source("Put together in a block", "Gom thành khối");
            let made = self.subflow_offer(draft, theme, cx);
            return (ready || made.is_some()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .when(ready, |row| {
                                row.child(press("block-make", Cmd::MakeBlock, words, Icon::Block))
                            })
                            .children(made),
                    )
                    .children(self.subflow_refusal(draft, theme))
            });
        };
        let folded = draft.folded_blocks.contains(&block.id);
        let nodes = { block.steps.first() }.and_then(|id| self.nodes_of(draft, id, &block));
        let count = nodes.map_or(block.steps.len(), all_steps);
        let (cmd, words, icon) = if folded {
            (Cmd::Unfold, UNFOLD, Icon::UnfoldAll)
        } else {
            (Cmd::Fold, FOLD, Icon::FoldAll)
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::Block.glyph(theme.ink).size(px(18.)))
                        .child(
                            div()
                                .id("block-heading")
                                .debug_selector(|| "block-heading".into())
                                .role(Role::Heading)
                                .aria_level(2)
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(block.name.clone()),
                        ),
                )
                .child(parts.caption(self.count_words(count)))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(press("block-open", cmd, words, icon))
                        .child(press(
                            "block-rename",
                            Cmd::RenameStep,
                            Msg::Source("Rename", "Đổi tên"),
                            Icon::Edit,
                        ))
                        .child(press(
                            "block-apart",
                            Cmd::TakeApart,
                            Msg::Source("Take apart", "Tháo khối"),
                            Icon::Split,
                        ))
                        .children(self.subflow_offer(draft, theme, cx)),
                )
                .children(self.subflow_refusal(draft, theme)),
        )
    }

    fn nodes_of<'a>(&self, draft: &'a Draft, first: &Id, block: &StepBlock) -> Option<&'a [Node]> {
        let (sequence, at) = draft.root().locate(first)?;
        sequence.nodes.get(at..at + block.steps.len())
    }
}

pub(super) const FOLD: Msg = Msg::Source("Fold", "Gập lại");
pub(super) const UNFOLD: Msg = Msg::Source("Unfold", "Mở ra");

/// The blocks that were not there before, such as copies.
pub(super) fn new_blocks(before: &HashSet<Id>, draft: &Draft) -> Vec<Id> {
    let blocks = draft.step_blocks().into_iter().map(|block| block.id);
    blocks.filter(|id| !before.contains(id)).collect()
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "step_blocks_test.rs"]
mod tests;
