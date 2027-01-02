use crate::catalog::Msg;
use lensweft_editor::{Branch, Node, Orientation};

#[path = "graph/folds.rs"]
mod folds;
#[path = "graph/rows.rs"]
mod rows;

pub use folds::{Folds, Frame, Room, Under};
use std::rc::Rc;

use crate::model::{CATCH_ARM, Sequence, TRY_ARM, Target};

type Coordinate = (f32, f32);

pub const LOOP_CAPTION: Msg = Msg::Source("Each time", "Mỗi lượt");
pub const LOOP_EXIT_CAPTION: Msg = Msg::Source("When done", "Khi xong");

pub struct Graph<'a> {
    orientation: Orientation,
    pub size: Coordinate,
    pub segments: Vec<Segment<'a>>,
    pub arrows: Vec<Arrow<'a>>,
    /// Where a loop's return line meets the side of its card.
    pub returns: Vec<Arrow<'a>>,
    /// In rows that line comes up from under the card.
    pub rises: Vec<Arrow<'a>>,
    pub items: Vec<Item<'a>>,
    // The step that what is being laid out comes from.
    source: Source<'a>,
    /// Every branch and loop body, an outer one before those inside it.
    pub arms: Vec<Arm<'a>>,
    arm: Option<usize>,
    /// The grounds under the steps, an outer one before those in it.
    pub frames: Vec<Frame<'a>>,
    pub folds: Rc<Folds>,
}

/// A branch or a loop body. What lies in it names it by its place in
/// [`Graph::arms`], so paint can show whether the last run came by.
pub struct Arm<'a> {
    pub steps: Sequence<'a>,
    pub outer: Option<usize>,
}

/// The step a line leaves, so paint can say what flows along it. A branch, a
/// loop body and the line after them come from the step that opened them.
pub type Source<'a> = Option<&'a Node>;

pub struct Segment<'a> {
    pub from: Coordinate,
    pub to: Coordinate,
    pub source: Source<'a>,
    pub arm: Option<usize>,
    /// The way goes beside this piece, so it is only hinted at.
    pub quiet: bool,
    pub between_rows: bool,
}

pub struct Arrow<'a> {
    pub tip: Coordinate,
    pub source: Source<'a>,
    pub arm: Option<usize>,
}

#[derive(Clone)]
pub struct Item<'a> {
    pub origin: Coordinate,
    pub size: Coordinate,
    pub source: Source<'a>,
    pub arm: Option<usize>,
    pub kind: Kind<'a>,
}

#[derive(Clone)]
pub enum Kind<'a> {
    Start,
    End,
    Node(&'a Node, Msg),
    /// A folded block: its steps, and its place in [`Folds::blocks`].
    Block(&'a [Node], usize),
    /// The name of an open block.
    Name(usize),
    Slot(Target),
    /// The step that is being filled in. The workflow does not have it yet.
    Ghost,
    Branch(Msg),
    Join,
}

enum Widths {
    Cached(Vec<(f32, f32)>),
    #[cfg(test)]
    Recursive,
}

/// One of the two lanes that a card opens.
struct Lane<'a> {
    branch: Branch,
    nodes: &'a [Node],
    label: Msg,
}

/// The two lanes beside each other: Then and Else of an If, or the steps of a
/// Try and what it does after an error.
fn fork(node: &Node) -> Option<(&lensweft_editor::Id, Lane<'_>, Lane<'_>)> {
    let lane = |branch, nodes, label| Lane {
        branch,
        nodes,
        label,
    };
    match node {
        Node::If {
            id,
            then_body,
            else_body,
            ..
        }
        | Node::IfV2 {
            id,
            then_body,
            else_body,
            ..
        } => Some((
            id,
            lane(Branch::Then, then_body, Msg::FlowThen),
            lane(Branch::Else, else_body, Msg::FlowElse),
        )),
        Node::Try {
            id,
            body,
            catch_body,
            ..
        } => Some((
            id,
            lane(Branch::Try, body, TRY_ARM),
            lane(Branch::Catch, catch_body, CATCH_ARM),
        )),
        Node::Action { .. } | Node::ForEach { .. } | Node::Control { .. } | Node::Call { .. } => {
            None
        }
    }
}

