//! A stop on the flowchart itself. What goes into the step that waits stands on
//! the line above its card: tables with a few of their rows, other values as
//! short words. The card stays at one place of the window from stop to stop;
//! the workflow moves under it.
use super::*;
use crate::graph::{Item as GraphItem, Kind, Room};
use crate::studio::adaptive::Shell;
use crate::studio::camera::Pose;
use crate::style::Family;
use lensweft_editor::workflow::column_identity::saved::used_names;
use std::collections::HashSet;

type Place = (f32, f32);

/// Sizes on the flowchart, before the zoom.
const TABLE: f32 = 300.;
const ALONE: f32 = 340.;
const LEAST: f32 = 180.;
/// Between two tables, for the line that goes on between them.
const APART: f32 = 36.;
const HEAD: f32 = 32.;
const LINE: f32 = 20.;
const FOOT: f32 = 7.;
const PILL: f32 = 26.;
const GAP: f32 = 10.;
/// From the lowest value to the card.
const INTO: f32 = 26.;
const INTO_TWO: f32 = 38.;
const EFFECT: f32 = 24.;
const CARD: Place = (272., 60.);

const ROWS: usize = 3;
const PILLS: usize = 3;
const COLUMN: (f32, f32) = (52., 118.);
/// About one letter of a cell.
const LETTER: f32 = 7.6;

/// How long the workflow takes to its new place, in seconds.
const MOVES: f32 = 0.18;
/// How far down the window the card stands.
const HEIGHT: f32 = 0.46;
/// Free ground around what is shown.
const ROUND: f32 = 14.;

/// How the flowchart lies at a stop.
pub(super) struct Scene {
    /// The way of the card to its place. None: the flowchart is as always.
    way: Option<Way>,
    /// The middle of the card at the first stop, from the edge of the window.
    /// Each later one comes to the same place, also in an arm of an If.
    middle: Option<f32>,
    /// How far the user has moved the canvas from there.
    moved: Point<Pixels>,
    drawn: RefCell<Vec<Id>>,
    rows: [FocusHandle; 2],
    close: FocusHandle,
}

struct Way {
    zoom: f32,
    /// Where the card was: from the edge of the window, and from the top of the
    /// canvas.
    from: Place,
    began: Instant,
    /// The room of the stop before, which closes.
    closing: Option<Room>,
}

impl Scene {
    pub(super) fn new(c: &App) -> Self {
        let stop = || c.focus_handle().tab_stop(true);
        Self {
            way: None,
            middle: None,
            moved: Point::default(),
            drawn: RefCell::default(),
            rows: [stop(), stop()],
            close: stop(),
        }
    }

    pub(super) fn holds(&self) -> bool {
        self.way.is_some()
    }

    /// The values that stand on the canvas.
    pub(super) fn drawn(&self) -> std::cell::Ref<'_, Vec<Id>> {
        self.drawn.borrow()
    }

    pub(super) fn stops(&self) -> impl Iterator<Item = FocusHandle> + use<> {
        self.rows.clone().into_iter().chain([self.close.clone()])
    }
}

struct Drawn {
    /// Its place in the list of values.
    row: usize,
    /// The columns that have room, with whether the step uses each, and how
    /// wide it is.
    columns: Vec<(usize, bool, f32)>,
    lines: usize,
}

/// What the canvas shows at a stop.
#[derive(Default)]
struct Plan {
    tables: Vec<Drawn>,
    width: f32,
    pills: Vec<usize>,
    effect: Option<String>,
}

impl Plan {
    fn tables_high(&self) -> f32 {
        let lines = self.tables.iter().map(|table| table.lines + 1).max();
        lines.map_or(0., |lines| HEAD + LINE * lines as f32 + FOOT)
    }

    fn room(&self, card: Id) -> Room {
        let pills = if self.pills.is_empty() { 0. } else { PILL };
        let both = if pills > 0. && !self.tables.is_empty() {
            GAP
        } else {
            0.
        };
        let forked = self.tables.len() == 2;
        let high = self.tables_high() + both + pills;
        let into = if forked { INTO_TWO } else { INTO };
        Room {
            card,
            before: if high > 0. { high + into } else { 0. },
            after: if self.effect.is_some() { EFFECT } else { 0. },
            forked,
        }
    }
}

