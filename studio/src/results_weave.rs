//! The answer of a comparison as a picture: the two tables are the two edges,
//! and every row is a thread between them. A row that differs has a knot, one
//! without a partner hangs loose. It is made from the places that the engine
//! gave each row, it shows where the table below stands, and a press goes there.
use super::{
    results_compare::{RowState, Strand, Strands},
    *,
};
use crate::style::Yarn;
use gpui::{Hsla, PathBuilder, Pixels, Point, Window};
use std::{cell::Cell, ops::Range, rc::Rc};

/// The band with the names on its edges.
pub(super) const HEIGHT: f32 = 58.;
/// The edges lie in the middle of their names.
pub(super) const EDGE: f32 = 9.;
/// Threads farther apart than this look like single things, not like a cloth.
const WIDEST: f32 = 44.;
/// From here on every thread is drawn. Closer ones are drawn in groups.
const CLOSEST: f32 = 4.;
/// A group: a line and the ground beside it.
const GROUP: f32 = 3.;
/// How far a loose thread reaches.
const LOOSE: f32 = 0.42;
const FADED: f32 = 0.16;

/// What is under one place of the band.
#[derive(Clone, Default)]
struct Group {
    /// Different, only first, only second, same.
    counts: [u32; 4],
    /// The thread that a press here means.
    leads: usize,
}

/// The threads for one width.
pub(super) struct Weave {
    strands: Strands,
    /// The thread of each row of the result.
    of_places: Vec<u32>,
    /// The rows of each table.
    pub(super) sizes: [usize; 2],
    pub(super) hovered: Cell<Option<usize>>,
    /// A key went to the thread of the chosen row, so its words are shown.
    pub(super) told: Cell<bool>,
    groups: RefCell<(u32, Rc<[Group]>)>,
}

pub(super) fn kind(state: RowState) -> usize {
    match state {
        RowState::Different => 0,
        RowState::OnlyFirst => 1,
        RowState::OnlySecond => 2,
        RowState::Same => 3,
    }
}

impl Weave {
    /// `omitted`: the equal rows have no place in the result.
    pub(super) fn new(strands: Strands, omitted: bool) -> Self {
        let size = |side: usize| strands.iter().filter(|s| s.rows[side].is_some()).count();
        // Without the pairs a place in the result is all that is known.
        let sizes = match &strands {
            Strands::Pairs(_) | Strands::Partners(_) => [size(0), size(1)],
            Strands::Rows(rows) => [rows.len(); 2],
        };
        let of_places = { strands.iter().enumerate() }
            .filter(|(_, strand)| !(omitted && strand.state == RowState::Same))
            .filter_map(|(at, _)| u32::try_from(at).ok())
            .collect();
        Self {
            sizes,
            of_places,
            strands,
            hovered: Cell::default(),
            told: Cell::default(),
            groups: RefCell::default(),
        }
    }

    /// Every row of both tables is in it, also the ones that the result leaves
    /// out.
    pub(super) fn is_known(&self) -> bool {
        !matches!(self.strands, Strands::Rows(_))
    }

    fn gap(&self, width: f32) -> f32 {
        (width / self.sizes[0].max(self.sizes[1]).max(1) as f32).min(WIDEST)
    }

    /// How many rows one mark stands for at most. One: each has its thread.
    pub(super) fn grouped(&self, width: f32) -> usize {
        let gap = self.gap(width);
        if gap >= CLOSEST {
            return 1;
        }
        (GROUP / gap.max(f32::EPSILON)).ceil() as usize
    }

    /// Where a thread leaves the first table and where it meets the second.
    fn ends(&self, strand: &Strand, gap: f32) -> [f32; 2] {
        let at = |row: usize| (row as f32 + 0.5) * gap;
        match strand.rows {
            [Some(first), Some(second)] => [at(first), at(second)],
            [Some(row), None] | [None, Some(row)] => [at(row); 2],
            [None, None] => [0.; 2],
        }
    }