impl<'a> Graph<'a> {
    /// Move the whole projection, including drop targets and loop returns.
    pub(crate) fn add_margin(&mut self, [left, top, right, bottom]: [f32; 4]) {
        self.size.0 += left + right;
        self.size.1 += top + bottom;
        if left == 0. && top == 0. {
            return;
        }
        let shift = |p: &mut Coordinate| {
            p.0 += left;
            p.1 += top;
        };
        for item in &mut self.items {
            shift(&mut item.origin);
        }
        for frame in &mut self.frames {
            shift(&mut frame.origin);
        }
        for segment in &mut self.segments {
            shift(&mut segment.from);
            shift(&mut segment.to);
        }
        for arrow in self
            .arrows
            .iter_mut()
            .chain(&mut self.returns)
            .chain(&mut self.rises)
        {
            shift(&mut arrow.tip);
        }
    }

    // The place for a new step on the line, with the arrow below it.
    const GAP: f32 = 38.;
    const PLACE: f32 = 28.;
    /// From a card to the middle of the place after it.
    pub const MIDDLE: f32 = Self::GAP / 2.;
    /// The tables of the last step stand above the words of the place after it.
    const LAST_LEAD: f32 = 34.;
    const LAST_LEAD_ACROSS: f32 = 12.;
    pub(super) const LAST_WORDS: f32 = 112.;
    const PAD: f32 = 24.;

    pub fn new(root: Sequence<'a>, orientation: Orientation) -> Self {
        Self::folded(root, orientation, Rc::default())
    }

    pub fn folded(root: Sequence<'a>, orientation: Orientation, folds: Rc<Folds>) -> Self {
        Self::layout(root, orientation, Widths::Cached(Vec::new()), folds)
    }

    fn empty(orientation: Orientation, folds: Rc<Folds>) -> Self {
        Self {
            orientation,
            size: (0., 0.),
            segments: Vec::new(),
            arrows: Vec::new(),
            returns: Vec::new(),
            rises: Vec::new(),
            items: Vec::new(),
            source: None,
            arms: Vec::new(),
            arm: None,
            frames: Vec::new(),
            folds,
        }
    }

    /// Goes into a branch or a loop body and gives its place in `arms`.
    fn enter(&mut self, steps: Sequence<'a>) -> usize {
        let at = self.arms.len();
        self.arms.push(Arm {
            steps,
            outer: self.arm,
        });
        self.arm = Some(at);
        at
    }

    fn layout(
        root: Sequence<'a>,
        orientation: Orientation,
        mut widths: Widths,
        folds: Rc<Folds>,
    ) -> Self {
        let mut graph = Self::empty(orientation, folds);
        let cross_size = match &mut widths {
            Widths::Cached(pairs) => graph.measure(root.nodes, pairs),
            #[cfg(test)]
            Widths::Recursive => graph.lane_width(&root),
        };
        let center = Self::PAD + cross_size / 2.;
        let (terminal_length, terminal_width) = graph.terminal_size();
        graph.push(
            Self::PAD,
            center,
            terminal_length,
            terminal_width,
            Kind::Start,
        );
        let (end, _) = graph.sequence(
            &root,
            Self::PAD + terminal_length,
            center,
            &mut widths,
            false,
        );
        let end = graph.last_gap(end, center);
        graph.arrow(end, center);
        graph.push(end, center, terminal_length, terminal_width, Kind::End);
        graph.size = graph.xy(
            end + terminal_length + Self::PAD,
            cross_size + 2. * Self::PAD,
        );
        graph
    }