/// The columns that a step works with, by name.
pub(super) fn used_columns(node: &Node) -> HashSet<String> {
    match node {
        Node::Action {
            action: Action::Catalog(step),
            ..
        } => used_names(step),
        _ => HashSet::new(),
    }
}

/// The columns with room in a table that is so wide: those that the step uses
/// come first, and all of them stand in the order of the table.
pub(super) fn fitting(
    names: &[String],
    first: &[Vec<String>],
    used: &HashSet<String>,
    width: f32,
) -> Vec<(usize, bool, f32)> {
    let wide = |at: usize| {
        let cells = first.iter().take(ROWS).filter_map(|row| row.get(at));
        let letters = cells.chain(names.get(at)).map(|cell| cell.chars().count());
        (letters.max().unwrap_or(0) as f32 * LETTER + 20.).clamp(COLUMN.0, COLUMN.1)
    };
    let is_used = |at: &usize| used.contains(&names[*at]);
    let (mut order, others): (Vec<_>, Vec<_>) = (0..names.len()).partition(is_used);
    order.extend(others);
    let mut left = width - 12.;
    let mut fits = Vec::new();
    for at in order {
        let wide = wide(at);
        if wide > left && !fits.is_empty() {
            break;
        }
        left -= wide;
        fits.push((at, is_used(&at), wide.min(width - 12.)));
    }
    fits.sort_by_key(|(at, ..)| *at);
    // What is left over goes to all of them.
    let more = left.max(0.) / fits.len().max(1) as f32;
    fits.iter_mut().for_each(|(_, _, wide)| *wide += more);
    fits
}

/// What a step does outside of the workflow, in a few quiet words.
pub(super) fn effect(draft: &Draft, node: &Node, locale: Locale) -> Option<String> {
    fn of(
        document: &lensweft_editor::WorkflowDocument,
        node: &Node,
        locale: Locale,
    ) -> Option<String> {
        let (action, step) = match node {
            Node::Action {
                action: action @ Action::Catalog(step),
                ..
            } => (action, step),
            Node::Call { subflow, .. } => {
                let mut subflows = document.subflows().iter();
                let called = subflows.find(|one| one.document.id() == subflow)?;
                let mut pending: Vec<_> = called.document.body().iter().rev().collect();
                while let Some(node) = pending.pop() {
                    if let Some(words) = of(document, node, locale) {
                        return Some(words);
                    }
                    pending.extend(node.arms().flat_map(|(_, nodes)| nodes));
                }
                return None;
            }
            _ => return None,
        };
        let (id, inputs) = (action.id(), &step.bindings().inputs);
        let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
        if id == "http.request" || id == "http.download" {
            let host = match inputs.get("host") {
                Some(lensweft_editor::Input::Text(host)) if !host.is_empty() => host.clone(),
                _ => say("a website", "một trang web"),
            };
            return Some(format!("{} {host}", say("Asks", "Hỏi")));
        }
        // JavaScript reaches nothing outside of the workflow.
        if id == lensweft_catalog::SCRIPT_PYTHON_ID {
            return Some(say("Runs Python", "Chạy Python"));
        }
        let descriptor = lensweft_catalog::resolve(id, Some(action.version())).ok()?;
        let lensweft_catalog::Kind::Action(kind) = &descriptor.kind else {
            return None;
        };
        use lensweft_catalog::Effect;
        let writes = kind.capabilities.contains(&"file.write");
        let file = || {
            inputs.values().find_map(|input| match input {
                lensweft_editor::Input::FilePath(path) => {
                    flowchart_node_output::file_name(path).map(str::to_owned)
                }
                _ => None,
            })
        };
        Some(match kind.effect {
            Effect::Pure | Effect::Read => return None,
            Effect::Conditional if !writes => return None,
            Effect::Destructive => say("Can delete something", "Có thể xóa dữ liệu"),
            _ if writes => match file() {
                Some(name) => format!("{} {name}", say("Writes", "Ghi")),
                None => say("Writes a file", "Ghi một tệp"),
            },
            _ => say(
                "Changes something outside of this workflow",
                "Thay đổi bên ngoài quy trình này",
            ),
        })
    }
    of(draft.document(), node, locale)
}

fn eased(part: f32) -> f32 {
    1. - (1. - part.clamp(0., 1.)).powi(3)
}

fn card<'a, 'n>(items: &'a [GraphItem<'n>], step: &Id) -> Option<&'a GraphItem<'n>> {
    items.iter().find(|item| match item.kind {
        Kind::Node(node, _) => node.id() == step,
        Kind::Block(steps, _) => steps.iter().any(|node| node.id() == step),
        _ => false,
    })
}