    fn groups(&self, width: f32, gap: f32) -> Rc<[Group]> {
        let count = (width / GROUP) as u32;
        let mut kept = self.groups.borrow_mut();
        if kept.0 != count {
            let mut groups = vec![Group::default(); count.max(1) as usize];
            let last = groups.len() - 1;
            for (at, strand) in self.strands.iter().enumerate() {
                let group = &mut groups[((self.ends(&strand, gap)[0] / GROUP) as usize).min(last)];
                let known = group.counts[..3].iter().sum::<u32>() > 0;
                if !known && strand.state != RowState::Same || group.counts == [0; 4] {
                    group.leads = at;
                }
                group.counts[kind(strand.state)] += 1;
            }
            *kept = (count, groups.into());
        }
        Rc::clone(&kept.1)
    }

    /// The thread under the pointer, or the first of note in its group.
    pub(super) fn at(&self, (x, y): (f32, f32), (width, height): (f32, f32)) -> Option<usize> {
        let gap = self.gap(width);
        if gap < CLOSEST {
            let groups = self.groups(width, gap);
            let group = groups.get((x / GROUP).max(0.) as usize)?;
            return (group.counts != [0; 4]).then_some(group.leads);
        }
        let edges = (EDGE, height - EDGE);
        let far = |strand: &Strand| {
            let line = self.line(strand, gap, edges);
            let to = away(&line, (x, y));
            let end = line[line.len() - 1];
            // A loose thread ends on its way. Beyond its end nothing else is
            // in its place, unless a whole thread passes there.
            let beyond = match strand.state {
                RowState::OnlyFirst => y - end.1,
                RowState::OnlySecond => end.1 - y,
                _ => 0.,
            };
            if beyond <= 0. {
                return to;
            }
            let reach = (edges.1 - edges.0) * LOOSE;
            (end.0 - x).abs() + beyond / reach * gap * 0.25
        };
        let layer = |state| LAYERS.iter().position(|of| *of == state);
        let near = { self.strands.iter().enumerate() }
            .map(|(at, strand)| (far(&strand), layer(strand.state), at))
            // Where threads meet, the one that is drawn on top.
            .min_by(|a, b| {
                let above = (b.1, b.2).cmp(&(a.1, a.2));
                let tie = (a.0 - b.0).abs() < 0.01;
                if tie { above } else { a.0.total_cmp(&b.0) }
            })?;
        (near.0 <= gap).then_some(near.2)
    }

    /// The way of a thread as it is drawn. The pointer finds it by the same.
    fn line(&self, strand: &Strand, gap: f32, (top, bottom): (f32, f32)) -> Vec<(f32, f32)> {
        let [first, second] = self.ends(strand, gap);
        let reach = (bottom - top) * LOOSE;
        // It sways a little: nothing holds it at its other end.
        let sway = (gap * 0.22).min(5.);
        match strand.state {
            RowState::OnlyFirst => loose(first, top, top + reach, sway),
            RowState::OnlySecond => loose(second, bottom, bottom - reach, -sway),
            _ => between((first, top), (second, bottom)),
        }
    }

    pub(super) fn strand(&self, at: usize) -> Option<Strand> {
        self.strands.get(at)
    }

    /// The row of the result. None: the step left it out.
    pub(super) fn place_of(&self, at: usize) -> Option<usize> {
        let at = u32::try_from(at).ok()?;
        self.of_places.binary_search(&at).ok()
    }

    /// The nearest row of the result behind a thread, or else the last one.
    pub(super) fn place_after(&self, at: usize) -> Option<usize> {
        let last = self.of_places.len().checked_sub(1)?;
        let next = self.of_places.partition_point(|of| (*of as usize) < at);
        Some(next.min(last))
    }

    /// The thread of a row of the result.
    pub(super) fn of_place(&self, place: usize) -> Option<usize> {
        self.of_places.get(place).map(|at| *at as usize)
    }

