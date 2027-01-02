//! The steps of a subflow in their frame: what comes in stands on its upper
//! edge and what goes out on its lower one. The cards before and after it are
//! there but pale, so it is plain where the user is.
use super::*;
use crate::graph::Item;
use crate::style::Family;

/// From a neighbour to the edge of the frame.
const RUN: f32 = 44.;
/// From the lower edge to the step after it.
const AFTER: f32 = 34.;
/// How much wider the frame is than its steps.
const SIDE: f32 = 36.;
const CARD: (f32, f32) = (272., 60.);
const TERMINAL: (f32, f32) = (88., 28.);
const NAMES: f32 = 24.;
const PALE: f32 = 0.55;

/// What stands before or after the subflow in the workflow.
enum Neighbour<'a> {
    Step(&'a Node),
    Terminal { start: bool },
}

impl Neighbour<'_> {
    fn size(&self) -> (f32, f32) {
        match self {
            Self::Step(_) => CARD,
            Self::Terminal { .. } => TERMINAL,
        }
    }
}

type Value = (String, Scalar);

/// The values at one edge: the subflow's own names for them.
fn at_edge(child: &Draft, scope: Scope, given: impl Fn(&Id) -> bool) -> Vec<Value> {
    let variables = child.document().variables();
    let counts = file_form::name_counts(variables);
    { variables.iter() }
        .filter(|variable| variable.scope == scope && given(&variable.id))
        .map(|variable| (file_form::variable_label(variable, &counts), variable.ty))
        .collect()
}

fn family(ty: Scalar) -> Family {
    match ty {
        Scalar::DataTable => Family::Table,
        Scalar::Text => Family::Text,
        Scalar::Integer => Family::Number,
        Scalar::Boolean => Family::Logic,
        Scalar::FilePath | Scalar::FolderPath => Family::File,
        _ => Family::Neutral,
    }
}

/// The first name, and how many more there are.
fn names(values: Vec<Value>, selector: &'static str, theme: Theme) -> AnyElement {
    let all: Vec<_> = values.iter().map(|(name, _)| name.as_str()).collect();
    let all = all.join("\n");
    let more = values.len().saturating_sub(1);
    let Some((name, ty)) = values.into_iter().next() else {
        // Nothing goes in or out here, only the order of the steps.
        return div()
            .size(px(8.))
            .rounded_full()
            .bg(rgb(theme.meaningful_edge))
            .into_any_element();
    };
    let tone = theme.tone(family(ty));
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .role(Role::Label)
        .aria_label(all.replace('\n', ", "))
        .tooltip(rail::status_tip(theme, &all))
        .h(px(NAMES))
        .max_w(px(CARD.0))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded_full()
        // The line of the frame does not run through the name.
        .bg(rgb(tone.fill))
        .text_color(rgb(tone.ink))
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(
            { subflow_card::type_icon(ty).glyph(tone.ink) }
                .size(px(12.))
                .flex_none(),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .child(name),
        )
        .when(more > 0, |names| {
            names.child(div().flex_none().child(format!("+{more}")))
        })
        .into_any_element()
}

fn at((x, y): (f32, f32), (w, h): (f32, f32)) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

/// In the middle of this place, as wide as it likes.
fn centred(place: (f32, f32), what: AnyElement) -> Div {
    at(
        (place.0 - CARD.0 / 2., place.1 - NAMES / 2.),
        (CARD.0, NAMES),
    )
    .flex()
    .items_center()
    .justify_center()
    .child(what)
}

fn middle(item: &Item<'_>) -> (f32, f32) {
    let ((x, y), (w, h)) = (item.origin, item.size);
    (x + w / 2., y + h / 2.)
}