/// A stop as it is painted now.
pub(in crate::studio::in_memory_run) struct Shown {
    plan: Plan,
    /// The corner of the card that waits, from the corner of the canvas.
    card: Place,
    zoom: f32,
    /// How far everything has come to its place.
    part: f32,
    /// The canvas, from the edge of the window: x, width, height.
    canvas: (f32, Place),
    /// How much of it lies under the panels: from the right, from below.
    under: Place,
}

impl Studio {
    /// Looks where the next card is now, before anything moves.
    pub(super) fn hold_scene(&self, scene: &mut Scene, draft: &Draft, next: &Id, c: &App) {
        let flows = draft.view == View::Flowchart && draft.direction() == Orientation::Vertical;
        let Some(start) = self.world_to_screen((0., 0.)).filter(|_| flows) else {
            scene.way = None;
            return;
        };
        let zoom = self.flow_zoom();
        let graph = self.flow_graph(draft);
        let shown = draft.put_away_by(next).unwrap_or_else(|| next.clone());
        let Some(card) = card(&graph.items, &shown) else {
            scene.way = None;
            return;
        };
        let top = self.scroll.bounds().top();
        let rooms = self.navigation.rooms.borrow();
        let closing = rooms.iter().find(|room| room.card != shown).cloned();
        scene.way = Some(Way {
            zoom,
            from: (
                f32::from(start.x) + card.origin.0 * zoom,
                f32::from(start.y - top) + card.origin.1 * zoom,
            ),
            began: match c.reduce_motion() {
                // It is there already.
                true => c.background_executor().now() - Duration::from_secs(1),
                false => c.background_executor().now(),
            },
            closing,
        });
        let middle = f32::from(start.x) + (card.origin.0 + card.size.0 / 2.) * zoom;
        scene.middle.get_or_insert(middle);
        scene.moved = Point::default();
    }

    /// What this stop shows on the canvas when it has this much room.
    fn plan_of(
        &self,
        stepping: &Stepping,
        draft: &Draft,
        zoom: f32,
        (wide, high): Place,
    ) -> Option<Plan> {
        let stop = stepping.stop.as_ref()?;
        let node = draft.node(&stop.node)?;
        let mut plan = Plan {
            effect: effect(draft, node, self.locale),
            ..Plan::default()
        };
        if !flowchart_paint::show_detail(zoom)
            || draft.put_away_by(&stop.node).is_some()
            || !stepping.shows()
        {
            return Some(Plan::default());
        }
        let used = used_columns(node);
        let mut takes = reads(node);
        let mut seen = HashSet::new();
        takes.retain(|id| seen.insert(id.clone()));
        // The left table of a comparison stands at the left.
        let left = match node {
            Node::Action {
                action: Action::Catalog(step),
                ..
            } => match step.bindings().inputs.get("left") {
                Some(lensweft_editor::Input::Variable(id)) => Some(id),
                _ => None,
            },
            _ => None,
        };
        takes.sort_by_key(|id| Some(id) != left);
        let rows = takes.iter().filter_map(|id| {
            let mut rows = stepping.rows.iter();
            rows.position(|row| row.id == *id)
        });
        let (tables, values): (Vec<_>, Vec<_>) =
            rows.partition(|at| matches!(stepping.rows[*at].seen, Seen::Table { .. }));
        let room = wide / zoom - 2. * ROUND;
        let count = tables.len().min(2);
        plan.width = match count {
            0 => ALONE.min(room),
            1 => ALONE.min(room),
            _ => TABLE.min((room - APART) / 2.),
        };
        if plan.width >= LEAST {
            let tables = tables.into_iter().take(2).filter_map(|row| {
                let Seen::Table { names, first, .. } = &stepping.rows[row].seen else {
                    return None;
                };
                Some(Drawn {
                    row,
                    columns: fitting(names, first, &used, plan.width),
                    lines: first.len().min(ROWS),
                })
            });
            plan.tables = tables.collect();
        }
        plan.pills = values.into_iter().take(PILLS).collect();
        let above = plan.room(stop.node.clone()).before + Self::least_above();
        if above * zoom > high * HEIGHT {
            plan.tables.clear();
            plan.pills.clear();
        }
        Some(plan)
    }