    /// The next thread that is not the same in both tables.
    pub(super) fn beside(
        &self,
        at: Option<usize>,
        back: bool,
        only: Option<RowState>,
    ) -> Option<usize> {
        let counts = |strand: &Strand| match only {
            Some(state) => strand.state == state,
            None => strand.state != RowState::Same,
        };
        let mut all = self.strands.iter().enumerate();
        match (at, back) {
            (None, false) => all.find(|(_, s)| counts(s)),
            (None, true) => all.rfind(|(_, s)| counts(s)),
            (Some(at), false) => all.skip(at + 1).find(|(_, s)| counts(s)),
            (Some(at), true) => all.take(at).rfind(|(_, s)| counts(s)),
        }
        .map(|(at, _)| at)
    }
}

/// What the band says now.
pub(super) struct Shown {
    /// The rows of the result that are on the screen, when some are not.
    pub(super) window: Option<Range<usize>>,
    pub(super) only: Option<RowState>,
    pub(super) chosen: Option<usize>,
    pub(super) yarn: Yarn,
    pub(super) ground: u32,
    pub(super) veil: u32,
    /// The run just ended: how much of the cloth is there.
    pub(super) part: f32,
    /// All rows are the same.
    pub(super) whole: bool,
}

fn ink(color: u32, part: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(part)
}

struct Brush<'a> {
    origin: Point<Pixels>,
    window: &'a mut Window,
}

