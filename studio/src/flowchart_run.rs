//! Run evidence on the graph. Use the same visit and result fences as Steps.
use super::*;
use in_memory_run::RunningMark;
use in_memory_run::run_summary::TerminalMark;

impl Studio {
    /// Only counts from a published table. Never read a cell, a log, or the
    /// current value of a variable that a later step may have overwritten.
    pub(super) fn filter_counts(&self, node: &Node) -> Option<(usize, usize)> {
        use lensweft_editor::workflow::typed_table::{TypedTableConfig, saved_typed_table};
        let Node::Action {
            action: Action::Catalog(step),
            ..
        } = node
        else {
            return None;
        };
        if self.run_goes_on()
            || !matches!(saved_typed_table(step), Some(TypedTableConfig::Filter(_)))
            || !self.run_has_rows_of(node.id())
        {
            return None;
        }
        let (report, _) = self.last_run()?;
        let table = report
            .tables
            .iter()
            .find(|t| &t.node == node.id() && !t.overwritten_in_loop)?;
        let [input] = table.source_rows.as_slice() else {
            return None;
        };
        Some((table.rows, input.checked_sub(table.rows)?))
    }

    pub(super) fn run_strip(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if draft.view != View::Flowchart
            || (!self.run_goes_on() && self.results_summary().is_none())
        {
            return None;
        }
        let width = (self.graph_viewport_with_overview(shell).0 - 510.).min(260.);
        if width < 64. {
            return None;
        }
        let steps = subflow_steps::all(draft.root().nodes);
        let mut marks = Vec::with_capacity(steps.len());
        let mut ids = Vec::with_capacity(steps.len());
        let mut seen = false;
        let live = self.run_goes_on();
        let stop = self.canvas_stop_id();
        for node in steps {
            let id = node.id();
            let mark = if live {
                match self.running_mark(id) {
                    Some(RunningMark::Now | RunningMark::Next) => Some(theme.accent),
                    Some(RunningMark::Failed) => Some(theme.danger),
                    Some(RunningMark::Done) => Some(theme.success),
                    None => None,
                }
            } else if stop == Some(id) {
                Some(theme.muted)
            } else {
                match self.run_terminal_mark(id) {
                    Some(TerminalMark::Completed) => Some(theme.success),
                    Some(TerminalMark::Caught) => Some(theme.warning),
                    Some(TerminalMark::NotTaken) | None => None,
                    Some(_) => Some(theme.danger),
                }
            };
            seen |= mark.is_some();
            marks.push(mark.unwrap_or(theme.control_outline));
            ids.push(id.clone());
        }
        if !seen {
            return None;
        }
        let elapsed = self.canvas_elapsed();
        let width = width.min(28. * ids.len() as f32);
        let measured = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let place = measured.clone();
        let pin = DraftPin::for_draft(&self.document_session, draft);
        Some(
            div()
                .absolute()
                .left(px(10.))
                .bottom_0()
                .h(px(shell.canvas_bar()))
                .flex()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .rounded_full()
                        .bg(rgb(theme.node))
                        .px(px(8.))
                        .h(px(24.))
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(
                            div()
                                .id("canvas-run-strip")
                                .debug_selector(|| "canvas-run-strip".into())
                                .relative()
                                .h(px(22.))
                                .w(px(width))
                                .occlude()
                                .cursor_pointer()
                                .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
                                    let bounds = measured.get();
                                    if !bounds.contains(&event.position()) {
                                        return;
                                    }
                                    let x = f32::from(event.position().x - bounds.left());
                                    let Some(id) = ids.get((x / width * ids.len() as f32) as usize)
                                    else {
                                        return;
                                    };
                                    if !pin.same_steps(s) {
                                        return;
                                    }
                                    if live {
                                        s.show_running_node(id, w);
                                        c.notify();
                                        return;
                                    }
                                    let focus = s
                                        .canvas_controls
                                        .borrow()
                                        .get(&format!("node-{}", id.as_str()))
                                        .filter(|control| control.drawn)
                                        .map(|control| control.focus.clone());
                                    if let Some(focus) = focus {
                                        s.select_painted_card(
                                            Default::default(),
                                            (id, View::Flowchart, &pin, &focus),
                                            w,
                                            c,
                                        );
                                        s.keep_chosen_step_in_sight(w, c);
                                    }
                                }))
                                .child(
                                    canvas(
                                        move |bounds, _, _| place.set(bounds),
                                        move |bounds, (), w, _| {
                                            let pitch = width / marks.len() as f32;
                                            for (index, ink) in marks.into_iter().enumerate() {
                                                let at = point(
                                                    bounds.left()
                                                        + px((index as f32 + 0.5) * pitch),
                                                    bounds.center().y,
                                                );
                                                let rect = Bounds::centered_at(
                                                    at,
                                                    size(
                                                        px((pitch - 3.).max(pitch * 0.65)),
                                                        px(6.),
                                                    ),
                                                );
                                                w.paint_quad(
                                                    gpui::fill(rect, rgb(ink)).corner_radii(px(3.)),
                                                );
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                ),
                        )
                        .children(elapsed),
                )
                .into_any_element(),
        )
    }
}