    /// The line above the values with the place for a step.
    fn least_above() -> f32 {
        crate::graph::Graph::MIDDLE * 2. + 4.
    }

    /// Lays the flowchart for this frame. None: it lies as always.
    pub(in crate::studio::in_memory_run) fn stage(
        &self,
        active: &Active,
        shell: &Shell,
        window: &Window,
        c: &App,
    ) -> Option<Shown> {
        let none = || {
            self.hold_canvas(None, Vec::new());
            None
        };
        let Some(stepping) = &active.stepping else {
            return none();
        };
        stepping.scene.drawn.borrow_mut().clear();
        let (Some(way), Some(stop), Some(draft)) = (
            &stepping.scene.way,
            &stepping.stop,
            self.document.editable(),
        ) else {
            return none();
        };
        if draft.view != View::Flowchart || active.requested_stop || active.disconnected {
            return none();
        }
        let zoom = way.zoom;
        let area = shell.layout.canvas;
        let (behind, below) = self.canvas_behind(shell);
        let view = self.graph_viewport_with_overview(shell);
        let Some(plan) = self.plan_of(stepping, draft, zoom, view) else {
            return none();
        };
        let part = c.background_executor().now().duration_since(way.began);
        let part = part.as_secs_f32() / MOVES;
        if part < 1. {
            window.request_animation_frame();
        }
        let part = eased(part);
        let shown = { draft.put_away_by(&stop.node) }.unwrap_or_else(|| stop.node.clone());
        let mut opens = plan.room(shown.clone());
        // A room that was open here before does not open again.
        opens.before *= part;
        opens.after *= part;
        let mut rooms = vec![opens];
        if let Some(room) = way.closing.clone().filter(|_| part < 1.) {
            rooms.push(Room {
                before: room.before * (1. - part),
                after: room.after * (1. - part),
                forked: false,
                ..room
            });
        }
        // The rooms count before the flowchart is laid out.
        self.navigation.rooms.borrow_mut().clone_from(&rooms);
        let graph = self.flow_graph(draft);
        let Some(card) = card(&graph.items, &shown) else {
            return none();
        };
        // The whole of what stands above the card is to be seen as well.
        let half = match plan.tables.len() {
            2 => plan.width + APART / 2.,
            1 => plan.width / 2.,
            _ => card.size.0 / 2.,
        };
        let half = half.max(card.size.0 / 2.) * zoom + ROUND;
        let from = (way.from.0 - area.x as f32, way.from.1);
        let middle = { stepping.scene.middle }.map_or(view.0 / 2., |at| at - area.x as f32);
        let middle = middle.min(view.0 - half).max(half.min(view.0 / 2.));
        let low = view.1 - (CARD.1 + plan.room(shown).after) * zoom - ROUND;
        let to = (
            middle - card.size.0 * zoom / 2.,
            (view.1 * HEIGHT).min(low).max(ROUND).round(),
        );
        let now = |from: f32, to: f32| from + (to - from) * part;
        let at = (
            now(from.0, to.0) + f32::from(stepping.scene.moved.x),
            now(from.1, to.1) + f32::from(stepping.scene.moved.y),
        );
        let start = (at.0 - card.origin.0 * zoom, at.1 - card.origin.1 * zoom);
        drop(graph);
        self.hold_canvas(Some(Pose { start, zoom }), rooms);
        let on_canvas = { plan.tables.iter().map(|table| table.row) }.chain(plan.pills.clone());
        let on_canvas = on_canvas.map(|row| stepping.rows[row].id.clone());
        stepping.scene.drawn.borrow_mut().extend(on_canvas);
        Some(Shown {
            plan,
            card: at,
            zoom,
            part,
            canvas: (area.x as f32, (area.w as f32 + behind, area.h as f32)),
            under: (behind, below),
        })
    }

    /// The step in the flowchart that the run has not come to while it waits.
    pub(in crate::studio) fn is_ahead(&self, node: &Id) -> bool {
        let Some(active) = self.canvas_run() else {
            return false;
        };
        active.waits_before() != Some(node)
            && matches!(
                active.progress.stage(node),
                Some(progress::Stage::Waiting | progress::Stage::NotNeeded)
            )
    }

    /// The line from this step leads to what is ahead.
    pub(in crate::studio) fn leads_ahead(&self, node: &Id) -> bool {
        self.canvas_run().is_some_and(|active| {
            active.waits_before() == Some(node)
                || !matches!(
                    active.progress.stage(node),
                    None | Some(progress::Stage::Done | progress::Stage::Now)
                )
        })
    }