    fn sequence(
        &mut self,
        sequence: &Sequence<'a>,
        mut p: f32,
        c: f32,
        widths: &mut Widths,
        upper_arm: bool,
    ) -> (f32, f32) {
        let (length, width) = self.node_size();
        let mut open: Option<folds::Open> = None;
        let mut next = 0;
        while let Some(node) = sequence.nodes.get(next) {
            let (node_length, node_width) = match self.folds.heights.get(node.id()) {
                Some(&height) if self.orientation == Orientation::Vertical => (height, width),
                Some(&height) => (length, height),
                None => (length, width),
            };
            let index = next;
            next += 1;
            if let Some(block) = open.take_if(|block| block.until == index) {
                p = self.close_block(block, p, c).0;
            }
            p = self.gap(sequence.target(index), p, c);
            self.arrow(p, c);
            match self.folds.starts(node) {
                Some((block, length, true)) => {
                    next = index + length;
                    let steps = &sequence.nodes[index..next];
                    self.push(p, c, node_length, node_width, Kind::Block(steps, block));
                    p += node_length;
                    self.source = steps.last();
                    continue;
                }
                Some((block, length, false)) => {
                    let (block, card) = self.open_block(block, index + length, p, c);
                    open = Some(block);
                    p = card;
                }
                None => {}
            }
            p = self.way_in(node, p, c);
            self.push(
                p,
                c,
                node_length,
                node_width,
                Kind::Node(node, sequence.name()),
            );
            p += node_length;
            self.source = Some(node);
            if matches!(node, Node::Action { .. } | Node::Call { .. }) {
                p = self.way_out(node, p, c);
            }
            if let Some((id, first, second)) = self.lanes(node) {
                let then_seq = sequence.branch(id, first.branch, first.nodes);
                let else_seq = sequence.branch(id, second.branch, second.nodes);
                let (then_width, else_width) = match widths {
                    Widths::Cached(pairs) => pairs.pop().expect("one width pair per fork"),
                    #[cfg(test)]
                    Widths::Recursive => (self.lane_width(&then_seq), self.lane_width(&else_seq)),
                };
                let then_c = c - (else_width + Self::PAD) / 2.;
                let else_c = c + (then_width + Self::PAD) / 2.;
                let fork = p + 32.;
                self.line(p, c, fork, c);
                let ground = self.mark();
                let outer = self.arm;
                let then_arm = self.enter(sequence.branch(id, first.branch, first.nodes));
                self.line(fork, then_c, fork, c);
                self.branch_label(fork, then_c, first.label);
                let (then_end, then_exit) = self.sequence(&then_seq, fork, then_c, widths, true);
                let then_source = self.source.replace(node);
                self.arm = outer;
                self.enter(sequence.branch(id, second.branch, second.nodes));
                self.line(fork, c, fork, else_c);
                self.branch_label(fork, else_c, second.label);
                let (else_end, _) = self.sequence(&else_seq, fork, else_c, widths, false);
                let join = then_end.max(else_end) + 8.;
                self.line(else_end, else_c, join, else_c);
                self.source = Some(node);
                self.line(join, c, join, else_c);
                self.arm = Some(then_arm);
                if then_exit < c {
                    self.line(join, then_exit, join, c);
                }
                self.source = then_source;
                self.line(then_end, then_exit, join, then_exit);
                self.arm = outer;
                self.source = Some(node);
                self.push(join - 4., c, 8., 8., Kind::Join);
                self.frame(ground, Under::Inside(node));
                p = join;
            } else if let Some((id, body)) = self.body(node) {
                let body_seq = sequence.branch(id, Branch::Body, body);
                let body_width = match widths {
                    Widths::Cached(pairs) => pairs.pop().expect("one width pair per loop").0,
                    #[cfg(test)]
                    Widths::Recursive => self.lane_width(&body_seq),
                };
                // Down through the body, then back beside it to the loop card.
                let card = p - node_length / 2.;
                let start = p + self.loop_lead();
                self.line(p, c, start, c);
                let ground = self.mark();
                let outer = self.arm;
                self.enter(sequence.branch(id, Branch::Body, body));
                self.branch_label(start, c, LOOP_CAPTION);
                let (end, _) = self.sequence(&body_seq, start, c, widths, false);
                let turn = end + 8.;
                let rail = c - (body_width + Self::PAD) / 2.;
                self.line(end, c, turn, c);
                self.source = Some(node);
                self.line(turn, rail, turn, c);
                self.line(card, rail, turn, rail);
                self.line(card, rail, card, c - node_width / 2.);
                self.returns.push(Arrow {
                    tip: self.xy(card, c - node_width / 2. - 1.),
                    source: self.source,
                    arm: self.arm,
                });
                self.arm = outer;
                self.frame(ground, Under::Inside(node));
                // Completion bypasses the body on the opposite rail. Keep the
                // next insertion slot on this path, outside the loop scope.
                let exit = turn + self.loop_lead();
                let outside = c + (body_width + Self::PAD) / 2.;
                self.line(card, c + node_width / 2., card, outside);
                self.line(card, outside, exit, outside);
                // A final loop on the upper arm can go straight to the
                // join. Keep its insertion target on the same exit rail.
                if upper_arm
                    && self.orientation == Orientation::Horizontal
                    && next == sequence.nodes.len()
                    && open.is_none()
                    && !self.folds.ghost_at(&sequence.target(next))
                {
                    self.branch_label(exit, outside, LOOP_EXIT_CAPTION);
                    return (self.gap(sequence.target(next), exit, outside), outside);
                }
                self.line(exit, outside, exit, c);
                self.branch_label(exit, c, LOOP_EXIT_CAPTION);
                p = exit;
            }
        }
        if let Some(block) = open {
            p = self.close_block(block, p, c).0;
        }
        (self.gap(sequence.target(sequence.nodes.len()), p, c), c)
    }

