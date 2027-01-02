//! A card that runs a subflow: its steps in small, where a run stopped among
//! them, and what they reach outside the workflow. All of it is read from the
//! steps inside and from what the card gives them.
use super::home::sketch::{Scale, Sketch, Went, picture};
use super::*;
use lensweft_editor::{Input, Scalar, WorkflowDocument};
use lensweft_runtime::runtime_v1;

/// How high a step is in the small picture, and how far apart they are.
const TILE: f32 = 22.;
const GAP: f32 = 14.;
/// Below the card there are the edges of two more: it holds steps.
const SHEETS: [(f32, f32); 2] = [(20., 7.), (10., 3.5)];

/// Of so many steps the card looks for what they reach. Calls in calls can be
/// very many.
const LOOKED_AT: usize = 400;

/// What a step inside reaches outside the workflow.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Reached {
    Web(String),
    File(String),
    Python,
}

impl Reached {
    fn icon(&self) -> Icon {
        match self {
            Self::Web(_) => Icon::Globe,
            Self::File(_) => Icon::File,
            Self::Python => Icon::Code,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Web(host) => host,
            Self::File(name) => name,
            Self::Python => "Python",
        }
    }

    /// A screen reader says no name of a file, as on every card.
    fn aloud(&self, locale: Locale) -> &str {
        match self {
            Self::File(_) => locale.label(Msg::Source("a file", "một tệp")),
            _ => self.name(),
        }
    }
}

