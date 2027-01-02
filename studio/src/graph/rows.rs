//! A flowchart that goes left to right and starts a new row at the edge of the
//! canvas, the way text does. The main line runs along the top of a row; what
//! happens otherwise stands under it. A line leaves a row downwards and comes
//! into the next one from above, so it is never longer than the way between.

use super::*;
use std::collections::HashMap;

/// Where one sequence ended, and how far it reaches.
struct End<'a> {
    p: f32,
    c: f32,
    bottom: f32,
    /// The end of the widest row.
    reach: f32,
    leave: Leave<'a>,
}

/// Where a line to the next row starts.
#[derive(Clone, Copy)]
enum Leave<'a> {
    /// Under the last card.
    Card,
    /// Right of a loop, clear of its line back.
    Loop,
    /// Where the lanes of an If meet. The upper lane then comes down to the
    /// lower one: its way there, the dot, and what the lane belongs to.
    Fork {
        way: usize,
        dot: usize,
        low: f32,
        source: Option<&'a Node>,
        arm: Option<usize>,
    },
}

type Measures = HashMap<*const Node, Measure>;

#[derive(Clone, Copy)]
struct Measure {
    length: f32,
    /// Clearance above the card for this step, including its upper lanes.
    headroom: f32,
    /// Clearance that this and later steps in its sequence can need.
    row_headroom: f32,
}

const CARD: f32 = 216.;
/// Between two rows: half above the line across, half under it. The
/// name of a first lane has its room in the lower half at any zoom.
const BETWEEN: f32 = 72.;
/// Between the lanes of an If.
const LANES: f32 = 28.;
/// Wide enough for the name of the first lane before its corner at any zoom.
const FORK: f32 = 64.;
/// At 40%, branch_caption's 15 DIP line and 4 DIP offset reach 17.5
/// units above the card. Leave room for the fixed-width wire as well.
const FORK_HEADROOM: f32 = 22.;
/// At 40%, the lower branch caption's 7 DIP offset and 15 DIP line
/// extend 55 layout units below its anchor.
const LOWER_CAPTION_DEPTH: f32 = 55.;
const TAIL: f32 = 8.;
/// From the body of a loop to its return and completion lines.
const BACK: f32 = 14.;
/// From a loop to the line that leaves it downwards.
const ASIDE: f32 = 20.;
/// Above a completion wire: loop_caption places a 15 DIP line 6 DIP above
/// its anchor at 75% zoom, the lowest zoom at which the caption is shown.
const EXIT_HEADROOM: f32 = 32.;

impl<'a> Graph<'a> {
    /// `width` is the canvas at 100 %. Zooming keeps every step in its row.
    pub fn rows(root: Sequence<'a>, width: f32, folds: Rc<Folds>) -> Self {
        if root.nodes.is_empty() {
            return Self::folded(root, Orientation::Horizontal, folds);
        }
        let mut graph = Self::empty(Orientation::Horizontal, folds);
        let mut measures = Measures::new();
        let (_, headroom) = graph.natural(root.nodes, &mut measures);
        let (long, high) = graph.terminal_size();
        let left = Self::PAD;
        let right = width - Self::PAD;
        // In the middle over the first card, as every line into a row comes.
        let down = left + CARD / 2.;
        let top = Self::PAD + high / 2.;
        graph.push(down - long / 2., top, long, high, Kind::Start);
        let start = Self::PAD + high;
        let first = (start + Self::GAP).max(Self::PAD + headroom);
        graph.line(down, start, down, first);
        graph.push(
            down - Self::PLACE / 2.,
            (start + first) / 2.,
            Self::PLACE,
            Self::PLACE,
            Kind::Slot(root.target(0)),
        );
        graph.down(down, first);
        let mut end = graph.row_steps(
            &root,
            None,
            (left, right),
            first + graph.card_height() / 2.,
            &measures,
            0.,
        );
        let slot = root.target(root.nodes.len());
        let words = Self::LAST_LEAD_ACROSS + Self::LAST_WORDS + 16.;
        if end.p + words + long > right {
            let (x, _) = graph.leave(&mut end, left);
            let from = end.bottom + BETWEEN / 2.;
            let place = from + Self::LAST_LEAD_ACROSS + Self::PLACE / 2.;
            let last = place + Self::PLACE / 2. + 16.;
            graph.line(x, from, x, last);
            let (across, tall) = (Self::LAST_WORDS, Self::PLACE);
            graph.push(x - across / 2., place, across, tall, Kind::Slot(slot));
            graph.down(x, last);
            graph.push(x - long / 2., last + high / 2., long, high, Kind::End);
            end.bottom = last + high;
        } else {
            let after = graph.place(slot, end.p, end.c);
            let after = graph.last_gap(after, end.c);
            graph.arrow(after, end.c);
            graph.push(after, end.c, long, high, Kind::End);
            end.reach = end.reach.max(after + long);
        }
        let reach = end.reach;
        // A line needs less room at the edge than a card, so a full row does
        // not ask for a bar.
        let wide = (reach + Self::PAD).min(width.max(reach + TAIL));
        graph.size = (wide, end.bottom + Self::PAD);
        graph
    }

