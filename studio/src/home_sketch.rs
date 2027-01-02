//! The small picture of a workflow: its steps as the canvas has them, from left
//! to right, and on the same line how the last run went. It holds only what is
//! drawn, so it can be made away from the window.
use super::*;
use crate::style::Family;
use gpui::{BoxShadow, Hsla, PathBuilder, canvas, fill};
use lensweft_editor::workflow::typed_join::saved_compare;
use lensweft_runtime::runtime_v1::{CompareColumnKind, CompareColumnPlace};

/// One step, and the ways that leave it for a time.
#[derive(Clone, PartialEq)]
pub(in crate::studio) struct Bead {
    pub(super) icon: Icon,
    pub(super) drawing: Option<(&'static str, u32)>,
    pub(super) family: Family,
    pub(super) name: String,
    /// The columns that it names itself, in its own order.
    columns: Vec<Option<String>>,
    /// Compare keeps match then value columns for each side.
    compare_matches: Option<usize>,
    /// Its place in the workflow, from 1, as in the list of steps.
    pub(in crate::studio) number: u32,
    /// The last step inside it, or itself.
    last: u32,
    pub(in crate::studio) ways: Vec<Vec<Bead>>,
    loops: bool,
    /// Not one step: this many of them, for which there is no room.
    pub(in crate::studio) folded: u32,
}

#[derive(Clone, Default)]
pub(in crate::studio) struct Sketch {
    pub(in crate::studio) beads: Vec<Bead>,
    pub(in crate::studio) steps: u32,
}

impl Sketch {
    pub(in crate::studio) fn of(body: &[Node], name: &dyn Fn(&Node) -> String) -> Self {
        let mut steps = 0;
        let beads = Self::beads(body, name, &mut steps);
        Self { beads, steps }
    }

    pub(in crate::studio) fn of_draft(draft: &Draft, locale: Locale) -> Self {
        let name = |node: &Node| draft.localized_title(node, locale).to_owned();
        Self::of(draft.document().body(), &name)
    }

    pub(in crate::studio) fn name_of(&self, number: u32) -> Option<&str> {
        self.bead(number).map(|bead| bead.name.as_str())
    }

    /// The column at this place of a step, from 0.
    pub(in crate::studio) fn column_of(&self, number: u32, place: usize) -> Option<&str> {
        self.bead(number)?.columns.get(place)?.as_deref()
    }

    pub(super) fn compare_column_of(&self, number: u32, place: CompareColumnPlace) -> Option<&str> {
        let bead = self.bead(number)?;
        let matches = bead.compare_matches?;
        let per_side = bead.columns.len() / 2;
        let (start, count) = match place.kind {
            CompareColumnKind::Match => (0, matches),
            CompareColumnKind::Value => (matches, per_side - matches),
        };
        let offset = start + place.side as usize * per_side;
        (place.index < count)
            .then(|| self.column_of(number, offset + place.index))
            .flatten()
    }

    /// The step at this place, from 1.
    fn bead(&self, number: u32) -> Option<&Bead> {
        fn find(beads: &[Bead], number: u32) -> Option<&Bead> {
            let bead = beads.iter().find(|bead| bead.last >= number)?;
            if bead.number == number {
                return Some(bead);
            }
            bead.ways.iter().find_map(|way| find(way, number))
        }
        find(&self.beads, number)
    }