    fn canvas_run(&self) -> Option<&Active> {
        let panel = self.in_memory.as_ref().filter(|p| p.current(self))?;
        panel
            .active
            .as_ref()
            .filter(|a| !a.disconnected && (a.progress.shown || a.shows_stop()))
    }

    fn held_run(&self) -> Option<&Active> {
        self.navigation.held.get()?;
        let active = self.in_memory.as_ref()?.active.as_ref()?;
        active.shows_stop().then_some(active)
    }

    /// Its tables stand below it with their rows, so their names do not.
    pub(in crate::studio) fn gives_what_stands_there(&self, node: &Node) -> bool {
        let stepping = self.held_run().and_then(|active| active.stepping.as_ref());
        stepping.is_some_and(|stepping| {
            let drawn = stepping.scene.drawn();
            !drawn.is_empty() && results::made_by(node).iter().any(|id| drawn.contains(id))
        })
    }

    /// The user looks round the workflow. The next step brings it back.
    pub(in crate::studio::in_memory_run) fn move_held_canvas(
        &mut self,
        by: Point<Pixels>,
        c: &mut Context<Self>,
    ) {
        let extent = self.navigation.extent.get();
        let Some(stepping) = self.stepping_mut() else {
            return;
        };
        let Some(way) = &stepping.scene.way else {
            return;
        };
        let most = point(px(extent.0 * way.zoom), px(extent.1 * way.zoom));
        let moved = stepping.scene.moved + by;
        stepping.scene.moved = point(
            moved.x.clamp(-most.x, most.x),
            moved.y.clamp(-most.y, most.y),
        );
        c.notify();
    }