/// What the steps of the subflow reach, each thing once and in their order. A
/// value that the card gives a subflow counts only when it is written there.
pub(super) fn reaches(document: &WorkflowDocument, call: &Node) -> Vec<Reached> {
    type Given<'a> = HashMap<&'a Id, &'a Input>;
    fn walk<'a>(
        document: &'a WorkflowDocument,
        body: &'a [Node],
        given: &Given<'a>,
        left: &mut usize,
        found: &mut Vec<Reached>,
    ) {
        for node in subflow_steps::all(body) {
            let Some(less) = left.checked_sub(1) else {
                return;
            };
            *left = less;
            let known = |input: &'a Input| match input {
                Input::Variable(id) => given.get(id).copied(),
                input => Some(input),
            };
            match node {
                Node::Call {
                    subflow, inputs, ..
                } => {
                    let inner = inputs.iter();
                    let inner = inner.filter_map(|(id, input)| Some((id, known(input)?)));
                    if let Some(subflow) = document.subflow(subflow) {
                        let body = subflow.document.body();
                        walk(document, body, &inner.collect(), left, found);
                    }
                }
                Node::Action { action, .. } => {
                    let (id, version) = (action.id(), action.version());
                    if runtime_v1::needs_python(id, version) {
                        found.push(Reached::Python);
                    }
                    let Action::Catalog(action) = action else {
                        continue;
                    };
                    let inputs = &action.bindings().inputs;
                    if runtime_v1::needs_web(id, version)
                        && let Some(Input::Text(host)) = inputs.get("host").and_then(known)
                        && !host.trim().is_empty()
                    {
                        found.push(Reached::Web(host.trim().to_owned()));
                    }
                    let files = inputs.values().filter_map(known);
                    found.extend(files.filter_map(|input| {
                        match input {
                            Input::FilePath(path) => {
                                flowchart_node_output::file_name(path.as_ref())
                                    .map(|name| Reached::File(name.to_owned()))
                            }
                            _ => None,
                        }
                    }));
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    let call = std::slice::from_ref(call);
    walk(
        document,
        call,
        &HashMap::new(),
        &mut { LOOKED_AT },
        &mut found,
    );
    let mut once: Vec<Reached> = Vec::new();
    for one in found {
        if !once.contains(&one) {
            once.push(one);
        }
    }
    once
}

pub(super) type Passed = (Id, String, Scalar);
pub(super) type Writers = HashMap<Id, Vec<Id>>;

/// These relationships depend only on the authored workflow. The caller
/// supplies run marks, highlighting, and geometry when drawing them.
pub(super) struct CardData {
    draft: Rc<()>,
    revision: u64,
    pub(super) writers: Writers,
    passed: HashMap<Id, Vec<Passed>>,
    reached: HashMap<Id, Vec<Reached>>,
}

impl CardData {
    pub(super) fn for_draft(cache: &RefCell<Option<Rc<Self>>>, draft: &Draft) -> Rc<Self> {
        let mut cache = cache.borrow_mut();
        if let Some(data) = cache.as_ref()
            && Rc::ptr_eq(&data.draft, &draft.debugger_draft)
            && data.revision == draft.document().revision()
        {
            return data.clone();
        }
        let data = Rc::new(Self::new(draft));
        cache.replace(data.clone());
        data
    }

    fn new(draft: &Draft) -> Self {
        let document = draft.document();
        let uses = data_page::uses(document);
        let variables = document.variables();
        let counts = file_form::name_counts(variables);
        let mut passed = HashMap::new();
        let mut reached = HashMap::new();
        let mut pending = vec![(document.body(), true)];
        while let Some((steps, root)) = pending.pop() {
            for (at, node) in steps.iter().enumerate() {
                let next = steps.get(at + 1);
                let call = |node: &Node| matches!(node, Node::Call { .. });
                if call(node) {
                    reached.insert(node.id().clone(), reaches(document, node));
                }
                if call(node) || matches!(node, Node::Action { .. }) && next.is_some_and(call) {
                    let made = results::made_by(node);
                    let readers = next.map(|next| subflow_steps::all(std::slice::from_ref(next)));
                    let names: Vec<_> = variables
                        .iter()
                        .filter(|variable| made.contains(&&variable.id))
                        .filter(|variable| match &readers {
                            Some(next) => uses.get(&variable.id).is_some_and(|uses| {
                                uses.readers
                                    .iter()
                                    .any(|reader| next.iter().any(|step| step.id() == reader.id()))
                            }),
                            None => root && variable.scope == lensweft_editor::Scope::Output,
                        })
                        .map(|variable| {
                            let name = file_form::variable_label(variable, &counts);
                            (variable.id.clone(), name, variable.ty)
                        })
                        .collect();
                    if !names.is_empty() {
                        passed.insert(node.id().clone(), names);
                    }
                }
                pending.extend(node.arms().map(|(_, nodes)| (nodes, false)));
            }
        }
        let writers = uses
            .into_iter()
            .filter(|(_, uses)| !uses.writers.is_empty())
            .map(|(id, uses)| {
                let writers = uses.writers.into_iter().map(|node| node.id().clone());
                (id.clone(), writers.collect())
            })
            .collect();
        Self {
            draft: draft.debugger_draft.clone(),
            revision: document.revision(),
            writers,
            passed,
            reached,
        }
    }

    /// What goes into the next card, or out of the workflow at its end.
    pub(super) fn passed_on(&self, step: &Id) -> &[Passed] {
        self.passed.get(step).map_or(&[], Vec::as_slice)
    }

    pub(super) fn reached(&self, step: &Id) -> &[Reached] {
        self.reached.get(step).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn type_icon(ty: Scalar) -> Icon {
    match ty {
        Scalar::DataTable => Icon::Table,
        Scalar::FilePath => Icon::File,
        Scalar::FolderPath => Icon::Resources,
        Scalar::Boolean => Icon::Toggle,
        Scalar::Integer => Icon::Hash,
        Scalar::Date => Icon::Calendar,
        Scalar::Json => Icon::Json,
        Scalar::List | Scalar::Record => Icon::List,
        Scalar::Text => Icon::FormatText,
        Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession => Icon::SystemSession,
    }
}

/// The edges of the cards that lie under this one.
pub(super) fn sheets(zoom: f32, theme: Theme) -> impl Iterator<Item = Div> {
    SHEETS.into_iter().map(move |(inset, below)| {
        div()
            .absolute()
            .left(px(inset * zoom))
            .right(px(inset * zoom))
            .bottom(px(-below * zoom))
            .h(px(20. * zoom))
            .rounded(px(flowchart_paint::CARD_RADIUS * zoom))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.node))
    })
}

/// In place of the line of words on such a card.
pub(super) struct Inside {
    pub(super) sketch: Sketch,
    pub(super) went: Went,
    /// Where a run stopped, in words.
    pub(super) stopped: Option<String>,
}

pub(super) fn scale(zoom: f32) -> Scale {
    Scale {
        tile: TILE * zoom,
        gap: GAP * zoom,
        high: TILE * zoom,
        dot: false,
        bare: true,
        ..Scale::SMALL
    }
}

impl Studio {
    /// The place, from 1, of the step where the last run stopped inside the
    /// subflow that this step runs.
    pub(super) fn stopped_inside(&self, call: &Id) -> Option<usize> {
        if self.canvas_run_active()
            || self.canvas_loop_step(call)
            || self.last_failed_step() != Some(call)
        {
            return None;
        }
        let draft = self.document.editable()?;
        let subflow = &draft.called(draft.node(call)?)?.document;
        subflow_steps::place_inside(draft.document(), subflow, self.failed_inside()?)
    }

    pub(super) fn inside(&self, draft: &Draft, node: &Node) -> Option<Inside> {
        let subflow = &draft.called(node)?.document;
        let sketch = Sketch::of(subflow.body(), &|_| String::new());
        if sketch.beads.is_empty() {
            return None;
        }
        let at = self.stopped_inside(node.id());
        let at = at.and_then(|at| u32::try_from(at).ok());
        Some(Inside {
            stopped: at.map(|at| match self.locale {
                Locale::En => format!("Stopped at step {at} of {}", sketch.steps),
                Locale::Vi => format!("Dừng ở bước {at} trên {}", sketch.steps),
            }),
            went: at.map_or(Went::Unknown, Went::To),
            sketch,
        })
    }

    /// Beside a card of the main way: the first thing that its steps reach, on
    /// a dotted line, and how many more there are.
    pub(super) fn reached_beside(
        &self,
        node: &Node,
        reached: &[Reached],
        // The middle of the right edge of the card, at this zoom.
        edge: (f32, f32),
        zoom: f32,
        theme: Theme,
    ) -> Option<AnyElement> {
        const HIGH: f32 = 22.;
        const LINE: f32 = 26.;
        const WIDEST: f32 = 230.;
        if !flowchart_paint::show_detail(zoom) {
            return None;
        }
        let first = reached.first()?.clone();
        let more = reached.len() - 1;
        let letters = flowchart_paint::letters(zoom);
        let free = self
            .world_to_screen((edge.0 / zoom, edge.1 / zoom))
            .map_or(WIDEST * letters, |at| {
                f32::from(self.clear_view().right() - at.x) - 8.
            });
        let wide = free.min(WIDEST * letters);
        if wide < 110. * letters {
            return None;
        }
        let names: Vec<_> = reached.iter().map(Reached::name).collect();
        let tip = names.join("\n");
        let selector = format!("flowchart-reached-{}", node.id().as_str());
        let ink = theme.meaningful_edge;
        let line = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let y = bounds.center().y;
                let mut x = bounds.left() + px(2.);
                while x < bounds.right() {
                    let dot = Bounds::centered_at(point(x, y), size(px(2.), px(2.)));
                    window.paint_quad(gpui::fill(dot, rgb(ink)).corner_radii(px(1.)));
                    x += px(5.);
                }
            },
        );
        let label = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6. * letters))
            .tooltip(rail::status_tip(theme, &tip))
            .child(
                div()
                    .flex_none()
                    .size(px(HIGH * letters))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.node))
                    .child(first.icon().glyph(theme.ink).size(px(12. * letters))),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(first.name().to_owned()),
            )
            .when(more > 0, |label| {
                label.child(div().flex_none().child(format!("+{more}")))
            });
        Some(
            div()
                .absolute()
                .left(px(edge.0))
                .top(px(edge.1 - HIGH / 2. * letters))
                .h(px(HIGH * letters))
                .max_w(px(wide))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(px(flowchart_paint::caption_size(metrics::CAPTION, zoom)))
                .text_color(rgb(theme.muted))
                .child(line.flex_none().w(px(LINE * letters)).h_full())
                .child(label)
                .into_any_element(),
        )
    }

    /// The same for a screen reader, with the card itself.
    pub(super) fn reached_aloud(&self, reached: &[Reached]) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        for one in reached {
            let name = one.aloud(self.locale);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        (!names.is_empty()).then(|| {
            let uses = self.locale.label(Msg::Source("Uses", "Dùng"));
            format!("{uses} {}", names.join(", "))
        })
    }
}

impl Inside {
    /// Its steps, and beside them where the run stopped.
    pub(super) fn view(self, step: &str, room: f32, zoom: f32, theme: Theme) -> Div {
        let caption = flowchart_paint::caption_size(metrics::CAPTION, zoom);
        let words = self.stopped.as_ref();
        let words = words.map_or(0., |words| {
            words.chars().count() as f32 * caption * 0.56 + 10. * zoom
        });
        let selector = format!("flowchart-inside-{step}");
        let stopped = format!("flowchart-stopped-inside-{step}");
        div()
            .debug_selector(move || selector)
            .flex()
            .items_center()
            .gap(px(10. * zoom))
            .child(picture(
                &self.sketch,
                self.went,
                scale(zoom),
                (room - words).max(TILE * zoom),
                theme,
            ))
            .children(self.stopped.map(|words| {
                div()
                    .debug_selector(move || stopped)
                    .min_w_0()
                    .truncate()
                    .text_size(px(caption))
                    .text_color(rgb(theme.danger))
                    .child(words)
            }))
    }
}

#[cfg(test)]
#[path = "subflow_card_test.rs"]
mod tests;
