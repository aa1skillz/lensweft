//! What a flowchart puts away and what it frames. An If, a Try or a loop lies on
//! a pale ground with its steps, or folds to its own card. Steps that the user
//! put in a block stand in a frame with its name, or fold to one card.

use super::*;
use lensweft_editor::{Id, workflow::StepBlock};
use std::collections::{HashMap, HashSet};

/// What is folded now, and the blocks of the workflow.
#[derive(Default)]
pub struct Folds {
    /// The steps that put away those inside them.
    pub holders: HashSet<Id>,
    /// Each block, and whether it is folded.
    pub blocks: Vec<(StepBlock, bool)>,
    /// What stands before and after a card while a run waits there.
    pub rooms: Vec<Room>,
    /// Where a step stands that is being filled in.
    pub ghost: Option<lensweft_editor::InsertionSlot>,
    /// All cards in this projection reserve the same space for values.
    pub values: bool,
    pub heights: HashMap<Id, f32>,
    starts: HashMap<Id, usize>,
}

/// More of the line at one card of a flowchart that goes down.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub card: Id,
    pub before: f32,
    pub after: f32,
    /// What comes in stands on both sides, so the line itself is quiet.
    pub forked: bool,
}

impl Folds {
    pub fn new(holders: HashSet<Id>, blocks: Vec<(StepBlock, bool)>) -> Self {
        let starts = blocks.iter().enumerate();
        let starts = starts
            .filter_map(|(at, (block, _))| Some((block.steps.first()?.clone(), at)))
            .collect();
        Self {
            holders,
            blocks,
            rooms: Vec::new(),
            ghost: None,
            values: false,
            heights: HashMap::new(),
            starts,
        }
    }

    pub fn ghost_at(&self, target: &Target) -> bool {
        self.ghost.as_ref() == Some(&target.slot)
    }

    pub fn holds(&self, node: &Node) -> bool {
        self.holders.contains(node.id())
    }

    /// The rooms of this card, one after the other: one can still be closing
    /// while the other opens.
    fn room(&self, node: &Node) -> Option<(f32, f32, bool)> {
        let rooms = self.rooms.iter().filter(|room| room.card == *node.id());
        rooms.fold(None, |all, room| {
            let (before, after, forked) = all.unwrap_or_default();
            Some((
                before + room.before,
                after + room.after,
                forked || room.forked,
            ))
        })
    }

    /// The block that starts with this step: its place, its length, folded.
    pub fn starts(&self, node: &Node) -> Option<(usize, usize, bool)> {
        let &at = self.starts.get(node.id())?;
        let (block, folded) = &self.blocks[at];
        Some((at, block.steps.len(), *folded))
    }
}

/// What lies under the steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Under<'a> {
    /// The steps inside this one.
    Inside(&'a Node),
    /// A piece of an open block. In rows it can have several.
    Block { block: usize, first: bool },
}

pub struct Frame<'a> {
    pub origin: Coordinate,
    pub size: Coordinate,
    pub under: Under<'a>,
    pub arm: Option<usize>,
}

/// Where the parts of a frame start in the lists of the graph.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    items: usize,
    segments: usize,
    frames: usize,
}

/// An open block while its steps are laid out.
#[derive(Clone, Copy)]
pub(super) struct Open {
    pub(super) mark: Mark,
    pub(super) block: usize,
    pub(super) first: bool,
    /// The place in the sequence after its last step.
    pub(super) until: usize,
}

impl<'a> Graph<'a> {
    /// Around what a frame holds.
    pub const ROOM: f32 = 10.;
    /// The name of an open block, across and down.
    const NAME: (f32, f32) = (168., 28.);
    /// From the name to the first card.
    const INTO: f32 = 18.;

    pub(super) fn mark(&self) -> Mark {
        Mark {
            items: self.items.len(),
            segments: self.segments.len(),
            frames: self.frames.len(),
        }
    }