    fn beads(body: &[Node], name: &dyn Fn(&Node) -> String, steps: &mut u32) -> Vec<Bead> {
        let one = |node: &Node| {
            *steps += 1;
            let number = *steps;
            let ways = (node.arms())
                .map(|(_, body)| Self::beads(body, name, steps))
                .collect();
            let (columns, compare_matches) = columns_of(node);
            Bead {
                drawing: match node {
                    Node::Action { action, .. } => {
                        crate::catalog::drawings::find(action.id(), action.version())
                            .map(|d| (d.id, d.version))
                    }
                    Node::If { .. } | Node::IfV2 { .. } => Some(("control.if", 1)),
                    Node::ForEach { .. } => Some(("control.for_each", 1)),
                    Node::Try { .. } => Some(("control.try", 1)),
                    Node::Control { kind, .. } => Some((kind.catalog_id(), 1)),
                    Node::Call { .. } => None,
                },
                icon: node_icon(node),
                family: node_family(node),
                name: name(node),
                columns,
                compare_matches,
                number,
                last: *steps,
                ways,
                loops: matches!(node, Node::ForEach { .. }),
                folded: 0,
            }
        };
        body.iter().map(one).collect()
    }
}

fn columns_of(node: &Node) -> (Vec<Option<String>>, Option<usize>) {
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = node
    else {
        return (Vec::new(), None);
    };
    if let Some(compare) = saved_compare(step) {
        let columns = compare.references().into_iter().flatten();
        return (
            columns
                .map(|column| column.saved_name().map(str::to_owned))
                .collect(),
            Some(compare.pairs.len()),
        );
    }
    let names = tabular_authoring::saved::names_of(step).into_iter();
    (names.map(|(_, name)| Some(name)).collect(), None)
}

/// The steps of this body and those inside them, in the order of their numbers.
pub(super) fn steps_of(body: &[Node]) -> Vec<Id> {
    fn walk(body: &[Node], all: &mut Vec<Id>) {
        for node in body {
            all.push(node.id().clone());
            node.arms().for_each(|(_, body)| walk(body, all));
        }
    }
    let mut all = Vec::new();
    walk(body, &mut all);
    all
}

/// How the last run went, for the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::studio) enum Went {
    #[default]
    Unknown,
    Through,
    /// It ended at this step, and none after it ran.
    To(u32),
}

#[derive(Clone, Copy)]
pub(in crate::studio) struct Scale {
    pub(in crate::studio) tile: f32,
    pub(in crate::studio) gap: f32,
    /// Between the middles of two ways.
    pub(in crate::studio) lane: f32,
    /// How high the steps may be, without their names.
    pub(in crate::studio) high: f32,
    pub(in crate::studio) names: bool,
    /// With the dot of a start. Without it the line comes from what is there.
    pub(in crate::studio) dot: bool,
    /// The line goes on, to what the steps gave.
    pub(in crate::studio) on: bool,
    /// Only the steps: no line comes to the first one.
    pub(in crate::studio) bare: bool,
}

/// Two lines under a step.
pub(in crate::studio) const NAMES: f32 = 34.;

impl Scale {
    pub(in crate::studio) const SMALL: Self = Self {
        tile: 28.,
        gap: 22.,
        lane: 36.,
        high: 64.,
        names: false,
        dot: true,
        on: false,
        bare: false,
    };
    pub(in crate::studio) const LARGE: Self = Self {
        tile: 44.,
        gap: 62.,
        lane: 58.,
        high: 104.,
        names: true,
        dot: true,
        on: false,
        bare: false,
    };

    /// For a window that is not high.
    pub(in crate::studio) fn low(self) -> Self {
        let (tile, lane) = if self.names { (40., 46.) } else { (26., 32.) };
        Self {
            tile,
            lane,
            high: tile + lane,
            ..self
        }
    }

    /// What the whole picture takes, whatever is in it.
    pub(in crate::studio) fn height(self) -> f32 {
        self.high + if self.names { NAMES } else { 0. }
    }

    fn fold(self) -> f32 {
        if self.names { 40. } else { 26. }
    }

    /// The room of a loop goes a little beyond its steps.
    fn pad(self) -> f32 {
        self.tile * 0.3
    }
}

const DOT: f32 = 5.;

/// Its corners, the step before it and the family that colours it.
type Line = (Vec<(f32, f32)>, u32, Family);

#[derive(Default)]
struct Drawn {
    tiles: Vec<(f32, f32, Bead, bool)>,
    lines: Vec<Line>,
    rooms: Vec<(f32, f32, f32, f32)>,
}