    fn gap(&mut self, slot: Target, p: f32, c: f32) -> f32 {
        let p = match self.folds.ghost_at(&slot) {
            true => self.ghost(p, c),
            false => p,
        };
        self.place(slot, p, c)
    }

    /// The card of the step to come, and the line into it.
    fn ghost(&mut self, p: f32, c: f32) -> f32 {
        let (length, width) = self.node_size();
        let card = p + Self::GAP;
        self.line(p, c, card, c);
        self.arrow(card, c);
        self.push(card, c, length, width, Kind::Ghost);
        card + length
    }

    fn place(&mut self, slot: Target, p: f32, c: f32) -> f32 {
        self.line(p, c, p + Self::GAP, c);
        let lead = Self::MIDDLE - Self::PLACE / 2.;
        self.push(p + lead, c, Self::PLACE, Self::PLACE, Kind::Slot(slot));
        p + Self::GAP
    }

    /// The gap before End says "Add a step", so it needs room for the words.
    fn last_gap(&mut self, end: f32, c: f32) -> f32 {
        let (lead, length, width) = match self.orientation {
            Orientation::Vertical => (Self::LAST_LEAD, Self::PLACE, Self::LAST_WORDS),
            Orientation::Horizontal => (Self::LAST_LEAD_ACROSS, Self::LAST_WORDS, Self::PLACE),
        };
        let start = end - Self::GAP;
        let Some(slot) = self.items.pop() else {
            return end;
        };
        self.push(start + lead, c, length, width, slot.kind);
        let end = start + lead + length + 16.;
        self.segments.pop();
        self.line(start, c, end, c);
        end
    }