impl Brush<'_> {
    fn lines(&mut self, lines: &[Vec<(f32, f32)>], width: f32, color: Hsla) {
        if lines.is_empty() {
            return;
        }
        let mut path = PathBuilder::stroke(px(width));
        for line in lines {
            for (at, &(x, y)) in line.iter().enumerate() {
                let place = self.origin + point(px(x), px(y));
                if at == 0 {
                    path.move_to(place);
                } else {
                    path.line_to(place);
                }
            }
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn block(&mut self, (x, y): (f32, f32), (w, h): (f32, f32), radius: f32, color: Hsla) {
        let place = Bounds::new(self.origin + point(px(x), px(y)), size(px(w), px(h)));
        self.window
            .paint_quad(gpui::fill(place, color).corner_radii(px(radius)));
    }

    fn ring(&mut self, (x, y): (f32, f32), radius: f32, ground: u32, color: Hsla) {
        let place = Bounds::centered_at(
            self.origin + point(px(x), px(y)),
            size(px(2. * radius), px(2. * radius)),
        );
        self.window.paint_quad(
            gpui::fill(place, rgb(ground))
                .corner_radii(px(radius))
                .border_widths(px(1.5))
                .border_color(color),
        );
    }
}

/// The order in which the threads are drawn. The last one is on top.
const LAYERS: [RowState; 4] = [
    RowState::Same,
    RowState::Different,
    RowState::OnlyFirst,
    RowState::OnlySecond,
];

/// How far a thread that moves has come to the side, for its way down.
fn soft(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

/// How far a loose thread swings to the side, for its way to its end.
fn swing(t: f32, sway: f32) -> f32 {
    (t * std::f32::consts::PI * 1.25).sin() * sway * t
}

/// From one edge to the other, softly where the row moved.
fn between(from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    if (from.0 - to.0).abs() < 0.5 {
        return vec![from, to];
    }
    let points = (0..=12).map(|step| {
        let t = step as f32 / 12.;
        (
            from.0 + (to.0 - from.0) * soft(t),
            from.1 + (to.1 - from.1) * t,
        )
    });
    points.collect()
}

/// From an edge to its loose end.
fn loose(x: f32, from: f32, to: f32, sway: f32) -> Vec<(f32, f32)> {
    let points = (0..=8).map(|step| {
        let t = step as f32 / 8.;
        (x + swing(t, sway), from + (to - from) * t)
    });
    points.collect()
}

/// Before anything is known of the rows: what hangs from each table is loose.
pub(super) fn paint_loose_ends(
    bounds: Bounds<Pixels>,
    sides: usize,
    scale: f32,
    yarn: Yarn,
    window: &mut Window,
) {
    let (width, bottom) = (
        f32::from(bounds.size.width),
        f32::from(bounds.size.height) - EDGE * scale,
    );
    // As many as fit, with the same room at both ends.
    let ends = (width / (18. * scale.sqrt())).round().max(1.);
    let apart = width / ends;
    let mut brush = Brush {
        origin: bounds.origin,
        window,
    };
    let edges = [(EDGE * scale, 15., 0.5), (bottom, -15., 1.)];
    for (side, (edge, reach, shift)) in edges.into_iter().enumerate().take(sides) {
        let ends: Vec<_> = (0..ends as usize)
            .map(|at| (at as f32 + shift) * apart)
            .filter(|x| *x < width - 1.)
            .map(|x| loose(x, edge, edge + reach * scale, reach.signum() * 3.5 * scale))
            .collect();
        let thick = scale.sqrt();
        brush.lines(&ends, 1.5 * thick, ink(yarn.tables[side], 0.6));
        let edge = edge - thick;
        brush.block(
            (0., edge),
            (width, 2. * thick),
            1.,
            ink(yarn.tables[side], 1.),
        );
    }
}

/// How far a place is from the nearest part of a line.
fn away(line: &[(f32, f32)], (x, y): (f32, f32)) -> f32 {
    let parts = line.windows(2).map(|part| {
        let [(x0, y0), (x1, y1)] = [part[0], part[1]];
        let (dx, dy) = (x1 - x0, y1 - y0);
        let along = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy).max(f32::EPSILON);
        let along = along.clamp(0., 1.);
        (x0 + dx * along - x).hypot(y0 + dy * along - y)
    });
    parts.fold(f32::MAX, f32::min)
}

impl Weave {
    pub(super) fn paint(&self, bounds: Bounds<Pixels>, shown: &Shown, window: &mut Window) {
        let width = f32::from(bounds.size.width);
        let (top, bottom) = (EDGE, f32::from(bounds.size.height) - EDGE);
        let gap = self.gap(width);
        let mut brush = Brush {
            origin: bounds.origin,
            window,
        };
        let yarn = shown.yarn;
        let chosen = { shown.chosen.into_iter() }.chain(self.hovered.get());
        let chosen: Vec<_> = chosen.collect();
        if let Some(rows) = &shown.window {
            let place = |row: usize| self.of_place(row).and_then(|at| self.strand(at));
            if let (Some(first), Some(last)) =
                (place(rows.start), place(rows.end.saturating_sub(1)))
            {
                let from = self.ends(&first, gap).into_iter().fold(f32::MAX, f32::min);
                let to = self.ends(&last, gap).into_iter().fold(0., f32::max);
                let half = gap.max(GROUP) / 2.;
                // The rows that only the second table has come at the end again.
                let (from, to) = (from.min(to) - half, to.max(from) + half);
                let from = from.min(to - 7.).max(0.);
                brush.block(
                    (from, 0.),
                    (to - from, bottom + EDGE),
                    4.,
                    rgb(shown.veil).into(),
                );
            }
        }
        let of = |state: RowState| match shown.only {
            Some(only) if only != state => FADED,
            _ => 1.,
        };
        if shown.whole {
            self.paint_whole(&mut brush, (top, bottom), gap, width * shown.part, yarn);
        } else if gap < CLOSEST {
            self.paint_groups(&mut brush, width, (top, bottom), gap, shown);
        } else {
            let mid = f32::midpoint(top, bottom);
            for state in LAYERS {
                let mut lines = Vec::new();
                let mut strong = Vec::new();
                let mut knots = Vec::new();
                for (at, strand) in self.strands.iter().enumerate() {
                    if strand.state != state {
                        continue;
                    }
                    let [first, second] = self.ends(&strand, gap);
                    // The cloth is made from the left to the right.
                    if first > width * shown.part {
                        continue;
                    }
                    let line = self.line(&strand, gap, (top, bottom));
                    let heavy = chosen.contains(&at);
                    match state {
                        RowState::Different => {
                            knots.push((f32::midpoint(first, second), mid, heavy))
                        }
                        RowState::OnlyFirst | RowState::OnlySecond => {
                            let end = line[line.len() - 1];
                            knots.push((end.0, end.1, heavy));
                        }
                        RowState::Same => {}
                    }
                    if heavy { &mut strong } else { &mut lines }.push(line);
                }
                let color = match state {
                    RowState::Different => yarn.differs,
                    RowState::OnlyFirst => yarn.tables[0],
                    RowState::OnlySecond => yarn.tables[1],
                    RowState::Same => yarn.same,
                };
                let color = ink(color, of(state));
                let thin = if state == RowState::Same { 1. } else { 1.75 };
                brush.lines(&lines, thin, color);
                brush.lines(&strong, thin + 1.5, color);
                for (x, y, heavy) in knots {
                    let more = if heavy { 1.5 } else { 0. };
                    match state {
                        RowState::Different => {
                            let r = 3.25 + more;
                            brush.block((x - r, y - r), (2. * r, 2. * r), r, color);
                        }
                        _ => brush.ring((x, y), 3. + more, shown.ground, color),
                    }
                }
            }
        }
        let ends = self.sizes.map(|size| (size as f32 * gap).min(width));
        for (side, y) in [(0, top), (1, bottom)] {
            let ink = ink(yarn.tables[side], 1.);
            brush.block((0., y - 1.), (ends[side].max(2.), 2.), 1., ink);
        }
    }

    /// Nothing differs: the threads of both tables go over and under each other
    /// and make one cloth.
    fn paint_whole(
        &self,
        brush: &mut Brush<'_>,
        (top, bottom): (f32, f32),
        gap: f32,
        width: f32,
        yarn: Yarn,
    ) {
        const LINES: usize = 4;
        const WIDE: f32 = 3.;
        // Half of a thread, and the gap that lets the one above it be seen.
        const CLEAR: f32 = WIDE / 2. + 1.25;
        let step = gap.clamp(9., 12.);
        let end = (self.sizes[0].max(self.sizes[1]) as f32 * gap).min(width);
        let count = (end / step) as usize;
        let apart = (bottom - top) / (LINES + 1) as f32;
        let mut threads: [Vec<Vec<(f32, f32)>>; 3] = Default::default();
        for at in 0..count {
            let x = (at as f32 + 0.5) * step;
            let mut from = top;
            for line in 0..LINES {
                // One of the two goes over the other, in turn.
                if (at + line).is_multiple_of(2) {
                    let y = top + apart * (line + 1) as f32;
                    threads[2].push(vec![(x, from), (x, y - CLEAR)]);
                    from = y + CLEAR;
                    let (a, b) = (x - step + CLEAR, x + step - CLEAR);
                    threads[line % 2].push(vec![(a.max(0.), y), (b.min(end), y)]);
                }
            }
            threads[2].push(vec![(x, from), (x, bottom)]);
        }
        let [first, second, same] = threads;
        brush.lines(&same, WIDE, ink(yarn.same, 1.));
        brush.lines(&first, WIDE, ink(yarn.tables[0], 0.85));
        brush.lines(&second, WIDE, ink(yarn.tables[1], 0.85));
    }

    fn paint_groups(
        &self,
        brush: &mut Brush<'_>,
        width: f32,
        (top, bottom): (f32, f32),
        gap: f32,
        shown: &Shown,
    ) {
        let groups = self.groups(width, gap);
        let of = |state: RowState| match shown.only {
            Some(only) if only != state => FADED,
            _ => 1.,
        };
        let most = |kind: usize| { groups.iter() }.map(|g| g.counts[kind]).max().unwrap_or(0);
        let most = [most(0), most(1).max(most(2))].map(|most| most.max(1) as f32);
        let (high, mid) = (bottom - top, f32::midpoint(top, bottom));
        for (at, group) in groups.iter().enumerate() {
            let x = at as f32 * GROUP;
            if x > width * shown.part {
                break;
            }
            let [differ, first, second, same] = group.counts;
            if differ + first + second + same == 0 {
                continue;
            }
            let line = (GROUP - 1.75).max(1.);
            brush.block(
                (x, top),
                (line, high),
                0.,
                ink(shown.yarn.same, 0.42 * of(RowState::Same).max(0.4)),
            );
            // One row in a thousand is still there to see.
            let share = |count: u32, most: f32, least: f32| {
                least + (1. - least) * (count as f32 / most).sqrt()
            };
            let wide = GROUP - 0.75;
            if differ > 0 {
                let h = high * 0.62 * share(differ, most[0], 0.22);
                let color = ink(shown.yarn.differs, of(RowState::Different));
                brush.block((x, mid - h / 2.), (wide, h), 1., color);
            }
            if first > 0 {
                let h = high * 0.4 * share(first, most[1], 0.3);
                brush.block(
                    (x, top),
                    (wide, h),
                    1.,
                    ink(shown.yarn.tables[0], of(RowState::OnlyFirst)),
                );
            }
            if second > 0 {
                let h = high * 0.4 * share(second, most[1], 0.3);
                brush.block(
                    (x, bottom - h),
                    (wide, h),
                    1.,
                    ink(shown.yarn.tables[1], of(RowState::OnlySecond)),
                );
            }
        }
    }
}

/// The same signs beside the words and in the rows: a knot for what differs, a
/// thread from the edge of its table for what has no partner.
pub(super) fn sign(state: RowState, high: f32, theme: Theme) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let yarn = theme.yarn();
            let mut brush = Brush {
                origin: bounds.origin,
                window,
            };
            let mid = f32::from(bounds.size.width) / 2.;
            let high = f32::from(bounds.size.height);
            let cap = |brush: &mut Brush, y: f32, side: usize| {
                brush.block((mid - 4., y - 1.), (8., 2.), 1., ink(yarn.tables[side], 1.));
            };
            let (top, bottom) = (1., high - 1.);
            match state {
                RowState::Different => {
                    let color = ink(yarn.differs, 1.);
                    brush.lines(&[vec![(mid, top), (mid, bottom)]], 1.75, color);
                    brush.block((mid - 3., high / 2. - 3.), (6., 6.), 3., color);
                    cap(&mut brush, top, 0);
                    cap(&mut brush, bottom, 1);
                }
                RowState::Same => {
                    let line = vec![(mid, top), (mid, bottom)];
                    brush.lines(&[line], 1.25, ink(yarn.same, 1.));
                    cap(&mut brush, top, 0);
                    cap(&mut brush, bottom, 1);
                }
                RowState::OnlyFirst | RowState::OnlySecond => {
                    let side = usize::from(state == RowState::OnlySecond);
                    let (from, to) = match side {
                        0 => (top, high * 0.6),
                        _ => (bottom, high * 0.4),
                    };
                    let sway = if side == 0 { 1.5 } else { -1.5 };
                    let line = loose(mid, from, to, sway);
                    let end = line[line.len() - 1];
                    let color = ink(yarn.tables[side], 1.);
                    brush.lines(&[line], 1.75, color);
                    brush.ring(end, 2.5, theme.workspace, color);
                    cap(&mut brush, from, side);
                }
            }
        },
    )
    .w(px(12.))
    .h(px(high))
    .flex_none()
}

#[cfg(test)]
#[path = "results_weave_test.rs"]
mod tests;