impl Scale {
    fn extent(self, beads: &[Bead]) -> (f32, f32) {
        let mut wide = 0.;
        let mut high = self.tile;
        for (at, bead) in beads.iter().enumerate() {
            let (w, h) = self.bead(bead);
            wide += w + if at > 0 { self.gap } else { 0. };
            high = high.max(h);
        }
        (wide, high)
    }

    fn bead(self, bead: &Bead) -> (f32, f32) {
        if bead.folded > 0 {
            return (self.fold(), self.tile);
        }
        if bead.ways.iter().all(Vec::is_empty) {
            return (self.tile, self.tile);
        }
        let ways: Vec<_> = bead.ways.iter().map(|way| self.extent(way)).collect();
        let inner = ways.iter().fold(0f32, |most, way| most.max(way.0));
        if bead.loops {
            let pad = self.pad();
            return (
                self.tile + self.gap * 0.7 + inner + pad * 2.,
                ways[0].1 + pad * 2.,
            );
        }
        let high = ways.iter().map(|way| way.1.max(self.tile)).sum::<f32>()
            + (ways.len() - 1) as f32 * (self.lane - self.tile);
        (self.tile + self.gap * 2. + inner, high)
    }

    fn put(
        self,
        beads: &[Bead],
        mut x: f32,
        y: f32,
        before: Option<(f32, u32, Family)>,
        nested: bool,
        out: &mut Drawn,
    ) {
        let half = self.tile / 2.;
        let mut before = before;
        for bead in beads {
            if let Some((from, number, family)) = before {
                out.lines.push((vec![(from, y), (x, y)], number, family));
            }
            out.tiles.push((x, y - half, bead.clone(), nested));
            let (wide, high) = self.bead(bead);
            let right = x + self.tile;
            let mut last = (bead.last, bead.family);
            if bead.folded == 0 && wide > self.tile {
                if bead.loops {
                    let pad = self.pad();
                    let room = right + self.gap * 0.7;
                    out.lines
                        .push((vec![(right, y), (room, y)], bead.number, bead.family));
                    out.rooms.push((room, y - high / 2., x + wide - room, high));
                    // On the main line it has the place for names too.
                    self.put(&bead.ways[0], room + pad, y, None, nested, out);
                } else {
                    let inner = wide - self.tile - self.gap * 2.;
                    let mut top = y - high / 2.;
                    for way in &bead.ways {
                        let (w, h) = self.extent(way);
                        let lane = top + h / 2.;
                        let start = right + self.gap;
                        let fork = [
                            (right, y),
                            (right + self.gap / 2., y),
                            (right + self.gap / 2., lane),
                            (start, lane),
                        ];
                        out.lines.push((fork.to_vec(), bead.number, bead.family));
                        self.put(way, start, lane, None, true, out);
                        let from = way
                            .last()
                            .map_or((start, bead.number, bead.family), |bead| {
                                (start + w, bead.last, bead.family)
                            });
                        let end = start + inner + self.gap;
                        let back = [
                            (from.0, lane),
                            (end - self.gap / 2., lane),
                            (end - self.gap / 2., y),
                            (end, y),
                        ];
                        out.lines.push((back.to_vec(), from.1, from.2));
                        top += h + self.lane - self.tile;
                    }
                    last = (bead.last, Family::Logic);
                }
            }
            x += wide;
            before = Some((x, last.0, last.1));
            x += self.gap;
        }
    }
}

#[cfg(test)]
impl Scale {
    /// The steps that have their names under them.
    pub(in crate::studio) fn named(self, beads: &[Bead]) -> Vec<String> {
        let mut out = Drawn::default();
        self.put(beads, 0., 0., None, false, &mut out);
        { out.tiles.into_iter() }
            .filter(|(.., nested)| self.names && !nested)
            .map(|(_, _, bead, _)| bead.name)
            .collect()
    }
}

fn count(beads: &[Bead]) -> u32 {
    let one = |bead: &Bead| match bead.folded {
        0 => 1 + bead.ways.iter().map(|way| count(way)).sum::<u32>(),
        folded => folded,
    };
    beads.iter().map(one).sum()
}