/// Trace only a real incoming segment. A single pass when a step starts keeps
/// an unchanged, long-running step idle after the transition.
pub(super) fn incoming(
    graph: &Graph,
    direction: Orientation,
    id: &Id,
    zoom: f32,
    theme: Theme,
    reduced: bool,
) -> Option<AnyElement> {
    use gpui::{Animation, AnimationExt as _};
    let card = graph
        .items
        .iter()
        .find(|item| matches!(item.kind,Kind::Node(node,_) if node.id()==id))?;
    let (x, y) = card.origin;
    let vertical = direction == Orientation::Vertical;
    let tip = if vertical {
        (x + card.size.0 / 2., y)
    } else {
        (x, y + card.size.1 / 2.)
    };
    let line = graph
        .segments
        .iter()
        .find(|s| (s.to.0 - tip.0).abs() < 0.1 && (s.to.1 - tip.1).abs() < 0.1 && !s.quiet)?;
    let span = if vertical {
        y - line.from.1
    } else {
        x - line.from.0
    };
    if span <= 0. {
        return None;
    }
    let stroke = div()
        .absolute()
        .left(px(line.from.0 * zoom - 1.))
        .top(px(line.from.1 * zoom - 1.))
        .size(px(2.))
        .bg(rgb(theme.accent));
    let grow = move |el: Div, part: f32| {
        let length = px(span * zoom * part);
        if vertical { el.h(length) } else { el.w(length) }
    };
    if reduced {
        return Some(grow(stroke, 1.).into_any_element());
    }
    Some(
        stroke
            .with_animation(
                format!("incoming-{}", id.as_str()),
                Animation::new(std::time::Duration::from_millis(380)),
                grow,
            )
            .into_any_element(),
    )
}

/// Resolve each published scalar to a single writer. A final value cannot
/// describe an earlier writer, a previous iteration, or a rolled back attempt.
pub(super) fn scalar_sources(
    draft: &Draft,
    report: &lensweft_runtime::runtime_v1::RunReport,
) -> HashMap<Id, usize> {
    let mut writers = HashMap::new();
    let mut write = |id: &Id, step: &Id| {
        writers
            .entry(id.clone())
            .and_modify(|v| *v = None)
            .or_insert_with(|| Some(step.clone()));
    };
    for node in subflow_steps::all(draft.root().nodes) {
        match node {
            Node::Action {
                action: Action::Catalog(step),
                ..
            } => {
                for id in step.bindings().outputs.values() {
                    write(id, node.id());
                }
            }
            Node::Call { outputs, .. } => {
                for id in outputs.values() {
                    write(id, node.id());
                }
            }
            Node::ForEach { item, cells, .. } => {
                write(item, node.id());
                for cell in cells {
                    write(&cell.item, node.id());
                }
            }
            _ => {}
        }
    }
    report
        .outputs
        .iter()
        .enumerate()
        .filter_map(|(at, (id, _))| {
            let step = writers.get(id)?.as_ref()?;
            let Node::Action {
                action: Action::Catalog(action),
                ..
            } = draft.node(step)?
            else {
                return None;
            };
            (action.bindings().outputs.len() == 1).then(|| (step.clone(), at))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Evidence {
    pub row: Option<(String, String)>,
    pub time: Option<String>,
    pub stop: bool,
    pub skipped: bool,
}

/// The full spoken duration stays in the card label and tooltip. Reserve
/// the icon and the run mark before deciding whether the clock fits.
pub(super) fn title_clock<'a>(
    title: &str,
    time: &'a str,
    width: f32,
    scale: f32,
    cx: &App,
) -> (bool, Option<&'a str>) {
    let clock = match time {
        "under 0.1 s" => "< 0.1 s",
        "dưới 0,1 giây" => "< 0,1 s",
        _ => time,
    };
    let zoom = flowchart_paint::letters(scale);
    let available = (width - 20.) * scale - 29. * zoom - 22. * zoom.max(0.75) - 4.;
    let measure = |words: &str, weight, size| {
        let mut font = crate::style::interface_font();
        font.weight = weight;
        let system = cx.text_system();
        let id = system.resolve_font(&font);
        words
            .chars()
            .take(100)
            .map(|ch| {
                system
                    .advance(id, px(size), ch)
                    .map_or(size, |s| f32::from(s.width))
            })
            .sum::<f32>()
    };
    let name = measure(
        title,
        FontWeight::SEMIBOLD,
        flowchart_paint::title_size(metrics::BODY, zoom),
    );
    let total = name
        + 7. * zoom
        + measure(
            clock,
            FontWeight::NORMAL,
            flowchart_paint::caption_size(11., zoom),
        );
    (name > available, (total <= available).then_some(clock))
}

#[gpui::test]
fn card_names_take_priority_over_the_clock(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        for (words, time) in [
            (
                ["Trim text", "Log message", "Stop with your own error"],
                "under 0.1 s",
            ),
            (
                ["Cắt khoảng trắng", "Ghi thông báo", "Dừng với lỗi tự đặt"],
                "dưới 0,1 giây",
            ),
        ] {
            for name in words {
                let (wrap, clock) = title_clock(name, time, 216., 0.85, app);
                assert!(!wrap || clock.is_none());
                assert!(clock.is_none_or(|short| short.starts_with("< ")));
            }
            assert!(title_clock(words[2], time, 216., 0.85, app).1.is_none());
        }
    });
}