    /// Frames all that came since the mark. An outer frame lies before those in
    /// it, so it is painted under them.
    pub(super) fn frame(&mut self, mark: Mark, under: Under<'a>) -> f32 {
        let corner = |(x, y): Coordinate, (w, h): Coordinate| (x, y, x + w, y + h);
        let items = self.items[mark.items..].iter();
        let boxes = items.map(|item| corner(item.origin, item.size));
        let lines = self.segments[mark.segments..].iter().map(|line| {
            let ((a, b), (c, d)) = (line.from, line.to);
            (a.min(c), b.min(d), a.max(c), b.max(d))
        });
        let frames = self.frames[mark.frames..].iter();
        let frames = frames.map(|frame| corner(frame.origin, frame.size));
        let all = boxes.chain(lines).chain(frames);
        let Some((left, top, right, bottom)) =
            all.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        else {
            return 0.;
        };
        let across = Self::ROOM;
        // Along the line the parts keep their own room.
        let (start, end) = match under {
            Under::Inside(_) => (Self::ROOM, 4.),
            Under::Block { first, .. } => (if first { 0. } else { 8. }, 0.),
        };
        let (x, y) = self.xy(start, across);
        let (more_x, more_y) = self.xy(end, across);
        let origin = (left - x, top - y);
        let size = (right + more_x - origin.0, bottom + more_y - origin.1);
        let arm = self.arm;
        self.frames.insert(
            mark.frames,
            Frame {
                origin,
                size,
                under,
                arm,
            },
        );
        origin.1 + size.1
    }

    /// The name of an open block stands on the line before its first card.
    pub(super) fn open_block(&mut self, block: usize, until: usize, p: f32, c: f32) -> (Open, f32) {
        let mark = self.mark();
        let (length, width) = match self.orientation {
            Orientation::Vertical => (Self::NAME.1, self.node_size().1),
            Orientation::Horizontal => Self::NAME,
        };
        self.push(p, c, length, width, Kind::Name(block));
        let card = p + length + Self::INTO;
        self.line(p + length, c, card, c);
        self.arrow(card, c);
        let open = Open {
            mark,
            block,
            first: true,
            until,
        };
        (open, card)
    }

    /// The way into a card where the run waits, past what goes into it.
    pub(super) fn way_in(&mut self, node: &Node, p: f32, c: f32) -> f32 {
        let Some((before, _, forked)) = self.room(node) else {
            return p;
        };
        if before <= 0. {
            return p;
        }
        if forked {
            // The threads of the two tables go in, not the line.
            self.arrows.pop();
        }
        self.line(p, c, p + before, c);
        if let Some(line) = self.segments.last_mut() {
            line.quiet = forked;
        }
        if !forked {
            self.arrow(p + before, c);
        }
        p + before
    }

    pub(super) fn way_out(&mut self, node: &Node, p: f32, c: f32) -> f32 {
        let after = self.room(node).map_or(0., |(_, after, _)| after);
        if after > 0. {
            self.line(p, c, p + after, c);
        }
        p + after
    }

    fn room(&self, node: &Node) -> Option<(f32, f32, bool)> {
        self.folds.room(node)
    }

    /// Ends the frame of a block a little after its last card. Gives the place
    /// where the line goes on, and how far down the frame reaches.
    pub(super) fn close_block(&mut self, open: Open, p: f32, c: f32) -> (f32, f32) {
        let end = p + Self::ROOM;
        self.line(p, c, end, c);
        let (block, first) = (open.block, open.first);
        let bottom = self.frame(open.mark, Under::Block { block, first });
        (end, bottom)
    }

    /// The two lanes that a card opens, unless they are put away.
    pub(super) fn lanes(&self, node: &'a Node) -> Option<(&'a Id, Lane<'a>, Lane<'a>)> {
        fork(node).filter(|_| !self.folds.holds(node))
    }

    pub(super) fn body(&self, node: &'a Node) -> Option<(&'a Id, &'a [Node])> {
        match node {
            Node::ForEach { id, body, .. } if !self.folds.holds(node) => Some((id, body)),
            _ => None,
        }
    }

    /// How much an open block adds before its first card.
    pub(super) const fn name_length() -> f32 {
        Self::NAME.0 + Self::INTO
    }
}