/// A count in the place of these steps.
fn folded(beads: &[Bead]) -> Option<Bead> {
    let (first, last) = (beads.first()?, beads.last()?);
    Some(Bead {
        ways: Vec::new(),
        loops: false,
        folded: count(beads),
        last: last.last,
        ..first.clone()
    })
}

/// A step without its ways, and a count of what they hold. The step where a run
/// stopped stays, and the count is told on both sides of it.
fn closed(bead: &Bead, stopped: u32) -> Vec<Bead> {
    fn find(beads: &[Bead], number: u32) -> Option<&Bead> {
        let bead = beads.iter().find(|bead| bead.last >= number)?;
        if bead.number == number && bead.folded == 0 {
            return Some(bead);
        }
        bead.ways.iter().find_map(|way| find(way, number))
    }
    let alone = |bead: &Bead| Bead {
        ways: Vec::new(),
        loops: false,
        last: bead.number,
        ..bead.clone()
    };
    let some = |from: u32, to: u32| {
        // One step takes no more room than its count.
        let one = { bead.ways.iter() }.find_map(|way| find(way, from));
        match one.filter(|_| from == to) {
            Some(one) => Some(alone(one)),
            None => (from <= to).then(|| Bead {
                number: from,
                last: to,
                folded: to + 1 - from,
                ..alone(bead)
            }),
        }
    };
    let held = (bead.number < stopped && stopped <= bead.last)
        .then(|| { bead.ways.iter() }.find_map(|way| find(way, stopped)))
        .flatten();
    let first = Some(alone(bead));
    match held {
        Some(held) => { first.into_iter() }
            .chain(some(bead.number + 1, stopped - 1))
            .chain([alone(held)])
            .chain(some(stopped + 1, bead.last))
            .collect(),
        None => { first.into_iter() }
            .chain(some(bead.number + 1, bead.last))
            .collect(),
    }
}

impl Scale {
    /// The steps that fit into this room: first the ways inside others go, then
    /// the middle, each with a count. The step where a run stopped never does.
    pub(in crate::studio) fn fit(self, beads: &[Bead], stopped: u32, room: f32) -> Vec<Bead> {
        let mut beads = beads.to_vec();
        while self.extent(&beads).1 > self.high {
            let height = |bead: &Bead| self.bead(bead).1;
            let at = (0..beads.len())
                .max_by(|&a, &b| height(&beads[a]).total_cmp(&height(&beads[b])))
                .expect("it is higher than one step");
            let nested = |bead: &Bead| !bead.ways.iter().all(Vec::is_empty);
            let mut bead = beads[at].clone();
            if bead.ways.iter().flatten().any(nested) {
                for way in &mut bead.ways {
                    *way = { way.iter() }
                        .flat_map(|bead| match nested(bead) {
                            true => closed(bead, stopped),
                            false => vec![bead.clone()],
                        })
                        .collect();
                }
                beads[at] = bead;
            } else {
                beads.splice(at..=at, closed(&bead, stopped));
            }
        }
        // One step with much inside takes at most the half.
        for bead in &mut beads {
            let inner = room * 0.5 - self.tile - self.gap * 2.;
            if bead.ways.iter().any(|way| self.extent(way).0 > inner) {
                for way in &mut bead.ways {
                    *way = self.middle(way, stopped, inner);
                }
            }
        }
        // A step with its count still says that ways part there. Without it, only
        // the count would be left.
        while self.extent(&beads).0 > room {
            let inside = { 0..beads.len() }
                .filter(|&at| beads[at].ways.iter().any(|way| !way.is_empty()))
                .max_by(|&a, &b| self.bead(&beads[a]).0.total_cmp(&self.bead(&beads[b]).0));
            let Some(at) = inside else { break };
            let less = closed(&beads[at], stopped);
            beads.splice(at..=at, less);
        }
        self.middle(&beads, stopped, room)
    }

