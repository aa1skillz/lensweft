//! The tables of the chosen step as threads across the line of the flow: each
//! one from the step that gave it, and the result down into Results.
use super::*;
use crate::graph::Item as GraphItem;
use crate::style::Family;
use gpui::{Animation, AnimationExt as _, ease_out_quint};
use std::time::Duration;

/// The first thread stands this far from the cards, the others beside it.
const BESIDE: f32 = 18.;
const APART: f32 = 9.;
const CORNER: f32 = 7.;
const WIDTH: f32 = 1.75;
const PORT: f32 = 3.;
const DRAWS: Duration = Duration::from_millis(260);

type Place = (f32, f32);

/// A line with round corners, as short straight pieces.
fn rounded(corners: &[Place], radius: f32) -> Vec<Place> {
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
    /// It leaves the canvas at the bottom, for Results.
    leaves: bool,
}

#[derive(IntoElement)]
struct Threads {
    threads: Vec<Thread>,
    zoom: f32,
    ink: u32,
    ground: u32,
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
                    if thread.leaves
                        && let [.., above, last] = thread.corners.as_mut_slice()
                    {
                        last.1 = f32::from(mask.bottom() - bounds.origin.y).max(above.1);
                    }
                    let line = rounded(&thread.corners, CORNER * self.zoom);
                    let line = begun(&line, self.shown);
                    let mut path = PathBuilder::stroke(px(WIDTH * self.zoom.max(0.75)));
                    path.move_to(place(line[0]));
                    for &at in &line[1..] {
                        path.line_to(place(at));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(self.ink));
                    }
                    let whole = self.shown >= 1.;
                    let ends = [
                        Some(line[0]),
                        { line.last().copied() }.filter(|_| whole && !thread.leaves),
                    ];
                    for end in ends.into_iter().flatten() {
                        let radius = px(PORT * self.zoom.max(0.75));
                        let port = Bounds::centered_at(place(end), size(radius * 2., radius * 2.));
                        window.paint_quad(
                            gpui::fill(port, rgb(self.ink))
                                .corner_radii(radius)
                                .border_widths(px(1.))
                                .border_color(rgb(self.ground)),
                        );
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

impl Studio {
    pub(super) fn step_threads(
        &self,
        draft: &Draft,
        items: &[GraphItem<'_>],
        zoom: f32,
        theme: Theme,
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
        let mut from: Vec<&GraphItem> = Vec::new();
        let mut gives = false;
        for variable in draft.document().variables() {
            let Some(uses) = uses.get(&variable.id) else {
                continue;
            };
            if variable.ty != lensweft_editor::Scalar::DataTable {
                continue;
            }
            gives |= uses.writers.iter().any(|node| node.id() == step);
            if uses.readers.iter().any(|node| node.id() == step) {
                for writer in &uses.writers {
                    if let Some(card) = card(items, writer.id())
                        && card.origin.1 < chosen.origin.1
                        && !from.iter().any(|one| std::ptr::eq(*one, card))
                    {
                        from.push(card);
                    }
                }
            }
        }
        // The nearest one is on the inside, so that no two cross.
        from.sort_by(|a, b| b.origin.1.total_cmp(&a.origin.1));
        let leaves =
            gives && self.sheet.results && self.results.is_some() && !self.last_run_is_old();
        let count = from.len() as f32;
        let parts = count + 1. + f32::from(u8::from(leaves));
        let (top, height) = (chosen.origin.1, chosen.size.1);
        let mut threads: Vec<_> = { from.iter().enumerate() }
            .map(|(at, giver)| {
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
                    (chosen.origin.0, into),
                ];
                Thread {
                    corners: corners.map(|(x, y)| (x * zoom, y * zoom)).into(),
                    leaves: false,
                }
            })
            .collect();
        if leaves {
            // The names stand on the right, so all of it is on the left.
            let edge = { items.iter() }
                .filter(|item| {
                    matches!(item.kind, Kind::Node(..) | Kind::Block(..)) && item.origin.1 >= top
                })
                .map(|item| item.origin.0)
                .fold(chosen.origin.0, f32::min);
            let (lane, out) = (edge - BESIDE, top + height * (count + 1.) / parts);
            let corners = [(chosen.origin.0, out), (lane, out), (lane, out)];
            threads.push(Thread {
                corners: corners.map(|(x, y)| (x * zoom, y * zoom)).into(),
                leaves: true,
            });
        }
        if threads.is_empty() {
            return None;
        }
        let threads = Threads {
            threads,
            zoom,
            ink: theme.tone(Family::Table).ink,
            ground: theme.canvas,
            shown: 1.,
        };
        let id = SharedString::from(format!("threads-{}", step.as_str()));
        let draws = Animation::new(DRAWS).with_easing(ease_out_quint());
        Some(
            threads
                .with_animation(id, draws, |mut threads, shown| {
                    threads.shown = shown;
                    threads
                })
                .into_any_element(),
        )
    }
}
