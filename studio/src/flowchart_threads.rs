//! The tables of the chosen step as threads across the line of the flow: each
//! one from the step that gave it, and the result down into Results.
use super::choices::Threads as Shown;
use super::*;
use crate::graph::Item as GraphItem;
use gpui::{Animation, AnimationExt as _, Hsla, ease_out_quint};
use std::time::Duration;

/// The first thread stands this far from the cards, the others beside it.
const BESIDE: f32 = 18.;
const APART: f32 = 9.;
const CORNER: f32 = 7.;
/// How far below its card a thread turns to the side.
const OUT: f32 = 16.;
const OUT_APART: f32 = 0.8;
const WIDTH: f32 = 1.75;
const DRAWS: Duration = Duration::from_millis(260);

pub(super) type Place = (f32, f32);

/// A line with round corners, as short straight pieces.
pub(super) fn rounded(corners: &[Place], radius: f32) -> Vec<Place> {
    let mut line = Vec::with_capacity(corners.len() * 7);
    for (at, &corner) in corners.iter().enumerate() {
        let (Some(&before), Some(&after)) = (
            at.checked_sub(1).and_then(|at| corners.get(at)),
            corners.get(at + 1),
        ) else {
            line.push(corner);
            continue;
        };
        let towards = |to: Place| {
            let (dx, dy) = (to.0 - corner.0, to.1 - corner.1);
            let length = dx.hypot(dy).max(f32::EPSILON);
            let part = (radius.min(length / 2.)) / length;
            (corner.0 + dx * part, corner.1 + dy * part)
        };
        let (from, to) = (towards(before), towards(after));
        for step in 0..=6 {
            let t = step as f32 / 6.;
            let mix = |a: f32, b: f32, c: f32| {
                (1. - t) * (1. - t) * a + 2. * (1. - t) * t * b + t * t * c
            };
            line.push((mix(from.0, corner.0, to.0), mix(from.1, corner.1, to.1)));
        }
    }
    line
}

/// The first part of a line, `part` of its length.
fn begun(line: &[Place], part: f32) -> Vec<Place> {
    let far = |pair: &[Place]| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
    let mut left = line.windows(2).map(far).sum::<f32>() * part.clamp(0., 1.);
    let mut shown: Vec<_> = line.first().copied().into_iter().collect();
    for pair in line.windows(2) {
        let length = far(pair);
        if length > left {
            let t = left / length;
            shown.push((
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            ));
            break;
        }
        left -= length;
        shown.push(pair[1]);
    }
    shown
}

struct Thread {
    corners: Vec<Place>,
    /// It leaves the canvas for Results: how far from the left edge of the
    /// canvas, and how far above its lower end it turns.
    leaves: Option<Place>,
    ink: Hsla,
}

/// Where a thread goes into a card.
const PLUG: f32 = 3.5;

/// From the edge of the canvas, and how high the name of a table is there.
const AWAY: (f32, f32) = (8., 24.);
const PALE: f32 = 0.22;
/// The threads of the steps that are not chosen.
const QUIET: f32 = 0.55;
/// They come out here, below where others go in.
const LEAVES: f32 = 0.8;

fn thread_color(ink: u32, pale: bool) -> gpui::Hsla {
    gpui::Hsla::from(rgb(ink)).opacity(if pale { PALE } else { 1. })
}

/// Where the threads of one or two tables go on in Results, from their left
/// edge, and how far above that edge they turn on the canvas. The second table
/// is outside, so the two never cross.
const INTO: [f32; 2] = [15., 8.];
const TURNS: [f32; 2] = [8., 15.];

#[derive(IntoElement)]
struct Threads {
    threads: Vec<Thread>,
    zoom: f32,
    shown: f32,
}