    fn middle(self, beads: &[Bead], stopped: u32, room: f32) -> Vec<Bead> {
        let all = beads.len();
        if all < 2 || self.extent(beads).0 <= room {
            return beads.to_vec();
        }
        let here = { beads.iter() }.position(|bead| (bead.number..=bead.last).contains(&stopped));
        // What is worth most: where it stopped, both ends, and from there inward.
        let mut worth: Vec<usize> = here.into_iter().collect();
        for step in 0..all {
            let near = here.map(|at| [at.checked_sub(step), Some(at + step)]);
            let ends = [Some(step), Some(all - 1 - step)];
            let next = ends.into_iter().chain(near.into_iter().flatten()).flatten();
            for at in next {
                if at < all && !worth.contains(&at) {
                    worth.push(at);
                }
            }
            // No more than this can fit anyway.
            if worth.len() as f32 * (self.tile + self.gap) > room + self.tile * 4. {
                break;
            }
        }
        for most in (1..=worth.len()).rev() {
            let mut kept = worth[..most].to_vec();
            kept.sort_unstable();
            let mut shown = Vec::new();
            let mut from = 0;
            for at in kept.into_iter().chain([all]) {
                let left_out = &beads[from.min(all)..at];
                match left_out {
                    // One step takes no more than its count.
                    [one] if one.ways.is_empty() => shown.push(one.clone()),
                    more => shown.extend(folded(more)),
                }
                shown.extend(beads.get(at).cloned());
                from = at + 1;
            }
            if most == 1 || self.extent(&shown).0 <= room {
                return shown;
            }
        }
        unreachable!("one step is always kept")
    }
}