impl Studio {
    /// The icon, the name and what the step does, or its steps in small.
    fn step_face(&self, draft: &Draft, node: &Node, theme: Theme) -> Div {
        let tone = theme.tone(node_family(node));
        let title = draft.localized_title(node, self.locale).to_owned();
        let inside = self.inside(draft, node);
        let words = match flowchart_node_output::known(draft, node, self.locale) {
            Some(named) => named.line(),
            None => self.step_words(draft, node).0,
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .line_height(px(18.))
            .when(inside.is_none(), |face| {
                face.child(
                    div()
                        .flex_none()
                        .size(px(34.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(metrics::CARD_RADIUS))
                        .bg(rgb(tone.fill))
                        .child(node_icon(node).glyph(tone.ink).size(px(16.))),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .mr(px(28.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .map(|label| match inside {
                        Some(inside) => label.child(
                            { inside.view(node.id().as_str(), CARD.0 - 44., 1., theme) }.mt(px(3.)),
                        ),
                        None => label.child(
                            div()
                                .mr(px(20.))
                                .truncate()
                                .text_size(px(metrics::CAPTION))
                                .line_height(px(16.))
                                .text_color(rgb(theme.muted))
                                .child(words),
                        ),
                    }),
            )
    }

    /// The step of this subflow where the last run ended.
    fn failed_step_of(&self, visit: &Visit) -> Option<Id> {
        let at = self.stopped_inside(&visit.caller)?;
        let steps = subflow_steps::all(visit.child.document().body());
        let step = steps.into_iter().nth(at - 1)?;
        Some(step.id().clone())
    }

    /// The steps scrolled so that the one where the run stopped is in the middle.
    pub(super) fn bring_failed_step(&self, visit: &Visit) {
        let Some(step) = self.failed_step_of(visit) else {
            return;
        };
        let orientation = visit.child.editor().orientation();
        let graph = Graph::new(visit.child.root(), orientation);
        let at = { graph.items.iter() }
            .find(|item| matches!(item.kind, Kind::Node(node, _) if *node.id() == step))
            .map(middle);
        let Some((x, y)) = at else { return };
        let view = self.scroll.bounds().size / 2.;
        let above = match orientation {
            Orientation::Vertical => CARD.1,
            Orientation::Horizontal => 0.,
        };
        let far = |at: f32, half: Pixels| (half - px(at)).min(px(0.));
        let offset = point(far(x, view.width), far(y + above, view.height));
        visit.graph.set_offset(offset);
    }

    pub(super) fn child_graph(&self, visit: &Visit, theme: Theme, cx: &Context<Self>) -> Div {
        let child = &visit.child;
        let orientation = child.editor().orientation();
        let graph = Graph::new(child.root(), orientation);
        let ink = |_: crate::graph::Source<'_>, _: Option<usize>| theme.meaningful_edge.into();
        let paths = Self::graph_paths(&graph, orientation, 1., ink, |_, _| false);
        let (wide, high) = graph.size;
        let end = |start: bool| {
            { graph.items.iter() }
                .find(|item| match item.kind {
                    Kind::Start => start,
                    Kind::End => !start,
                    _ => false,
                })
                .map_or((0., 0.), middle)
        };
        let (first, mut last) = (end(true), end(false));
        let across = orientation == Orientation::Horizontal;
        // The line below the last step has room for the edge and for the way on.
        let below = last.1 - TERMINAL.1 / 2.;
        if !across {
            last.1 = below - AFTER;
        }

        let parent = self.document.editable();
        let place = parent.and_then(|parent| parent.root().locate(&visit.caller));
        let (mut before, mut after) = (None, None);
        if let Some((steps, at)) = place.filter(|_| !across) {
            let main = parent.is_some_and(|parent| steps.nodes == parent.document().body());
            let step = |at: Option<usize>, start: bool| match at.and_then(|at| steps.nodes.get(at))
            {
                Some(node) => Some(Neighbour::Step(node)),
                None => main.then_some(Neighbour::Terminal { start }),
            };
            before = step(at.checked_sub(1), true);
            after = step(Some(at + 1), false);
        }
        let above = before.as_ref().map_or(0., |one| one.size().1 + RUN);
        // Where the steps are in all of it.
        let (dx, dy) = match across {
            false => (SIDE, (above - first.1).max(0.)),
            true => (0., 0.),
        };
        let (frame, extent) = match across {
            false => (
                ((0., dy + first.1), (wide + 2. * SIDE, last.1 - first.1)),
                (
                    wide + 2. * SIDE,
                    dy + below + after.as_ref().map_or(0., |one| one.size().1),
                ),
            ),
            true => (((first.0, 0.), (last.0 - first.0, high)), (wide, high)),
        };
        let centre = dx + first.0;
        let pale = |one: Neighbour<'_>, top: f32| {
            let size = one.size();
            let place = (centre - size.0 / 2., top);
            let face = match one {
                Neighbour::Terminal { start } => {
                    let label = if start { Msg::FlowStart } else { Msg::FlowEnd };
                    let label = self.locale.label(label);
                    Self::flowchart_terminal(start, label.into(), 1., theme)
                }
                Neighbour::Step(node) => {
                    let parent = parent.expect("the workflow of this visit");
                    let card = div().id(SharedString::from(format!(
                        "subflow-beside-{}",
                        node.id().as_str()
                    )));
                    flowchart_card::base(card, 1., theme)
                        .size_full()
                        .border_1()
                        .child(self.step_face(parent, node, theme))
                        .into_any_element()
                }
            };
            at(place, size).opacity(PALE).child(face)
        };
        // What comes in meets the line of the first step.
        let begins = match before.is_some() {
            true => first.1 - RUN,
            false => first.1,
        };
        let run = at(
            (centre - 1., dy + begins),
            (2., first.1 + TERMINAL.1 / 2. - begins),
        )
        .bg(rgb(theme.meaningful_edge));
        let around: Vec<Div> = [
            before.map(|one| pale(one, 0.)),
            after.map(|one| pale(one, dy + below)),
            Some(
                at(frame.0, frame.1)
                    .debug_selector(|| "subflow-frame".into())
                    .rounded(px(metrics::PAGE / 2.))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .bg(gpui::rgba((theme.workspace << 8) | 0x80)),
            ),
            (!across).then_some(run),
        ]
        .into_iter()
        .flatten()
        .collect();

        let caller = parent.and_then(|parent| parent.node(&visit.caller));
        let (inputs, outputs) = match caller {
            Some(Node::Call {
                inputs, outputs, ..
            }) => (
                at_edge(child, Scope::Input, |id| inputs.contains_key(id)),
                at_edge(child, Scope::Output, |id| outputs.contains_key(id)),
            ),
            _ => (Vec::new(), Vec::new()),
        };
        let moved = |place: (f32, f32)| (place.0 + dx, place.1 + dy);
        let edges = [
            centred(moved(first), names(inputs, "subflow-given", theme)),
            centred(moved(last), names(outputs, "subflow-gives", theme)),
        ];

        let failed = self.failed_step_of(visit);
        let mut number = 0;
        let items = graph.items.into_iter().filter_map(|item| {
            let face = match item.kind {
                Kind::Node(node, _) => {
                    number += 1;
                    let name = child.localized_title(node, self.locale).to_owned();
                    let card = self
                        .child_card(visit, node, &name, cx)
                        .size_full()
                        .border_1()
                        .child(self.step_face(child, node, theme))
                        .child(
                            div()
                                .absolute()
                                .top(px(5.))
                                .right(px(6.))
                                .px(px(5.))
                                .rounded(px(metrics::CHIP_RADIUS))
                                .bg(rgb(theme.hover))
                                .text_size(px(metrics::CAPTION))
                                .line_height(px(14.))
                                .text_color(rgb(theme.muted))
                                .child(number.to_string()),
                        );
                    let mark = failed.as_ref().filter(|step| *step == node.id()).map(|_| {
                        let mark = in_memory_run::run_summary::TerminalMark::Failed;
                        flowchart_card::RunMark {
                            kind: "inside",
                            // Nothing opens it from here, so its word tells
                            // where the run stopped.
                            label: match node {
                                Node::Call { .. } => self.locale.label(Msg::Source(
                                    "Stopped inside this subflow",
                                    "Dừng ở bên trong quy trình con này",
                                )),
                                _ => mark.label(self.locale),
                            },
                            glyph: mark.glyph(theme),
                            ended: true,
                        }
                    });
                    flowchart_card::state(card, node.id().as_str(), false, mark, 1., theme)
                        .into_any_element()
                }
                Kind::Branch(label) => flowchart_paint::branch_caption(
                    orientation,
                    label == Msg::FlowThen || label == crate::model::TRY_ARM,
                    self.locale.label(label),
                    1.,
                )
                .text_color(rgb(theme.muted))
                .into_any_element(),
                Kind::Join => div()
                    .size_full()
                    .rounded_full()
                    .bg(rgb(theme.meaningful_edge))
                    .into_any_element(),
                // The edges of the frame are its start and its end.
                _ => return None,
            };
            Some(at(item.origin, item.size).child(face))
        });
        let steps: Vec<_> = items.collect();
        let extent = (px(extent.0), px(extent.1));
        div()
            .flex()
            .w_full()
            .h_full()
            .min_w(extent.0)
            .min_h(extent.1)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mx_auto()
                    .my_auto()
                    .w(extent.0)
                    .h(extent.1)
                    .children(around)
                    .child(at((dx, dy), (wide, high)).child(paths).children(steps))
                    .children(edges),
            )
    }
}