impl RenderOnce for Threads {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mask = window.content_mask().bounds;
                let place = |at: Place| bounds.origin + point(px(at.0), px(at.1));
                for mut thread in self.threads {
                    if let Some((into, turns)) = thread.leaves
                        && let Some(&(lane, out)) = thread.corners.last()
                    {
                        let end = f32::from(mask.bottom() - bounds.origin.y);
                        let edge = f32::from(mask.left() - bounds.origin.x) + into;
                        let turn = (end - turns).max(out);
                        // Panned so far that the lane is left of Results.
                        let lane = lane.max(edge);
                        if let Some(last) = thread.corners.last_mut() {
                            last.0 = lane;
                        }
                        thread
                            .corners
                            .extend([(lane, turn), (edge, turn), (edge, end.max(turn))]);
                    }
                    let line = rounded(&thread.corners, CORNER);
                    let line = begun(&line, self.shown);
                    let mut path = PathBuilder::stroke(px(WIDTH * self.zoom.clamp(0.75, 1.2)));
                    path.move_to(place(line[0]));
                    for &at in &line[1..] {
                        path.line_to(place(at));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, thread.ink);
                    }
                    if thread.leaves.is_none() && self.shown >= 1. {
                        let r = px(PLUG * self.zoom.clamp(0.75, 1.2));
                        let end =
                            Bounds::centered_at(place(line[line.len() - 1]), size(r * 2., r * 2.));
                        window.paint_quad(gpui::fill(end, thread.ink).corner_radii(r));
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

/// Where a thread goes down, before the zoom.
struct Lane {
    x: f32,
    from: f32,
    to: f32,
}

/// The left edge of all cards between these two heights.
fn left_of(items: &[GraphItem<'_>], from: f32, to: f32) -> f32 {
    { items.iter() }
        .filter(|item| {
            matches!(item.kind, Kind::Node(..) | Kind::Block(..))
                && item.origin.1 + item.size.1 > from
                && item.origin.1 < to
        })
        .map(|item| item.origin.0)
        .fold(f32::MAX, f32::min)
}

/// The card that stands for a step: its own, or the block it is folded into.
fn card<'a>(items: &'a [GraphItem<'a>], step: &Id) -> Option<&'a GraphItem<'a>> {
    items.iter().find(|item| match item.kind {
        Kind::Node(node, _) => node.id() == step,
        Kind::Block(steps, _) => steps.iter().any(|node| node.id() == step),
        _ => false,
    })
}

/// The tables that a step reads, and which of the two inks each one has.
fn read_tables(node: &Node) -> Vec<(&Id, usize)> {
    let Node::Action {
        action: Action::Catalog(action),
        ..
    } = node
    else {
        return Vec::new();
    };
    let inputs = action.bindings().inputs.iter();
    inputs
        .filter_map(|(name, input)| match input {
            lensweft_editor::Input::Variable(id) => Some((id, usize::from(name == "right"))),
            _ => None,
        })
        .collect()
}

/// Every table goes down one lane, from the step that gives it past all that
/// read it. Short ones are inside, and none takes a lane that is `taken`.
fn quiet_ways<'a>(
    items: &[GraphItem<'a>],
    writers: &subflow_card::Writers,
    own: Option<&Id>,
    mut lanes: Vec<Lane>,
) -> Vec<(&'a Id, [Place; 4])> {
    // The cards by their height, each with what goes into it.
    let mut into: Vec<(&GraphItem, Vec<(&Id, &GraphItem)>)> = Vec::new();
    for item in items {
        let steps: Vec<&Node> = match item.kind {
            Kind::Node(node, _) => vec![node],
            Kind::Block(steps, _) => steps.iter().collect(),
            _ => continue,
        };
        let mut gives: Vec<(&Id, &GraphItem)> = Vec::new();
        for node in steps.into_iter().filter(|node| Some(node.id()) != own) {
            for (table, _) in read_tables(node) {
                let writers = writers.get(table).into_iter().flatten();
                for writer in writers {
                    if let Some(giver) = card(items, writer)
                        && giver.origin.1 < item.origin.1
                        && !gives.iter().any(|(_, one)| std::ptr::eq(*one, giver))
                    {
                        gives.push((table, giver));
                    }
                }
            }
        }
        gives.sort_by(|(_, a), (_, b)| b.origin.1.total_cmp(&a.origin.1));
        if !gives.is_empty() {
            into.push((item, gives));
        }
    }
    // One lane for what leaves a card with one table, down to its last reader.
    let mut trunks: Vec<(&Id, &GraphItem, f32)> = Vec::new();
    for (reader, gives) in &into {
        let end = reader.origin.1 + reader.size.1 * LEAVES;
        for (table, giver) in gives {
            let known = trunks.iter_mut();
            let mut known =
                known.filter(|(one, from, _)| one == table && std::ptr::eq(*from, *giver));
            match known.next() {
                Some(trunk) => trunk.2 = trunk.2.max(end),
                None => trunks.push((table, giver, end)),
            }
        }
    }
    let from = |giver: &GraphItem| giver.origin.1 + giver.size.1 * LEAVES;
    trunks.sort_by(|a, b| (a.2 - from(a.1)).total_cmp(&(b.2 - from(b.1))));
    let mut ways = Vec::new();
    for (table, giver, end) in trunks {
        let start = from(giver);
        let edge = left_of(items, giver.origin.1, end);
        let free = |x: f32| {
            let near = lanes.iter().filter(|lane| (lane.x - x).abs() < APART * 0.9);
            near.into_iter()
                .all(|lane| lane.to < start || lane.from > end)
        };
        let x = (0..)
            .map(|at| edge - BESIDE - APART * at as f32)
            .find(|x| free(*x));
        let Some(x) = x else { continue };
        lanes.push(Lane {
            x,
            from: start,
            to: end,
        });
        ways.push((table, giver, x, start));
    }
    let mut threads = Vec::new();
    for (reader, gives) in &into {
        let parts = gives.len() as f32 + 1.;
        for (at, (table, giver)) in gives.iter().enumerate() {
            let mut way = ways.iter();
            let way = way.find(|(one, from, ..)| one == table && std::ptr::eq(*from, *giver));
            let Some(&(_, _, x, start)) = way else {
                continue;
            };
            let end = reader.origin.1 + reader.size.1 * LEAVES * (at as f32 + 1.) / parts;
            let corners = [
                (giver.origin.0, start),
                (x, start),
                (x, end),
                (reader.origin.0 - PLUG, end),
            ];
            threads.push((*table, corners));
        }
    }
    threads
}

impl Studio {
    /// Why the canvas has no threads now, whichever are chosen.
    pub(super) fn threads_reason(&self) -> Option<Msg> {
        let draft = self.document.editable()?;
        (draft.view != View::Flowchart || draft.direction() != Orientation::Vertical).then_some(
            Msg::Source(
                "Threads show in Flowchart, from top to bottom.",
                "Sợi nối hiện trong Sơ đồ, khi các bước đi từ trên xuống.",
            ),
        )
    }

    /// The ink of a table that the chosen step reads, wherever its name stands.
    pub(super) fn thread_ink(&self, table: &Id, theme: Theme) -> Option<u32> {
        let draft = self.document.editable()?;
        if !draft.additional_steps.is_empty()
            || self.in_memory.is_some()
            || self.choices.threads == Shown::None
        {
            return None;
        }
        let node = draft.selected_node()?;
        let side = { read_tables(node).into_iter() }
            .find(|(id, _)| *id == table)?
            .1;
        Some(theme.yarn().tables[side])
    }

    pub(super) fn light_table(&mut self, table: &Id, on: bool, cx: &mut Context<Self>) {
        let lit = match on {
            true => Some(table.clone()),
            // The pointer may be on the next name already.
            false if self.lit_table.as_ref() == Some(table) => None,
            false => return,
        };
        if self.lit_table != lit {
            self.lit_table = lit;
            cx.notify();
        }
    }

    /// The other table of the chosen step is the one that is pointed at.
    fn pale_thread(&self, side: usize) -> bool {
        let Some(lit) = &self.lit_table else {
            return false;
        };
        let node = { self.document.editable() }.and_then(|draft| draft.selected_node());
        let read = node.map(read_tables).unwrap_or_default();
        read.iter().any(|(id, at)| *id == lit && *at != side)
    }

    /// How many threads go from the chosen step into Results: they are open and
    /// show what this step gave in a run of this workflow. The two tables of a
    /// comparison stay two threads up to their edges.
    pub(super) fn threads_into_results(&self) -> Option<usize> {
        let draft = self.document.editable()?;
        let results = self.results.as_ref().filter(|_| self.sheet.results)?;
        let step = draft.selected.as_ref()?;
        if self.choices.threads == Shown::None
            || self.last_run_is_old()
            || self.in_memory.is_some()
            || draft.view != View::Flowchart
            || !draft.additional_steps.is_empty()
            || results.shown_step()? != step
        {
            return None;
        }
        let two = results.differences().is_some() && !self.plain_comparison;
        Some(if two { 2 } else { 1 })
    }

    /// The same threads inside Results, up to what they lead to.
    pub(super) fn sheet_threads(&self, open: bool, theme: Theme) -> Option<AnyElement> {
        let count = self.threads_into_results().filter(|_| open)?;
        let draft = self.document.editable()?;
        if draft.direction() != Orientation::Vertical {
            return None;
        }
        let inks = theme.yarn().tables;
        let pale = [0, 1].map(|side| self.pale_thread(side));
        let head = crate::workbench::m::RESULTS_BAR as f32;
        let edges = match count {
            2 => [
                results_weave::EDGE,
                results_weave::HEIGHT - results_weave::EDGE,
            ],
            _ => [17.; 2],
        };
        let lines = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                for side in 0..count {
                    let x = INTO[side];
                    let y = head + edges[side];
                    let line = rounded(&[(x, 0.), (x, y), (results::INSET - 1., y)], CORNER);
                    let mut path = PathBuilder::stroke(px(WIDTH));
                    for (at, (x, y)) in line.into_iter().enumerate() {
                        let place = bounds.origin + point(px(x), px(y));
                        if at == 0 {
                            path.move_to(place);
                        } else {
                            path.line_to(place);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, thread_color(inks[side], pale[side] && count == 2));
                    }
                }
            },
        );
        Some(lines.absolute().inset_0().into_any_element())
    }

    pub(super) fn step_threads(
        &self,
        draft: &Draft,
        items: &[GraphItem<'_>],
        writers: &subflow_card::Writers,
        zoom: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.choices.threads == Shown::None || self.threads_reason().is_some() {
            return None;
        }
        let chosen = self.chosen_threads(draft, items, writers, zoom, theme, cx);
        let (chosen, lanes) = chosen.unzip();
        let others = (self.choices.threads == Shown::All)
            .then(|| {
                self.other_threads(
                    draft,
                    items,
                    writers,
                    lanes.unwrap_or_default(),
                    zoom,
                    theme,
                )
            })
            .flatten();
        if chosen.is_none() && others.is_none() {
            return None;
        }
        // The chosen step's own lie over the others.
        let all = div().absolute().inset_0().children(others).children(chosen);
        Some(all.into_any_element())
    }

    /// The threads of the steps that are not chosen, all in one quiet ink.
    fn other_threads(
        &self,
        draft: &Draft,
        items: &[GraphItem<'_>],
        writers: &subflow_card::Writers,
        taken: Vec<Lane>,
        zoom: f32,
        theme: Theme,
    ) -> Option<AnyElement> {
        // The chosen step has its own.
        let own = { draft.selected.as_ref() }
            .filter(|_| draft.additional_steps.is_empty() && flowchart_paint::show_detail(zoom));
        let quiet = Hsla::from(rgb(theme.muted)).opacity(QUIET);
        let threads: Vec<_> = { quiet_ways(items, writers, own, taken).into_iter() }
            .map(|(table, corners)| Thread {
                corners: corners.map(|(x, y)| (x * zoom, y * zoom)).into(),
                leaves: None,
                ink: match self.lit_table.as_ref() == Some(table) {
                    true => rgb(theme.ink).into(),
                    false => quiet,
                },
            })
            .collect();
        if threads.is_empty() {
            return None;
        }
        let threads = Threads {
            threads,
            zoom,
            shown: 1.,
        };
        let draws = Animation::new(DRAWS).with_easing(ease_out_quint());
        let threads = threads.with_animation("threads-of-all", draws, |mut threads, shown| {
            threads.shown = shown;
            threads
        });
        Some(threads.into_any_element())
    }

    /// The threads of the chosen step, and the lanes that they take.
    fn chosen_threads(
        &self,
        draft: &Draft,
        items: &[GraphItem<'_>],
        writers: &subflow_card::Writers,
        zoom: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<(AnyElement, Vec<Lane>)> {
        if !flowchart_paint::show_detail(zoom) || !draft.additional_steps.is_empty() {
            return None;
        }
        let step = draft.selected.as_ref()?;
        let chosen = card(items, step)?;
        let inks = theme.yarn().tables;
        let mut from: Vec<(&GraphItem, usize, (&Id, &Id))> = Vec::new();
        for (table, side) in read_tables(draft.node(step)?) {
            for writer in writers.get(table).into_iter().flatten() {
                if let Some(card) = card(items, writer)
                    && card.origin.1 < chosen.origin.1
                    && (card.origin.0 != chosen.origin.0
                        || chosen.origin.1 - card.origin.1 - card.size.1 > 2. * Graph::MIDDLE + 1.)
                    && !from.iter().any(|(one, ..)| std::ptr::eq(*one, card))
                {
                    from.push((card, side, (table, writer)));
                }
            }
        }
        // The nearest one is on the inside, so that no two cross.
        from.sort_by(|(a, ..), (b, ..)| b.origin.1.total_cmp(&a.origin.1));
        let leaves = self.threads_into_results().unwrap_or_default();
        let parts = from.len() as f32 + 1.;
        let (top, height) = (chosen.origin.1, chosen.size.1);
        // What is above this is out of sight.
        let seen = -f32::from(self.scroll.offset().y);
        let mut away = Vec::new();
        let mut lanes = Vec::new();
        let mut threads: Vec<_> = { from.iter().enumerate() }
            .map(|(at, (giver, side, made))| {
                let edge = left_of(items, giver.origin.1, top + height);
                let lane = edge - BESIDE - APART * at as f32;
                let out = giver.origin.1 + giver.size.1 / 2.;
                let into = top + height * (at as f32 + 1.) / parts;
                lanes.push(Lane {
                    x: lane,
                    from: out,
                    to: into,
                });
                let corners = [
                    (giver.origin.0, out),
                    (lane, out),
                    (lane, into),
                    (chosen.origin.0 - PLUG, into),
                ];
                let mut corners: Vec<_> = { corners.into_iter() }
                    .map(|(x, y)| (x * zoom, y * zoom))
                    .collect();
                if out * zoom < seen {
                    // It comes from the name of the table, which stands at the edge.
                    let top = seen + AWAY.0 + away.len() as f32 * (AWAY.1 + 4.);
                    corners.splice(..2, [(lane * zoom, (top + AWAY.1).min(into * zoom))]);
                    away.push(((lane * zoom, top), *side, *made));
                }
                Thread {
                    corners,
                    leaves: None,
                    ink: thread_color(inks[*side], self.pale_thread(*side)),
                }
            })
            .collect();
        // The names stand on the right, so all of it is on the left.
        let edge = { items.iter() }
            .filter(|item| {
                matches!(item.kind, Kind::Node(..) | Kind::Block(..)) && item.origin.1 >= top
            })
            .map(|item| item.origin.0)
            .fold(chosen.origin.0, f32::min);
        for side in 0..leaves {
            // What goes in comes from the side, and what comes out leaves below,
            // so it is plain which is which. The second one turns above the
            // first and stays outside of it.
            let side_by_side = APART * side as f32;
            let start = chosen.origin.0 + BESIDE + APART - side_by_side;
            let turn = top + height + OUT - side_by_side * OUT_APART;
            let lane = edge - BESIDE - side_by_side;
            lanes.push(Lane {
                x: lane,
                from: turn,
                to: f32::MAX,
            });
            threads.push(Thread {
                corners: [(start, top + height), (start, turn), (lane, turn)]
                    .map(|(x, y)| (x * zoom, y * zoom))
                    .into(),
                leaves: Some((INTO[side] + metrics::SPACE_8, TURNS[side])),
                ink: thread_color(inks[side], leaves == 2 && self.pale_thread(side)),
            });
        }
        if threads.is_empty() {
            return None;
        }
        let threads = Threads {
            threads,
            zoom,
            shown: 1.,
        };
        // It draws again only where a thread is new.
        let id = SharedString::from(format!("threads-{}-{leaves}", step.as_str()));
        let draws = Animation::new(DRAWS).with_easing(ease_out_quint());
        let threads = threads.with_animation(id, draws, |mut threads, shown| {
            threads.shown = shown;
            threads
        });
        let away = away.into_iter().map(|((x, y), side, (table, step))| {
            self.table_away(draft, (x, y), inks[side], (table, step), theme, cx)
        });
        let all = div().absolute().inset_0().child(threads).children(away);
        Some((all.into_any_element(), lanes))
    }

    /// The name of a table at the edge of the canvas, when the step that gives
    /// it is further up. A press goes there.
    fn table_away(
        &self,
        draft: &Draft,
        (x, y): Place,
        ink: u32,
        (table, step): (&Id, &Id),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let name = { variables.iter().find(|one| one.id == *table) }
            .map_or_else(String::new, |one| file_form::variable_label(one, &names));
        let words = match self.locale {
            Locale::En => format!("{name}: go to the step that gives it"),
            Locale::Vi => format!("{name}: đến bước tạo ra bảng này"),
        };
        let id = SharedString::from(format!("thread-away-{}", table.as_str()));
        let selector = id.clone();
        let (lit, to) = (table.clone(), step.clone());
        let button = button_base(theme, id)
            .debug_selector(move || selector.to_string())
            .aria_label(words.clone())
            .tooltip(rail::status_tip(theme, &words))
            .max_w(px(180.))
            .h(px(AWAY.1))
            .px(px(7.))
            .gap(px(5.))
            .rounded(px(AWAY.1 / 2.))
            .bg(rgb(theme.canvas))
            .hover(move |style| style.bg(rgb(theme.hover)))
            .text_size(px(metrics::CAPTION))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |s, on: &bool, _, cx| s.light_table(&lit, *on, cx)))
            .child(Icon::Table.glyph(ink).size(px(12.)).flex_none())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(
                Icon::Expanded
                    .glyph(theme.muted)
                    .size(px(12.))
                    .flex_none()
                    .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5))),
            );
        let button = in_memory_run::pressed(button, cx, move |s, w, c| {
            s.show_run_step(&to, w, c);
        });
        // Its middle is on the thread.
        div()
            .absolute()
            .left(px(x - 90.))
            .top(px(y))
            .w(px(180.))
            .flex()
            .justify_center()
            .child(button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_begins_and_ends_where_it_should() {
        let corners = [(100., 0.), (80., 0.), (80., 50.), (100., 50.)];
        let line = rounded(&corners, CORNER);
        assert_eq!((line[0], *line.last().unwrap()), (corners[0], corners[3]));
        // The corners are cut inside, never outside of the lane.
        assert!(line.iter().all(|(x, _)| (80. ..=100.).contains(x)));
        assert!(!line.contains(&corners[1]));
    }

    #[test]
    fn a_thread_grows_from_the_step_that_gives() {
        let line = [(0., 0.), (0., 10.), (30., 10.)];
        assert_eq!(begun(&line, 1.), line);
        assert_eq!(begun(&line, 0.25), [(0., 0.), (0., 10.), (0., 10.)]);
        assert_eq!(begun(&line, 0.5), [(0., 0.), (0., 10.), (10., 10.)]);
        assert_eq!(begun(&line, 0.), [(0., 0.), (0., 0.)]);
    }

    /// Ten files, then five steps that join two of them each, one in an If.
    fn fifteen() -> Draft {
        use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run};
        use serde_json::{Value, json};
        let literal = |kind: &str, value: Value| json!({"kind":"literal","value":{"type":kind,"value":value}});
        let read = |at: usize| {
            json!({"kind":"action","id":format!("read{at}"),"action":"csv.read","version":1,
                "inputs":{"path":literal("FilePath", json!("a.csv"))},"outputs":{"table":format!("t{at}")}})
        };
        let column = |table: &str| {
            let text = |value: &str| json!({"type":"Text","value":value});
            json!({"type":"Record","value":{"table_id":text(table),"provider_id":text("prior"),
                "schema_id":text(table),"schema_revision":text("v1"),"column_id":text("invoice")}})
        };
        let join = |at: usize| {
            // The first table goes into two steps.
            let (left, right) = (
                format!("t{}", if at == 4 { 0 } else { at }),
                format!("t{}", 9 - at),
            );
            let pair =
                json!({"type":"Record","value":{"left":column(&left),"right":column(&right)}});
            json!({"kind":"action","id":format!("join{at}"),"action":"data.join","version":1,
                "inputs":{"left":{"kind":"variable","id":left},"right":{"kind":"variable","id":right},
                    "keys":literal("List", json!([pair])),"mode":literal("Text", json!("inner")),
                    "cardinality":literal("Text", json!("one_to_one"))},
                "outputs":{"table":format!("j{at}"),"unmatched":format!("u{at}")}})
        };
        let names = (0..10).map(|at| format!("t{at}"));
        let names = names.chain((0..5).flat_map(|at| [format!("j{at}"), format!("u{at}")]));
        let variables: Vec<_> = names
            .map(|id| json!({"id":id,"name":id,"type":"DataTable","scope":"local"}))
            .collect();
        let mut body: Vec<_> = (0..10).map(read).chain((0..3).map(join)).collect();
        body.push(json!({"kind":"if","version":2,"id":"fork",
            "condition":literal("Boolean", json!(true)),"then":[join(3)],"else":[]}));
        body.push(join(4));
        let wire = json!({"schema_version":1,"workflow_id":"flow","name":"Fifteen","revision":0,
            "resources":[],"subflows":[],"layout":{"positions":{}},"variables":variables,"body":body});
        match decode_for_run(&serde_json::to_vec(&wire).unwrap()).unwrap() {
            OpenedWorkflow::Editable(workflow) => Draft::new(workflow),
            OpenedWorkflow::ReadOnly(readonly) => panic!("{:?}", readonly.reason()),
        }
    }

    #[test]
    fn the_threads_of_all_steps_keep_off_the_cards_and_off_each_other() {
        let draft = fifteen();
        let graph = crate::graph::Graph::new(draft.root(), Orientation::Vertical);
        let data = subflow_card::CardData::for_draft(&RefCell::default(), &draft);
        let ways = quiet_ways(&graph.items, &data.writers, None, Vec::new());
        assert_eq!(ways.len(), 10);
        // Down its lane, no thread goes through a card.
        for (table, corners) in &ways {
            let (x, from, to) = (corners[1].0, corners[1].1, corners[2].1);
            assert!(from < to, "{table:?}");
            for item in &graph.items {
                let ((left, top), (width, height)) = (item.origin, item.size);
                let card = matches!(item.kind, Kind::Node(..) | Kind::Block(..));
                assert!(!card || x < left || x > left + width || to < top || from > top + height);
            }
        }
        // Side by side only one table has a lane, and a table has one lane.
        for (at, (table, corners)) in ways.iter().enumerate() {
            for (other, beside) in &ways[at + 1..] {
                let same = corners[1].0 == beside[1].0;
                let apart = corners[2].1 < beside[1].1 || beside[2].1 < corners[1].1;
                if table == other {
                    assert!(same, "{table:?}");
                } else {
                    assert!(!same || apart, "{table:?} and {other:?}");
                }
            }
        }
        // The chosen step draws its own, and its lanes are taken.
        let own = Id::new("join1").unwrap();
        let first = ways[0].1[1];
        let taken = vec![Lane {
            x: first.0,
            from: 0.,
            to: f32::MAX,
        }];
        let others = quiet_ways(&graph.items, &data.writers, Some(&own), taken);
        assert_eq!(others.len(), 8);
        assert!(others.iter().all(|(_, corners)| corners[1].0 != first.0));
    }
}