    /// The steps that are laid out in a sequence, each with the room that the
    /// frame of its block takes beside it.
    fn shown<'n>(&self, nodes: &'n [Node]) -> Vec<(&'n Node, bool, f32)> {
        let mut shown = Vec::with_capacity(nodes.len());
        let (mut next, mut until) = (0, 0);
        while let Some(node) = nodes.get(next) {
            let starts = self.folds.starts(node);
            if let Some((_, length, folded)) = starts {
                until = next + length;
                if folded {
                    shown.push((node, true, 0.));
                    next = until;
                    continue;
                }
            }
            let room = if next < until { 2. * Self::ROOM } else { 0. };
            shown.push((node, self.folds.holds(node), room));
            next += 1;
        }
        shown
    }

    // Reverse the layout traversal so each fork can pop its pair before
    // visiting Then and Else. Measuring nodes needs no cloned slot scopes.
    fn measure(&self, nodes: &[Node], widths: &mut Vec<(f32, f32)>) -> f32 {
        let mut width = self.node_size().1;
        for (node, closed, room) in self.shown(nodes).into_iter().rev() {
            let own = if closed {
                self.node_size().1
            } else if let Some((_, first, second)) = fork(node) {
                let right = self.measure(second.nodes, widths);
                let left = self.measure(first.nodes, widths);
                widths.push((left, right));
                left + right + Self::PAD + 2. * Self::ROOM
            } else if let Node::ForEach { body, .. } = node {
                let inner = self.measure(body, widths);
                widths.push((inner, 0.));
                inner + 2. * Self::PAD
            } else {
                self.node_size().1
            };
            width = width.max(own + room);
        }
        width
    }

    #[cfg(test)]
    fn lane_width(&self, sequence: &Sequence<'_>) -> f32 {
        let mut width = self.node_size().1;
        for (node, closed, room) in self.shown(sequence.nodes) {
            let own = if closed {
                self.node_size().1
            } else if let Some((id, first, second)) = fork(node) {
                self.lane_width(&sequence.branch(id, first.branch, first.nodes))
                    + self.lane_width(&sequence.branch(id, second.branch, second.nodes))
                    + Self::PAD
                    + 2. * Self::ROOM
            } else if let Node::ForEach { id, body, .. } = node {
                let inner = self.lane_width(&sequence.branch(id, Branch::Body, body));
                inner + 2. * Self::PAD
            } else {
                self.node_size().1
            };
            width = width.max(own + room);
        }
        width
    }

    /// From the last card to the middle of the last place.
    pub fn last_middle(orientation: Orientation) -> f32 {
        match orientation {
            Orientation::Vertical => Self::LAST_LEAD + Self::PLACE / 2.,
            Orientation::Horizontal => Self::LAST_LEAD_ACROSS + Self::LAST_WORDS / 2.,
        }
    }

    fn branch_label(&mut self, p: f32, c: f32, label: Msg) {
        // Only the corner where the arm leaves the fork. Text keeps a readable
        // size at every zoom, so `flowchart_paint::branch_caption` places it.
        self.items.push(Item {
            origin: self.xy(p, c),
            size: (0., 0.),
            source: self.source,
            arm: self.arm,
            kind: Kind::Branch(label),
        });
    }

    fn card_height(&self) -> f32 {
        if self.folds.values { 104. } else { 60. }
    }

    fn node_size(&self) -> Coordinate {
        match self.orientation {
            Orientation::Vertical => (self.card_height(), 272.),
            Orientation::Horizontal => (216., self.card_height()),
        }
    }

    // Room for the loop caption between the card and the first gap.
    fn loop_lead(&self) -> f32 {
        match self.orientation {
            Orientation::Vertical => 32.,
            Orientation::Horizontal => 96.,
        }
    }

    fn terminal_size(&self) -> Coordinate {
        match self.orientation {
            Orientation::Vertical => (28., 88.),
            Orientation::Horizontal => (80., 28.),
        }
    }

    fn xy(&self, primary: f32, cross: f32) -> Coordinate {
        match self.orientation {
            Orientation::Vertical => (cross, primary),
            Orientation::Horizontal => (primary, cross),
        }
    }

    fn line(&mut self, start_p: f32, start_c: f32, end_p: f32, end_c: f32) {
        let from = self.xy(start_p, start_c);
        let to = self.xy(end_p, end_c);
        self.segments.push(Segment {
            from,
            to,
            source: self.source,
            arm: self.arm,
            quiet: false,
            between_rows: false,
        });
    }

    fn arrow(&mut self, p: f32, c: f32) {
        self.arrows.push(Arrow {
            tip: self.xy(p - 1., c),
            source: self.source,
            arm: self.arm,
        });
    }

    fn push(&mut self, p: f32, c: f32, length: f32, width: f32, kind: Kind<'a>) {
        self.items.push(Item {
            origin: self.xy(p, c - width / 2.),
            size: self.xy(length, width),
            source: self.source,
            arm: self.arm,
            kind,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Draft;

    #[test]
    fn both_layouts_expose_identical_semantic_slots() {
        let draft = Draft::sample();
        let slots = |orientation| {
            Graph::new(draft.root(), orientation)
                .items
                .into_iter()
                .filter_map(|item| match item.kind {
                    Kind::Slot(target) => Some(target.slot),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let vertical = slots(Orientation::Vertical);
        assert_eq!(vertical.len(), 7);
        assert_eq!(vertical, slots(Orientation::Horizontal));
    }

    #[test]
    fn every_line_names_the_step_it_leaves() {
        use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};
        let id = |id: &str| Id::new(id).unwrap();
        let log = |name: &str| Node::Action {
            id: id(name),
            action: lensweft_editor::Action::Log {
                message: "ok".into(),
            },
        };
        let fork = |name: &str, then_body, else_body| Node::If {
            id: id(name),
            condition: true,
            then_body,
            else_body,
        };
        let body = vec![
            log("first"),
            fork(
                "outer",
                vec![fork("inner", vec![log("deep")], vec![])],
                vec![],
            ),
            log("last"),
        ];
        let doc = WorkflowDocument::new(id("lines"), 0, body).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Lines", EditorSession::new(doc)));
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let graph = Graph::new(draft.root(), orientation);
            let name =
                |source: Source| source.map_or("start", |node| node.id().as_str()).to_owned();
            // Into each card in reading order, then into End.
            let arrows = graph.arrows.iter().map(|arrow| name(arrow.source));
            assert_eq!(
                arrows.collect::<Vec<_>>(),
                ["start", "first", "outer", "inner", "outer", "last"]
            );
            let gaps = graph
                .items
                .iter()
                .filter(|item| matches!(item.kind, Kind::Slot(_)))
                .map(|item| name(item.source));
            assert_eq!(
                gaps.collect::<Vec<_>>(),
                // The empty Else of a condition carries that condition.
                [
                    "start", "first", "outer", "inner", "deep", "inner", "inner", "outer", "outer",
                    "last"
                ]
            );
            let joins = graph
                .items
                .iter()
                .filter(|item| matches!(item.kind, Kind::Join))
                .map(|item| name(item.source));
            assert_eq!(joins.collect::<Vec<_>>(), ["inner", "outer"]);
        }
    }

    #[test]
    fn a_branch_owns_its_steps_places_and_lines_in_every_layout() {
        use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};
        let id = |id: &str| Id::new(id).unwrap();
        let log = |name: &str| Node::Action {
            id: id(name),
            action: lensweft_editor::Action::Log {
                message: "ok".into(),
            },
        };
        let fork = |name: &str, then_body, else_body| Node::If {
            id: id(name),
            condition: true,
            then_body,
            else_body,
        };
        let inner = fork("inner", vec![log("deep")], vec![]);
        let body = vec![fork("outer", vec![inner], vec![log("other")]), log("last")];
        let doc = WorkflowDocument::new(id("arms"), 0, body).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Arms", EditorSession::new(doc)));
        for (name, graph) in [
            ("down", Graph::new(draft.root(), Orientation::Vertical)),
            ("line", Graph::new(draft.root(), Orientation::Horizontal)),
            ("rows", Graph::rows(draft.root(), 2000., Rc::default())),
            ("many rows", Graph::rows(draft.root(), 700., Rc::default())),
        ] {
            // The way from the outermost branch to the one that is named.
            let path = |arm: Option<usize>| {
                let mut path = Vec::new();
                let mut next = arm;
                while let Some(at) = next {
                    let step = graph.arms[at].steps.scope.last().unwrap();
                    path.insert(0, format!("{} {:?}", step.parent.as_str(), step.branch));
                    next = graph.arms[at].outer;
                }
                path
            };
            assert_eq!(graph.arms.len(), 4, "{name}");
            for item in &graph.items {
                let scope = match &item.kind {
                    Kind::Slot(target) => &target.slot.scope,
                    Kind::Node(node, _) => {
                        let (steps, _) = draft.root().locate(node.id()).unwrap();
                        let steps = steps
                            .scope
                            .iter()
                            .map(|one| format!("{} {:?}", one.parent.as_str(), one.branch));
                        assert_eq!(path(item.arm), steps.collect::<Vec<_>>(), "{name}");
                        continue;
                    }
                    _ => continue,
                };
                let scope = scope
                    .iter()
                    .map(|one| format!("{} {:?}", one.parent.as_str(), one.branch));
                assert_eq!(path(item.arm), scope.collect::<Vec<_>>(), "{name}");
            }
            // An empty branch has lines of its own as well.
            for arm in 0..graph.arms.len() {
                let lines = graph.segments.iter().filter(|line| line.arm == Some(arm));
                assert!(lines.count() > 0, "{name}: {:?}", path(Some(arm)));
                let labels = graph
                    .items
                    .iter()
                    .filter(|item| item.arm == Some(arm) && matches!(item.kind, Kind::Branch(_)));
                assert_eq!(labels.count(), 1, "{name}");
            }
        }
    }
}

#[cfg(test)]
mod parity;