/// `room` is how wide it may be. It always takes the same height, so nothing
/// moves when a workflow comes in later than its card.
pub(in crate::studio) fn picture(
    sketch: &Sketch,
    went: Went,
    mut scale: Scale,
    room: f32,
    theme: Theme,
) -> Div {
    let stop = match went {
        Went::To(step) => step,
        _ => 0,
    };
    // The place where it starts, and a line to the first step.
    let begin = if scale.dot { DOT * 2. } else { 0. };
    let around = |scale: Scale| {
        let side = if scale.names {
            (scale.gap - 8.) / 2.
        } else {
            0.
        };
        let tail = match went {
            _ if scale.on => scale.gap,
            Went::Through => scale.gap * 0.7 + 16.,
            _ => side,
        };
        let lead = if scale.bare { 0. } else { scale.gap * 0.7 };
        (begin + lead, side, tail)
    };
    let fits = |scale: Scale| {
        let (lead, _, tail) = around(scale);
        lead + scale.extent(&sketch.beads).0 + tail <= room
    };
    // The steps stand closer before one of them is left out.
    let least = scale.gap * 0.6;
    while scale.gap > least && !fits(scale) {
        scale.gap -= 1.;
    }
    let (lead, side, tail) = around(scale);
    let beads = scale.fit(&sketch.beads, stop, room - lead - tail);
    let half = scale.tile / 2.;
    let wide = scale.extent(&beads).0;
    let middle = scale.high / 2.;
    let mut out = Drawn::default();
    scale.put(
        &beads,
        lead,
        middle,
        (!scale.bare).then_some((begin, 0, Family::Neutral)),
        false,
        &mut out,
    );
    let mut full = lead + wide;
    let last = beads.last().map_or(0, |bead| bead.last);
    let family = beads.last().map_or(Family::Neutral, |bead| bead.family);
    if scale.on {
        out.lines
            .push((vec![(full, middle), (full + tail, middle)], last, family));
        full += tail;
    } else if went == Went::Through && !beads.is_empty() {
        let end = full + scale.gap * 0.7;
        out.lines
            .push((vec![(full, middle), (end, middle)], last, family));
        full = end + 16.;
    }
    let stopped = match went {
        Went::To(step) => step,
        _ => u32::MAX,
    };
    let ink = move |number: u32, family: Family| {
        let color = Hsla::from(rgb(theme.wire(family)));
        if number >= stopped {
            Hsla::from(rgb(theme.grid))
        } else {
            color
        }
    };
    let Drawn {
        tiles,
        lines,
        rooms,
    } = out;
    let through = went == Went::Through && !beads.is_empty();
    let begins = scale.dot && !beads.is_empty();
    // The names hang below the room of a loop that is as low as a step, all of
    // them in one line.
    let hang = { rooms.iter() }
        .filter(|(_, _, _, high)| *high <= scale.tile + scale.pad() * 2. + 1.)
        .fold(8., |_: f32, _| scale.pad() + 4.);
    let width = if scale.names { 2. } else { 1.5 };
    let faint = if scale.names { 0.32 } else { 0.5 };
    let line = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
            for (x, y, w, h) in rooms {
                let tone = Hsla::from(rgb(theme.tone(Family::Logic).fill)).opacity(faint);
                window.paint_quad(
                    fill(Bounds::new(at((x, y)), size(px(w), px(h))), tone)
                        .corner_radii(px(metrics::CONTROL_RADIUS)),
                );
            }
            for (points, number, family) in &lines {
                let line = flowchart_threads::rounded(points, 9.);
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(at(line[0]));
                for &place in &line[1..] {
                    path.line_to(at(place));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink(*number, *family));
                }
            }
            let dot = Bounds::new(at((0., middle - DOT)), size(px(DOT * 2.), px(DOT * 2.)));
            if begins {
                window.paint_quad(fill(dot, rgb(theme.run)).corner_radii(px(DOT)));
            }
        },
    );
    div()
        .relative()
        .flex_none()
        .w(px(full.max(lead + wide + if scale.on { 0. } else { side })))
        .h(px(scale.height()))
        .child(line.absolute().size_full())
        .children(tiles.into_iter().flat_map(move |(x, y, bead, nested)| {
            let passed = bead.number > stopped;
            let here = bead.number == stopped;
            if bead.folded > 0 {
                let count = div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(scale.fold()))
                    .h(px(scale.tile))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(if bead.number > stopped {
                        theme.edge
                    } else {
                        theme.muted
                    }))
                    .child(format!("+{}", bead.folded));
                return [Some(count), None].into_iter().flatten();
            }
            let tone = theme.tone(bead.family);
            let glyph = if scale.names { 20. } else { 14. };
            let tile = div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(scale.tile))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(scale.tile * 0.27))
                .bg(rgb(theme.workspace))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(scale.tile * 0.27))
                        .bg(rgb(if passed { theme.panel } else { tone.fill }))
                        .child(
                            bead.icon
                                .glyph(if passed { theme.edge } else { tone.ink })
                                .size(px(glyph)),
                        ),
                )
                .when(here, |tile| {
                    tile.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), rgb(theme.danger).into())
                            .spread_radius(px(if scale.names { 4. } else { 3. })),
                        BoxShadow::new(px(0.), px(0.), rgb(theme.workspace).into())
                            .spread_radius(px(2.)),
                    ])
                });
            let name = (scale.names && !nested).then(|| {
                let wide = scale.tile + scale.gap - 8.;
                div()
                    .absolute()
                    .left(px(x + half - wide / 2.))
                    .top(px(y + scale.tile + hang))
                    .w(px(wide))
                    .text_center()
                    // Without a card the dots of the ground would run into it.
                    .when(scale.on, |name| name.bg(rgb(theme.ground)))
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(15.))
                    .text_color(rgb(if here {
                        theme.danger
                    } else if passed {
                        theme.edge
                    } else {
                        theme.muted
                    }))
                    .when(here, |name| name.font_weight(FontWeight::SEMIBOLD))
                    .line_clamp(2)
                    .child(bead.name)
            });
            [Some(tile), name].into_iter().flatten()
        }))
        .when(through, |all| {
            all.child(
                div()
                    .absolute()
                    .left(px(full - 16.))
                    .top(px(middle - 8.))
                    .child(Icon::Check.glyph(theme.success)),
            )
        })
}