    /// The values over the canvas, above the cover that a run lays over it.
    pub(in crate::studio::in_memory_run) fn stop_on_canvas(
        &self,
        active: &Active,
        shown: &Shown,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Div> {
        let stepping = active.stepping.as_ref().filter(|it| it.shows())?;
        let draft = self.document.editable()?;
        let (x, (wide, high)) = shown.canvas;
        let (z, plan) = (shown.zoom, &shown.plan);
        let middle = shown.card.0 + CARD.0 * z / 2.;
        let into = if plan.tables.len() == 2 {
            INTO_TWO
        } else {
            INTO
        };
        // From the card upwards, as the room opens.
        let bottom = shown.card.1 - into * z * shown.part;
        let pills = if plan.pills.is_empty() { 0. } else { PILL };
        let tables_bottom = match pills > 0. && !plan.tables.is_empty() {
            true => bottom - (pills + GAP) * z,
            false => bottom,
        };
        let top = tables_bottom - plan.tables_high() * z;
        let size = flowchart_paint::caption_size(metrics::CAPTION, z);
        let fades = shown.part;
        let mut layer = div()
            .absolute()
            .top_0()
            .left(px(x))
            .w(px(wide - shown.under.0))
            .h(px(high))
            .overflow_hidden()
            .text_size(px(size))
            .line_height(px(LINE * z));
        let two = plan.tables.len() == 2;
        let lefts: Vec<f32> = match two {
            true => vec![
                middle - (plan.width + APART / 2.) * z,
                middle + APART / 2. * z,
            ],
            false => vec![middle - plan.width / 2. * z],
        };
        layer = layer.child(self.stop_threads(
            draft,
            stepping,
            shown,
            (&lefts, top, tables_bottom),
            theme,
        ));
        for (at, (table, left)) in plan.tables.iter().zip(&lefts).enumerate() {
            let ink = theme.yarn().tables[at];
            let view = self.stop_table(stepping, table, (at, ink), z, theme, c);
            layer = layer.child(
                view.absolute()
                    .left(px(*left))
                    .top(px(top))
                    .w(px(plan.width * z))
                    .opacity(fades),
            );
        }
        if !plan.pills.is_empty() {
            let pills = plan.pills.iter().map(|at| {
                let row = &stepping.rows[*at];
                self.stop_pill(row, z, theme)
            });
            let room = plan.width.max(TABLE) * 1.4 * z;
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(middle - room / 2.))
                    .w(px(room))
                    .top(px(bottom - PILL * z))
                    .h(px(PILL * z))
                    .flex()
                    .justify_center()
                    .gap(px(8. * z))
                    .opacity(fades)
                    .children(pills),
            );
        }
        if let Some(words) = &plan.effect {
            layer = layer.child(
                div()
                    .debug_selector(|| "stop-effect".into())
                    .absolute()
                    .left(px(shown.card.0 + 2. * z))
                    .top(px(shown.card.1 + (CARD.1 + 3.) * z))
                    .max_w(px(CARD.0 * z))
                    .flex()
                    .items_center()
                    .gap(px(5. * z))
                    .pr(px(6. * z))
                    .bg(rgb(theme.canvas))
                    .text_color(rgb(theme.muted))
                    .opacity(fades)
                    .child(Icon::Start.glyph(theme.muted).size(px(10. * z)).flex_none())
                    .child(
                        div()
                            .id("stop-effect-words")
                            .role(Role::Label)
                            .aria_label(words.clone())
                            .min_w_0()
                            .truncate()
                            .child(words.clone()),
                    ),
            );
        }
        Some(layer.children(self.whole_table(stepping, shown, theme, c)))
    }

    fn stop_pill(&self, row: &Row, z: f32, theme: Theme) -> Stateful<Div> {
        let family = match &row.seen {
            Seen::Text { icon, .. } if *icon == Icon::Hash => Family::Number,
            Seen::Text { path: true, .. } => Family::File,
            Seen::Hidden => Family::Neutral,
            _ => Family::Text,
        };
        let tone = theme.tone(family);
        let selector = format!("stop-value-{}", row.id.as_str());
        let said = row.seen.said(self.locale);
        // What it was in the round before.
        let was = { row.was.as_ref() }
            .filter(|_| !matches!(row.seen, Seen::Hidden))
            .map(|was| was.line(self.locale));
        let before = was.as_ref().map(|was| match self.locale {
            Locale::En => format!(". Before: {was}"),
            Locale::Vi => format!(". Trước đó: {was}"),
        });
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Label)
            .aria_label(match said.is_empty() {
                true => row.name.clone(),
                false => format!("{}. {said}{}", row.name, before.unwrap_or_default()),
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6. * z))
            .h_full()
            .max_w(px(300. * z))
            .px(px(10. * z))
            .rounded_full()
            .bg(rgb(theme.canvas))
            .child(div().absolute().inset_0().rounded_full().bg(rgb(tone.fill)))
            .child(
                row.seen
                    .icon()
                    .glyph(tone.ink)
                    .size(px(12. * z))
                    .flex_none(),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .max_w(px(120. * z))
                    .truncate()
                    .text_color(rgb(tone.ink))
                    .child(row.name.clone()),
            )
            .children(was.map(|was| {
                div()
                    .relative()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(theme.muted))
                    .child(format!("{was} →"))
            }))
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(tone.ink))
                    .child(row.seen.line(self.locale)),
            )
    }

    fn stop_table(
        &self,
        stepping: &Stepping,
        table: &Drawn,
        (at, ink): (usize, u32),
        z: f32,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let row = &stepping.rows[table.row];
        let Seen::Table {
            rows,
            columns,
            names,
            first,
        } = &row.seen
        else {
            return div().id("stop-table");
        };
        // Which part of the columns is here, when it is not all of them.
        let (here, all) = (table.columns.len(), *columns);
        let part = (here < all).then(|| match self.locale {
            Locale::En => format!("{here} of {all} columns · "),
            Locale::Vi => format!("{here} trong {all} cột · "),
        });
        let count = part.unwrap_or_default() + &results::row_words(*rows, self.locale);
        let whole = stepping.stop.as_ref().is_some_and(|stop| {
            let mut whole = stop.whole.iter();
            *rows > 0 && whole.any(|(id, _)| *id == row.id)
        });
        let id = row.id.clone();
        let button = format!("stop-rows-{}", row.id.as_str());
        let open = self
            .locale
            .label(Msg::Source("Show all rows", "Xem mọi hàng"));
        let count = match whole {
            true => {
                let item = button_base(theme, button.clone())
                    .debug_selector(move || button)
                    .track_focus(&stepping.scene.rows[at])
                    .aria_label(format!("{count}. {open}"))
                    .tooltip(commands::tip(theme, open))
                    .h(px((HEAD - 8.) * z))
                    .px(px(6. * z))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .text_color(rgb(theme.muted))
                    .hover(move |it| it.bg(rgb(theme.hover)).text_color(rgb(theme.ink)))
                    .on_mouse_down(MouseButton::Left, |_, w, c| {
                        w.prevent_default();
                        c.stop_propagation();
                    })
                    .child(count.clone())
                    .child(Icon::Collapsed.glyph(theme.muted).size(px(10. * z)));
                pressed(item, c, move |s, w, c| s.open_whole(&id, w, c)).into_any_element()
            }
            false => div()
                .px(px(6. * z))
                .text_color(rgb(theme.muted))
                .child(count.clone())
                .into_any_element(),
        };
        let line = |cells: &[String], heads: bool| {
            let cells = table.columns.iter().map(|(at, used, wide)| {
                let cell = cells.get(*at).map(String::as_str).unwrap_or_default();
                div()
                    .flex_none()
                    .w(px(wide * z))
                    .h_full()
                    .px(px(8. * z))
                    .truncate()
                    .when(*used, |cell| {
                        cell.bg(gpui::Hsla::from(rgb(ink)).opacity(0.11))
                    })
                    .when(heads, |cell| cell.font_weight(FontWeight::SEMIBOLD))
                    .child(run_results::readable(cell))
            });
            div()
                .flex()
                .flex_none()
                .h(px(LINE * z))
                .px(px(6. * z))
                .when(!heads, |line| {
                    line.border_t_1().border_color(rgb(theme.border))
                })
                .children(cells)
        };
        let selector = format!("stop-table-{}", row.id.as_str());
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(format!(
                "{}. {count}",
                row.name,
                count = results::row_words(*rows, self.locale)
            ))
            .block_mouse_except_scroll()
            .flex()
            .flex_col()
            .pb(px(FOOT * z - 2.))
            .rounded(px(9. * z))
            .border_1()
            .border_color(rgb(ink))
            .bg(rgb(theme.workspace))
            .shadow(theme.floats())
            .text_color(rgb(theme.ink))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6. * z))
                    .h(px(HEAD * z))
                    .pl(px(12. * z))
                    .pr(px(6. * z))
                    .child(Icon::Table.glyph(ink).size(px(13. * z)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ink))
                            .child(row.name.clone()),
                    )
                    .child(count),
            )
            .child(line(names, true))
            .children(first.iter().take(table.lines).map(|row| line(row, false)))
    }

    /// The way of each table from the step that gave it, and into the card.
    fn stop_threads(
        &self,
        draft: &Draft,
        stepping: &Stepping,
        shown: &Shown,
        (lefts, top, bottom): (&[f32], f32, f32),
        theme: Theme,
    ) -> impl IntoElement + use<> {
        let z = shown.zoom;
        let plan = &shown.plan;
        let mut lines: Vec<(Vec<Place>, gpui::Hsla)> = Vec::new();
        let graph = self.flow_graph(draft);
        let start = self.navigation.held.get().map_or((0., 0.), |it| it.start);
        let uses = data_page::uses(draft.document());
        let two = plan.tables.len() == 2;
        let middle = shown.card.0 + CARD.0 * z / 2.;
        for (at, (table, left)) in plan.tables.iter().zip(lefts).enumerate() {
            let ink = gpui::Hsla::from(rgb(theme.yarn().tables[at])).opacity(shown.part);
            let center = left + plan.width * z / 2.;
            let id = &stepping.rows[table.row].id;
            let givers = uses.get(id).map(|uses| uses.writers.as_slice());
            let givers = givers.unwrap_or_default().iter();
            let above = shown.card.1;
            let giver = givers
                .filter_map(|node| {
                    let card = card(&graph.items, node.id())?;
                    let corner = (start.0 + card.origin.0 * z, start.1 + card.origin.1 * z);
                    (corner.1 < above).then_some((corner, card.size))
                })
                .max_by(|a, b| a.0.1.total_cmp(&b.0.1));
            if let Some((corner, size)) = giver {
                let right = two && at == 1;
                let edge = match right {
                    true => corner.0 + size.0 * z,
                    false => corner.0,
                };
                // Clear of the cards that stand between them.
                let lane = match right {
                    true => center.max(edge + 16. * z),
                    false => center.min(edge - 16. * z),
                };
                let lane = match two {
                    true => lane,
                    // Straight below its step the line itself leads into it.
                    false => left + 18. * z,
                };
                let straight = !two && {
                    let gap = shown.card.1 - corner.1 - size.1 * z;
                    let room = plan.room(id.clone()).before * shown.part;
                    gap < (room + Self::least_above() + 8.) * z
                };
                if !straight {
                    let out = corner.1 + size.1 * z / 2.;
                    lines.push((vec![(edge, out), (lane, out), (lane, top)], ink));
                }
            }
            if two {
                let side = if at == 0 { -1. } else { 1. };
                let enter = middle + side * 64. * z;
                let turn = (bottom + shown.card.1) / 2.;
                lines.push((
                    vec![
                        (center, bottom),
                        (center, turn),
                        (enter, turn),
                        (enter, shown.card.1),
                    ],
                    ink,
                ));
            }
        }
        gpui::canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                for (corners, ink) in lines {
                    let line = flowchart_threads::rounded(&corners, 14. * z);
                    let mut path = gpui::PathBuilder::stroke(px(1.75 * z.clamp(0.75, 1.2)));
                    let place = |at: Place| bounds.origin + point(px(at.0), px(at.1));
                    path.move_to(place(line[0]));
                    for at in &line[1..] {
                        path.line_to(place(*at));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Opens all rows of a table that goes into the step, where Results are.
    fn open_whole(&mut self, id: &Id, w: &mut Window, c: &mut Context<Self>) {
        let locale = self.locale;
        let Some(stepping) = self.stepping_mut() else {
            return;
        };
        let table = stepping.stop.as_ref().and_then(|stop| {
            let mut whole = stop.whole.iter();
            Some(whole.find(|(one, _)| one == id)?.1.clone())
        });
        let Some(table) = table else {
            return;
        };
        let view = RowsView::new(table, None, locale, w, c);
        w.focus(&view.focus_handle(c), c);
        stepping.whole = Some((id.clone(), view));
        c.notify();
    }

    /// True when a table was open.
    pub(in crate::studio::in_memory_run) fn close_whole(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(stepping) = self.stepping_mut() else {
            return false;
        };
        let Some((id, _)) = stepping.whole.take() else {
            return false;
        };
        let drawn = stepping.scene.drawn().iter().position(|one| *one == id);
        let back = drawn.and_then(|at| stepping.scene.rows.get(at));
        w.focus(back.unwrap_or(&stepping.next), c);
        c.notify();
        true
    }

    pub(in crate::studio::in_memory_run) fn whole_has_focus(&self, w: &Window, c: &App) -> bool {
        let active = self.in_memory.as_ref().and_then(|it| it.active.as_ref());
        active
            .and_then(|active| active.stepping.as_ref()?.whole.as_ref())
            .is_some_and(|(_, view)| view.focus_handle(c).contains_focused(w, c))
    }

    fn whole_table(
        &self,
        stepping: &Stepping,
        shown: &Shown,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Div> {
        let (id, view) = stepping.whole.as_ref()?;
        let row = stepping.rows.iter().find(|row| row.id == *id)?;
        let (_, (wide, high)) = shown.canvas;
        let under = shown.under.1;
        // Below the card, so the step and what goes into it stay in sight.
        let room = high - under - shown.card.1 - (CARD.1 + EFFECT) * shown.zoom;
        let least = 200_f32.min(high - under);
        let close = self.locale.label(Msg::Source("Close", "Đóng"));
        let button = button_base(theme, "stop-whole-close")
            .debug_selector(|| "stop-whole-close".into())
            .track_focus(&stepping.scene.close)
            .aria_label(close)
            .tooltip(commands::tip(theme, close))
            .size(px(28.))
            .justify_center()
            .hover(move |it| it.bg(rgb(theme.hover)))
            .child(Icon::Close.glyph(theme.ink).size(px(14.)));
        let button = pressed(button, c, |s, w, c| {
            s.close_whole(w, c);
        });
        Some(
            div()
                .debug_selector(|| "stop-whole".into())
                .occlude()
                .absolute()
                .bottom(px(under))
                .left(px(8.))
                .w(px(wide - shown.under.0 - 16.))
                .h(px(room.max(least)))
                .flex()
                .flex_col()
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.workspace))
                .shadow(theme.floats())
                .text_size(px(metrics::BODY))
                .line_height(px(18.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .h(px(40.))
                        .pl_3()
                        .pr_2()
                        .child(Icon::Table.glyph(theme.muted).flex_none())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(row.name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_color(rgb(theme.muted))
                                .child(row.seen.line(self.locale)),
                        )
                        .child(button),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .px_2()
                        .pb_2()
                        .child(view.view(&row.name, c)),
                ),
        )
    }
}