    /// Lays the steps from `left`. A branch comes in along a line from `from`;
    /// the first step of the workflow has its line from above.
    /// The place after the last step is left to the caller.
    /// A caller's continuation can share the last row of a loop or top lane.
    fn row_steps(
        &mut self,
        steps: &Sequence<'a>,
        from: Option<f32>,
        (left, right): (f32, f32),
        c: f32,
        measures: &Measures,
        continuation_headroom: f32,
    ) -> End<'a> {
        let mut at = End {
            p: from.unwrap_or(left),
            c,
            bottom: c + self.card_height() / 2.,
            reach: from.unwrap_or(left),
            leave: Leave::Card,
        };
        let mut open: Option<folds::Open> = None;
        let mut next = 0;
        while let Some(node) = steps.nodes.get(next) {
            let index = next;
            next += 1;
            let measure = measures[&std::ptr::from_ref(node)];
            if let Some(block) = open.take_if(|block| block.until == index) {
                self.end_block(block, &mut at);
            }
            let ghost = self.folds.ghost_at(&steps.target(index));
            if ghost {
                let into = index > 0 || from.is_some();
                self.ghost_step(&mut at, (left, right), into, steps.target(index));
            }
            if index > 0 || from.is_some() || ghost {
                let first = index == 0 && !ghost;
                if !first && at.p + Self::GAP + measure.length > right {
                    // A frame does not go around the corner: it goes on below.
                    if let Some(block) = &mut open {
                        self.pause_block(*block, &mut at);
                    }
                    self.turn(
                        &mut at,
                        left,
                        steps.target(index),
                        measure.row_headroom.max(continuation_headroom),
                    );
                    if let Some(block) = &mut open {
                        (block.mark, block.first) = (self.mark(), false);
                    }
                } else {
                    at.p = self.place(steps.target(index), at.p, at.c);
                    self.arrow(at.p, at.c);
                }
            }
            match self.folds.starts(node) {
                Some((block, length, true)) => {
                    next = index + length;
                    let steps = &steps.nodes[index..next];
                    self.push(
                        at.p,
                        at.c,
                        CARD,
                        self.card_height(),
                        Kind::Block(steps, block),
                    );
                    at.p += CARD;
                    at.leave = Leave::Card;
                    at.reach = at.reach.max(at.p);
                    self.source = steps.last();
                    continue;
                }
                Some((block, length, false)) => {
                    let (block, card) = self.open_block(block, index + length, at.p, at.c);
                    open = Some(block);
                    at.p = card;
                }
                None => {}
            }
            let card = at.p;
            self.push(
                card,
                at.c,
                CARD,
                self.card_height(),
                Kind::Node(node, steps.name()),
            );
            at.p += CARD;
            at.leave = Leave::Card;
            self.source = Some(node);
            let following =
                continuation_headroom.max(Self::headroom(&steps.nodes[next..], measures));
            if let Some((id, first, second)) = self.lanes(node) {
                let lanes = [
                    steps.branch(id, first.branch, first.nodes),
                    steps.branch(id, second.branch, second.nodes),
                ];
                let fork = at.p + FORK;
                self.line(at.p, at.c, fork, at.c);
                let ground = self.mark();
                let outer = self.arm;
                let one_arm = self.enter(steps.branch(id, first.branch, first.nodes));
                self.branch_label(fork, at.c, first.label);
                let limit = right - Self::GAP - TAIL;
                let one = self.lane(&lanes[0], fork, limit, at.c, measures, following);
                let one_source = self.source.replace(node);
                let low = one.bottom
                    + LANES.max(Self::headroom(lanes[1].nodes, measures))
                    + self.card_height() / 2.;
                self.arm = outer;
                self.enter(steps.branch(id, second.branch, second.nodes));
                self.line(fork, at.c, fork, low);
                self.branch_label(fork, low, second.label);
                let two = self.lane(&lanes[1], fork, limit, low, measures, 0.);
                let join = one.reach.max(two.reach) + TAIL;
                self.line(two.p, two.c, join, two.c);
                self.source = Some(node);
                let way = self.segments.len();
                self.line(join, one.c, join, two.c);
                self.arm = Some(one_arm);
                self.source = one_source;
                self.line(one.p, one.c, join, one.c);
                let leave = Leave::Fork {
                    way,
                    dot: self.items.len(),
                    low: two.c,
                    source: one_source,
                    arm: Some(one_arm),
                };
                self.source = Some(node);
                self.arm = outer;
                self.push(join - 4., one.c, 8., 8., Kind::Join);
                let under = self.frame(ground, Under::Inside(node));
                at = End {
                    p: join,
                    c: one.c,
                    bottom: at
                        .bottom
                        .max(under)
                        .max(two.bottom)
                        .max(low + LOWER_CAPTION_DEPTH),
                    reach: at.reach.max(join),
                    leave,
                };
            } else if let Some((id, body)) = self.body(node) {
                let body = steps.branch(id, Branch::Body, body);
                let start = at.p + self.loop_lead();
                self.line(at.p, at.c, start, at.c);
                let ground = self.mark();
                let outer = self.arm;
                self.enter(steps.branch(id, Branch::Body, body.nodes));
                self.branch_label(start, at.c, LOOP_CAPTION);
                let top = at.c + self.card_height() / 2.;
                let inner = self.lane(
                    &body,
                    start,
                    right - Self::GAP - TAIL - ASIDE,
                    at.c,
                    measures,
                    following,
                );
                let turn = inner.reach + TAIL;
                let back = inner.bottom + BACK;
                self.line(inner.p, inner.c, turn, inner.c);
                self.source = Some(node);
                // Back under the body, and up into the card of the loop.
                let middle = card + CARD / 2.;
                self.line(turn, inner.c, turn, back);
                self.line(middle, back, turn, back);
                self.line(middle, top, middle, back);
                self.rises.push(Arrow {
                    tip: self.xy(middle, top + 1.),
                    source: self.source,
                    arm: self.arm,
                });
                self.arm = outer;
                let under = self.frame(ground, Under::Inside(node));
                // Clear the body's first row, including any nested exits.
                let exit = turn + ASIDE;
                let above = at.c - self.card_height() / 2. - (measure.headroom - EXIT_HEADROOM);
                // The line from the preceding row enters the top centre.
                let out = middle + CARD / 4.;
                self.line(out, at.c - self.card_height() / 2., out, above);
                self.line(out, above, exit, above);
                self.line(exit, above, exit, inner.c);
                self.branch_label(exit, above, LOOP_EXIT_CAPTION);
                at = End {
                    p: exit,
                    c: inner.c,
                    bottom: at.bottom.max(under).max(back),
                    reach: at.reach.max(exit),
                    leave: Leave::Loop,
                };
            }
            at.reach = at.reach.max(at.p);
        }
        if let Some(block) = open {
            self.end_block(block, &mut at);
        }
        let last = steps.target(steps.nodes.len());
        if self.folds.ghost_at(&last) {
            self.ghost_step(&mut at, (left, right), true, last);
        }
        at
    }

    /// The card of a step to come, in this row or at the start of the next one.
    fn ghost_step(
        &mut self,
        at: &mut End<'a>,
        (left, right): (f32, f32),
        into: bool,
        slot: Target,
    ) {
        if into && at.p + Self::GAP + CARD > right && at.p > left + Self::GAP {
            self.turn(at, left, slot, 0.);
        } else if into {
            self.line(at.p, at.c, at.p + Self::GAP, at.c);
            at.p += Self::GAP;
            self.arrow(at.p, at.c);
        }
        self.push(at.p, at.c, CARD, self.card_height(), Kind::Ghost);
        at.p += CARD;
        at.leave = Leave::Card;
        at.reach = at.reach.max(at.p);
        at.bottom = at.bottom.max(at.c + self.card_height() / 2.);
    }

    fn end_block(&mut self, block: folds::Open, at: &mut End<'a>) {
        let (end, bottom) = self.close_block(block, at.p, at.c);
        (at.p, at.bottom) = (end, at.bottom.max(bottom));
        at.reach = at.reach.max(end);
        at.leave = Leave::Loop;
    }

    /// The part of a block on this row, whose last card goes on below.
    fn pause_block(&mut self, open: folds::Open, at: &mut End<'a>) {
        let (block, first) = (open.block, open.first);
        let bottom = self.frame(open.mark, Under::Block { block, first });
        at.bottom = at.bottom.max(bottom);
    }

    /// The steps of a branch or a loop, with the place after the last one.
    fn lane(
        &mut self,
        steps: &Sequence<'a>,
        from: f32,
        right: f32,
        c: f32,
        measures: &Measures,
        continuation_headroom: f32,
    ) -> End<'a> {
        let left = from + Self::GAP;
        let mut end = self.row_steps(
            steps,
            Some(from),
            (left, right),
            c,
            measures,
            continuation_headroom,
        );
        end.p = self.place(steps.target(steps.nodes.len()), end.p, end.c);
        end.reach = end.reach.max(end.p);
        end
    }

    /// Down from the end of a row and into the top of the first card under it.
    fn turn(&mut self, at: &mut End<'a>, left: f32, slot: Target, headroom: f32) {
        let (x, start) = self.leave(at, left);
        let from = at.bottom + BETWEEN / 2.;
        let top = from + (BETWEEN / 2.).max(headroom);
        // On the way down, in the middle of it when that is all of the way.
        let straight = at.p - CARD / 2. == x && matches!(at.leave, Leave::Card);
        let (beside, place) = if straight {
            (x, start + (top - start) / 2.)
        } else {
            (self.leaves_at(at), start + Self::MIDDLE)
        };
        self.push(
            beside - Self::PLACE / 2.,
            place,
            Self::PLACE,
            Self::PLACE,
            Kind::Slot(slot),
        );
        self.line(x, from, x, top);
        self.down(x, top);
        *at = End {
            p: left,
            c: top + self.card_height() / 2.,
            bottom: top + self.card_height(),
            reach: at.reach,
            leave: Leave::Card,
        };
    }

    fn leaves_at(&self, at: &End<'a>) -> f32 {
        match at.leave {
            Leave::Card => at.p - CARD / 2.,
            Leave::Loop => at.p + ASIDE,
            Leave::Fork { .. } => at.p,
        }
    }

    /// Down from the last step and across to the middle of the first card of
    /// the next row. Gives that middle, and the height where the way starts.
    fn leave(&mut self, at: &mut End<'a>, left: f32) -> (f32, f32) {
        let x = self.leaves_at(at);
        let start = match at.leave {
            Leave::Card => at.c + self.card_height() / 2.,
            Leave::Loop => {
                self.line(at.p, at.c, x, at.c);
                at.c
            }
            Leave::Fork {
                way,
                dot,
                low,
                source,
                arm,
            } => {
                if let Some(way) = self.segments.get_mut(way) {
                    (way.source, way.arm) = (source, arm);
                }
                if let Some(dot) = self.items.get_mut(dot) {
                    dot.origin.1 = low - 4.;
                }
                low
            }
        };
        let between = at.bottom + BETWEEN / 2.;
        let middle = left + CARD / 2.;
        self.line(x, start, x, between);
        if x != middle {
            self.line(x, between, middle, between);
            self.segments.last_mut().unwrap().between_rows = true;
        }
        at.reach = at.reach.max(x + Self::PLACE / 2.);
        (middle, start)
    }

    /// The tip of a line that comes from above.
    fn down(&mut self, x: f32, y: f32) {
        self.returns.push(Arrow {
            tip: self.xy(x, y - 1.),
            source: self.source,
            arm: self.arm,
        });
    }

    fn headroom(nodes: &[Node], measures: &Measures) -> f32 {
        nodes
            .first()
            .map_or(0., |node| measures[&std::ptr::from_ref(node)].row_headroom)
    }

    /// Measure each step on one row and reserve space for the highest wire
    /// that could follow a wrap in the sequence.
    fn natural(&self, nodes: &[Node], measures: &mut Measures) -> (f32, f32) {
        let mut whole = Self::GAP;
        let mut row_headroom: f32 = 0.;
        for (node, closed, room) in self.shown(nodes).into_iter().rev() {
            let name = self.folds.starts(node).filter(|(_, _, folded)| !folded);
            let name = name.map_or(0., |_| Self::name_length());
            let (extra, headroom) = if closed {
                (0., 0.)
            } else if let Some((_, first, second)) = fork(node) {
                let (first, upper) = self.natural(first.nodes, measures);
                let (second, _) = self.natural(second.nodes, measures);
                (
                    FORK + first.max(second) + TAIL,
                    FORK_HEADROOM.max(upper + Self::ROOM),
                )
            } else if let Node::ForEach { body, .. } = node {
                let (length, upper) = self.natural(body, measures);
                (
                    self.loop_lead() + length + TAIL + ASIDE,
                    BACK.max(upper) + EXIT_HEADROOM,
                )
            } else {
                (0., 0.)
            };
            let length = CARD + name + room / 2. + extra;
            row_headroom = row_headroom.max(headroom + room / 2.);
            measures.insert(
                std::ptr::from_ref(node),
                Measure {
                    length,
                    headroom,
                    row_headroom,
                },
            );
            whole += Self::GAP + length;
        }
        (whole, row_headroom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Draft;
    use lensweft_editor::{
        Action, Bindings, EditorSession, Id, Input, Retry, Scalar, Scope, Variable,
        WorkflowDocument, workflow::WorkflowDraft,
    };

    fn logs(name: &str, count: usize) -> Vec<Node> {
        (0..count)
            .map(|at| Node::Action {
                id: Id::new(&format!("{name}-{at}")).unwrap(),
                action: Action::Log {
                    message: "ok".into(),
                },
            })
            .collect()
    }

    fn check(name: &str, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
        Node::If {
            id: Id::new(name).unwrap(),
            condition: true,
            then_body,
            else_body,
        }
    }

    fn split() -> Node {
        Node::Action {
            id: Id::new("split").unwrap(),
            action: Action::catalog(
                "text.split",
                1,
                Bindings {
                    inputs: [
                        ("text".into(), Input::Text("a,b".into())),
                        ("delimiter".into(), Input::Text(",".into())),
                    ]
                    .into(),
                    outputs: [("parts".into(), Id::new("parts").unwrap())].into(),
                },
            )
            .unwrap(),
        }
    }

    fn draft(body: Vec<Node>) -> Draft {
        let doc = WorkflowDocument::new(Id::new("rows").unwrap(), 0, body).unwrap();
        Draft::new(WorkflowDraft::new("Rows", EditorSession::new(doc)))
    }

    fn order(graph: &Graph) -> (Vec<String>, Vec<String>) {
        let mut slots = Vec::new();
        let mut steps = Vec::new();
        for item in &graph.items {
            match &item.kind {
                Kind::Slot(target) => slots.push(format!("{:?}", target.slot)),
                Kind::Node(node, _) => steps.push(node.id().as_str().to_owned()),
                _ => {}
            }
        }
        slots.sort();
        (slots, steps)
    }

    /// Nothing covers a card, and no line goes through one.
    fn assert_clear(name: &str, graph: &Graph) {
        let boxes = |cards: bool| {
            graph.items.iter().filter_map(move |item| {
                let card = matches!(item.kind, Kind::Node(..) | Kind::Start | Kind::End);
                (card == cards && !matches!(item.kind, Kind::Join))
                    .then_some((item.origin, item.size))
            })
        };
        let cards: Vec<_> = boxes(true).collect();
        for (at, (a, size)) in cards.iter().enumerate() {
            let covered = |b: &Coordinate, other: &Coordinate| {
                a.0 < b.0 + other.0
                    && b.0 < a.0 + size.0
                    && a.1 < b.1 + other.1
                    && b.1 < a.1 + size.1
            };
            for (b, other) in &cards[at + 1..] {
                assert!(!covered(b, other), "{name}: {a:?} covers {b:?}");
            }
            for (b, other) in boxes(false) {
                assert!(!covered(&b, &other), "{name}: {b:?} is on the card {a:?}");
            }
            for line in &graph.segments {
                let (x, y) = (line.from.0.min(line.to.0), line.from.1.min(line.to.1));
                let (right, below) = (line.from.0.max(line.to.0), line.from.1.max(line.to.1));
                let through = x < a.0 + size.0 - 1.
                    && right > a.0 + 1.
                    && y < a.1 + size.1 - 1.
                    && below > a.1 + 1.;
                assert!(!through, "{name}: a line goes through {a:?}");
            }
            assert!(a.0 >= 0. && a.1 >= 0. && a.0 + size.0 <= graph.size.0);
            assert!(a.1 + size.1 <= graph.size.1, "{name}: {a:?} is below");
        }
    }

    #[test]
    fn loop_completion_bypasses_the_body_and_keeps_the_next_slot_outside() {
        let id = |key: &str| Id::new(key).unwrap();
        let body = vec![
            split(),
            Node::ForEach {
                id: id("each"),
                items: id("parts"),
                item: id("part"),
                cells: vec![],
                body: vec![Node::Try {
                    id: id("attempt"),
                    retry: Retry::ONCE,
                    body: vec![check("if", logs("yes", 3), logs("no", 2))],
                    catch_body: logs("catch", 1),
                }],
            },
            logs("after", 1).remove(0),
        ];
        let vars = [
            ("parts", Scalar::List, Scope::Local),
            ("part", Scalar::Text, Scope::Local),
        ]
        .into_iter()
        .map(|(key, ty, scope)| Variable {
            id: id(key),
            name: key.into(),
            ty,
            scope,
        })
        .collect();
        let doc = WorkflowDocument::with_variables(id("loop"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new(
            "Monthly report",
            EditorSession::new(doc),
        ));
        let down = Graph::new(draft.root(), Orientation::Vertical);
        for graph in [
            Graph::new(draft.root(), Orientation::Horizontal),
            Graph::rows(draft.root(), 640., Rc::default()),
            Graph::rows(draft.root(), 1600., Rc::default()),
            Graph::new(draft.root(), Orientation::Vertical),
        ] {
            assert_eq!(order(&graph), order(&down));
            assert_clear("nested loop", &graph);
            let caption = |name| {
                graph
                    .items
                    .iter()
                    .find(|i| matches!(i.kind, Kind::Branch(label) if label == name))
                    .unwrap()
            };
            assert!(caption(LOOP_CAPTION).arm.is_some());
            assert!(caption(LOOP_EXIT_CAPTION).arm.is_none());
            // In wrapped rows, returns also contains downward row entries.
            // Only the arrow from this loop's own body may return to its card.
            let tips: Vec<_> = graph
                .returns
                .iter()
                .chain(&graph.rises)
                .filter(|tip| {
                    tip.source.is_some_and(|n| n.id().as_str() == "each")
                        && tip.arm == caption(LOOP_CAPTION).arm
                })
                .collect();
            assert_eq!(tips.len(), 1);
            let card = graph
                .items
                .iter()
                .find(
                    |item| matches!(item.kind, Kind::Node(node, _) if node.id().as_str() == "each"),
                )
                .unwrap();
            let ((x, y), (w, h)) = (card.origin, card.size);
            let (tx, ty) = tips[0].tip;
            assert!((x - 1. ..=x + w + 1.).contains(&tx) && (y - 1. ..=y + h + 1.).contains(&ty));
        }
    }

    #[test]
    fn rows_hold_every_step_and_place_without_covering_any() {
        let nested = check(
            "outer",
            [
                logs("a", 5),
                vec![check("inner", logs("b", 6), logs("c", 2))],
            ]
            .concat(),
            logs("d", 7),
        );
        let cases = [
            ("one", logs("s", 1)),
            ("long", logs("s", 30)),
            ("branches", vec![check("only", logs("y", 9), logs("n", 4))]),
            ("empty", vec![check("none", vec![], vec![])]),
            ("mixed", [logs("s", 3), vec![nested], logs("t", 9)].concat()),
        ];
        for (name, body) in cases {
            let draft = draft(body);
            for width in [640., 1000., 1500.] {
                let rows = Graph::rows(draft.root(), width, Rc::default());
                let line = Graph::new(draft.root(), Orientation::Horizontal);
                assert_eq!(order(&rows), order(&line), "{name} {width}");
                assert_clear(name, &rows);
            }
        }
        let sample = Draft::sample();
        assert_clear("sample", &Graph::rows(sample.root(), 1200., Rc::default()));
    }

    #[test]
    fn canvas_direction_values_leave_all_insertion_targets_clear() {
        let sample = Draft::sample();
        let mut folds = Folds::new(Default::default(), vec![]);
        folds.values = true;
        let folds = Rc::new(folds);
        let original = Graph::new(sample.root(), Orientation::Vertical);
        for mut graph in [
            Graph::folded(sample.root(), Orientation::Vertical, folds.clone()),
            Graph::folded(sample.root(), Orientation::Horizontal, folds.clone()),
            Graph::rows(sample.root(), 820., folds),
        ] {
            graph.add_margin([21., 42., 18., 12.]);
            assert_eq!(order(&graph), order(&original));
            assert_clear("with values", &graph);
            for item in &graph.items {
                if matches!(item.kind, Kind::Node(..)) {
                    assert_eq!(item.size.1, 104.);
                }
            }
        }
    }

    #[test]
    fn a_line_to_the_next_row_takes_the_short_way() {
        // One card in a row: straight down, with no line beside the cards.
        let draft = draft(logs("s", 6));
        let rows = Graph::rows(draft.root(), 300., Rc::default());
        let middle = Graph::PAD + CARD / 2.;
        let cards = rows
            .items
            .iter()
            .filter(|i| matches!(i.kind, Kind::Node(..)));
        assert!(cards.map(|card| card.origin.0).all(|x| x == Graph::PAD));
        for line in &rows.segments {
            assert_eq!((line.from.0, line.to.0), (middle, middle));
        }
        // More of them: never past the last card of a row.
        let rows = Graph::rows(draft.root(), 800., Rc::default());
        let edge = |x: f32, card: &Item| x.max(card.origin.0 + card.size.0);
        let edge = rows.items.iter().fold(0., edge);
        assert!((rows.segments.iter()).all(|line| line.from.0.max(line.to.0) <= edge));
    }

    #[test]
    fn plain_steps_never_go_past_the_canvas() {
        let draft = draft(logs("s", 30));
        for width in [640., 1000., 1500.] {
            let rows = Graph::rows(draft.root(), width, Rc::default());
            assert!(rows.size.0 <= width, "{} in {width}", rows.size.0);
            let line = Graph::new(draft.root(), Orientation::Horizontal);
            assert!(rows.size.1 > line.size.1);
        }
    }

    #[test]
    fn a_final_loop_on_the_upper_arm_leaves_by_its_own_rail() {
        let id = |key: &str| Id::new(key).unwrap();
        let each = Node::ForEach {
            id: id("each"),
            items: id("parts"),
            item: id("part"),
            cells: vec![],
            body: logs("log", 2),
        };
        let vars = [("parts", Scalar::List), ("part", Scalar::Text)]
            .into_iter()
            .map(|(key, ty)| Variable {
                id: id(key),
                name: key.into(),
                ty,
                scope: Scope::Local,
            })
            .collect();
        let body = vec![split(), check("check", vec![each], logs("other", 1))];
        let doc = WorkflowDocument::with_variables(id("loop"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Across", EditorSession::new(doc)));
        let graph = Graph::new(draft.root(), Orientation::Horizontal);
        let exit = graph
            .items
            .iter()
            .find(|i| matches!(i.kind, Kind::Branch(LOOP_EXIT_CAPTION)))
            .unwrap();
        let gap = graph
            .items
            .iter()
            .find(|i| matches!(&i.kind, Kind::Slot(t) if t.key() == "insert/check/then/each"))
            .unwrap();
        assert_eq!(gap.origin.1 + gap.size.1 / 2., exit.origin.1);
        assert!(
            graph
                .segments
                .iter()
                .all(|s| s.from.0 != exit.origin.0 || s.from.1 == s.to.1)
        );
        assert_clear("loop at join", &graph);
    }

    #[test]
    fn loop_return_clears_empty_else_caption_at_minimum_zoom() {
        let id = |key: &str| Id::new(key).unwrap();
        let body = vec![
            split(),
            Node::ForEach {
                id: id("each"),
                items: id("parts"),
                item: id("part"),
                cells: vec![],
                body: vec![check("choice", logs("yes", 1), vec![])],
            },
        ];
        let vars = [("parts", Scalar::List), ("part", Scalar::Text)]
            .into_iter()
            .map(|(key, ty)| Variable {
                id: id(key),
                name: key.into(),
                ty,
                scope: Scope::Local,
            })
            .collect();
        let doc = WorkflowDocument::with_variables(id("loop"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Rows", EditorSession::new(doc)));
        for width in [640., 1600.] {
            let graph = Graph::rows(draft.root(), width, Rc::default());
            let (x, y) = graph
                .items
                .iter()
                .find(|item| matches!(item.kind, Kind::Branch(Msg::FlowElse)))
                .unwrap()
                .origin;
            let back = graph
                .segments
                .iter()
                .find(|line| {
                    line.source.is_some_and(|node| node.id().as_str() == "each")
                        && line.from.1 == line.to.1
                        && line.from.1 > y
                        && line.from.0 < x
                        && x < line.to.0
                })
                .unwrap();
            // The caption ends at 22 DIP. Allow 1 DIP for half the stroke
            // and at least 1 DIP of clear space before the wire.
            let wire_center = (back.from.1 - y) * 0.4;
            assert!(
                wire_center >= 24.,
                "width {width}: wire center at {wire_center} DIP"
            );
        }
    }

    #[test]
    fn nested_loop_exits_clear_each_other_and_row_turns() {
        let id = |key: &str| Id::new(key).unwrap();
        let mut vars = vec![Variable {
            id: id("parts"),
            name: "parts".into(),
            ty: Scalar::List,
            scope: Scope::Local,
        }];
        let mut body = vec![check("choice", logs("yes", 1), vec![])];
        for depth in (0..5).rev() {
            let name = format!("item-{depth}");
            let item = id(&name);
            vars.push(Variable {
                id: item.clone(),
                name,
                ty: Scalar::Text,
                scope: Scope::Local,
            });
            body.insert(0, logs(&format!("before-{depth}"), 1).remove(0));
            body = vec![Node::ForEach {
                id: id(&format!("loop-{depth}")),
                items: id("parts"),
                item,
                cells: vec![],
                body,
            }];
        }
        let body = [vec![split()], logs("lead", 1), body].concat();
        let doc = WorkflowDocument::with_variables(id("nested"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Nested loops", EditorSession::new(doc)));
        for (width, wrapped) in [(640., true), (5000., false)] {
            let graph = Graph::rows(draft.root(), width, Rc::default());
            assert_clear("nested loops", &graph);
            let mut cards = graph
                .items
                .iter()
                .rev()
                .filter(|item| matches!(item.kind, Kind::Node(Node::ForEach { .. }, _)))
                .peekable();
            let deepest = cards.peek().unwrap().origin.1;

            for (x, y) in graph.segments.iter().flat_map(|line| [line.from, line.to]) {
                assert!((0. ..=graph.size.0).contains(&x), "width {width}: {x}");
                assert!((0. ..=graph.size.1).contains(&y), "width {width}: {y}");
            }

            let exits: Vec<_> = graph
                .items
                .iter()
                .filter(|item| matches!(item.kind, Kind::Branch(LOOP_EXIT_CAPTION)))
                .collect();
            assert_eq!(exits.len(), 5);
            if !wrapped {
                let then_caption = graph
                    .items
                    .iter()
                    .find(|item| matches!(item.kind, Kind::Branch(Msg::FlowThen)))
                    .unwrap();
                assert!((then_caption.origin.1 - exits[0].origin.1) * 0.4 >= 20.);
            }
            // At 75%, the caption reaches (15 + 6) / 0.75 above the wire.
            let caption_height = 28.;
            for pair in exits.windows(2) {
                assert!(pair[0].origin.1 - pair[1].origin.1 >= caption_height);
            }
            for exit in exits {
                let (x, top) = cards.next().unwrap().origin;
                let (right, y) = exit.origin;
                assert!(y >= caption_height, "width {width}: clipped caption");
                if wrapped {
                    let entry = graph
                        .segments
                        .iter()
                        .find(|line| line.to == (x + CARD / 2., top))
                        .unwrap();
                    assert!(
                        y - caption_height >= entry.from.1,
                        "caption enters prior row"
                    );
                } else {
                    assert_eq!(top, deepest, "wide graph should fit on a single row");
                }
                let wire = graph
                    .segments
                    .iter()
                    .find(|line| line.to == exit.origin && line.from.1 == y)
                    .unwrap();
                let left = wire.from.0;
                for line in graph
                    .segments
                    .iter()
                    .filter(|line| !std::ptr::eq(*line, wire))
                {
                    let ((x, top), (end, bottom)) = (line.from, line.to);
                    let crosses = x == end
                        && left < x
                        && x < right
                        && (top.min(bottom)..=top.max(bottom)).contains(&y);
                    let overlaps =
                        top == y && bottom == y && x.min(end) < right && left < x.max(end);
                    assert!(
                        !crosses && !overlaps,
                        "width {width}: wire at {y} meets {:?}–{:?}",
                        line.from,
                        line.to
                    );
                }
            }
        }
    }
}
