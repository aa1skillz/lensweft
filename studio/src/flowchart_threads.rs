//! The tables of the chosen step as threads across the line of the flow: each
//! one from the step that gave it, and the result down into Results.
use super::*;
use crate::graph::Item as GraphItem;
use gpui::{Animation, AnimationExt as _, ease_out_quint};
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
    ink: u32,
    /// The name of another table is under the pointer.
    pale: bool,
}

/// Where a thread goes into a card.
const PLUG: f32 = 3.5;

/// From the edge of the canvas, and how high the name of a table is there.
const AWAY: (f32, f32) = (8., 24.);
const PALE: f32 = 0.22;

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
                        window.paint_path(path, thread_color(thread.ink, thread.pale));
                    }
                    if thread.leaves.is_none() && self.shown >= 1. {
                        let r = px(PLUG * self.zoom.clamp(0.75, 1.2));
                        let end =
                            Bounds::centered_at(place(line[line.len() - 1]), size(r * 2., r * 2.));
                        let ink = thread_color(thread.ink, thread.pale);
                        window.paint_quad(gpui::fill(end, ink).corner_radii(r));
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }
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

impl Studio {
    /// The ink of a table that the chosen step reads, wherever its name stands.
    pub(super) fn thread_ink(&self, table: &Id, theme: Theme) -> Option<u32> {
        let draft = self.document.editable()?;
        if !draft.additional_steps.is_empty() || self.in_memory.is_some() {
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
        if self.last_run_is_old()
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
        if draft.editor().orientation() != Orientation::Vertical {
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
        zoom: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !flowchart_paint::show_detail(zoom)
            || draft.editor().orientation() != Orientation::Vertical
            || !draft.additional_steps.is_empty()
        {
            return None;
        }
        let step = draft.selected.as_ref()?;
        let chosen = card(items, step)?;
        let uses = data_page::uses(draft.document());
        let inks = theme.yarn().tables;
        let mut from: Vec<(&GraphItem, usize, (&Id, &Id))> = Vec::new();
        for (table, side) in read_tables(draft.node(step)?) {
            let Some(uses) = uses.get(table) else {
                continue;
            };
            for writer in &uses.writers {
                if let Some(card) = card(items, writer.id())
                    && card.origin.1 < chosen.origin.1
                    && !from.iter().any(|(one, ..)| std::ptr::eq(*one, card))
                {
                    from.push((card, side, (table, writer.id())));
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
        let mut threads: Vec<_> = { from.iter().enumerate() }
            .map(|(at, (giver, side, made))| {
                let between = items.iter().filter(|item| {
                    matches!(item.kind, Kind::Node(..) | Kind::Block(..))
                        && item.origin.1 + item.size.1 > giver.origin.1
                        && item.origin.1 < top + height
                });
                let edge = between.map(|item| item.origin.0).fold(f32::MAX, f32::min);
                let lane = edge - BESIDE - APART * at as f32;
                let out = giver.origin.1 + giver.size.1 / 2.;
                let into = top + height * (at as f32 + 1.) / parts;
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
                    ink: inks[*side],
                    pale: self.pale_thread(*side),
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
            threads.push(Thread {
                corners: [(start, top + height), (start, turn), (lane, turn)]
                    .map(|(x, y)| (x * zoom, y * zoom))
                    .into(),
                leaves: Some((INTO[side] + metrics::SPACE_8, TURNS[side])),
                ink: inks[side],
                pale: leaves == 2 && self.pale_thread(side),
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
        Some(
            div()
                .absolute()
                .inset_0()
                .child(threads)
                .children(away)
                .into_any_element(),
        )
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
}
