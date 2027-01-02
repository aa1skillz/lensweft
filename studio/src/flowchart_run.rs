//! Run evidence on the graph. Use the same visit and result fences as Steps.
use super::*;
use in_memory_run::RunningMark;
use in_memory_run::run_summary::TerminalMark;

pub(super) fn loop_steps(nodes: &[Node]) -> std::collections::HashSet<Id> {
    fn visit(nodes: &[Node], inside: bool, out: &mut std::collections::HashSet<Id>) {
        for node in nodes {
            if inside {
                out.insert(node.id().clone());
            }
            for (branch, children) in node.arms() {
                visit(
                    children,
                    inside || branch == lensweft_editor::Branch::Body,
                    out,
                );
            }
        }
    }
    let mut ids = std::collections::HashSet::new();
    visit(nodes, false, &mut ids);
    ids
}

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
        if self.canvas_run_active()
            || self.canvas_loop_step(node.id())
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

    fn visit_strip_step(
        &mut self,
        id: &Id,
        pin: &DraftPin,
        live: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !pin.same_steps(self)
            || live != self.run_goes_on()
            || !w.is_window_active()
            || (!live
                && (self.blocked(c) || self.property.is_some() || self.results_summary().is_none()))
        {
            return;
        }
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|d| d.view == View::Flowchart && d.node(id).is_some())
        else {
            return;
        };
        let parents = draft.around(id);
        for parent in &parents {
            draft.folded.remove(parent);
        }
        for block in draft.step_blocks() {
            if block
                .steps
                .iter()
                .any(|step| step == id || parents.contains(step))
            {
                draft.folded_blocks.remove(&block.id);
            }
        }
        if !live {
            draft.select_steps(id, false, false);
            self.retire_branch_caller();
            self.follow_step(id, w, c);
        }
        let pin = pin.clone();
        let id = id.clone();
        c.on_next_frame(w, move |s, w, _| {
            if pin.same_steps(s) {
                s.show_running_node(&id, w);
            }
        });
        c.notify();
    }

    pub(super) fn strip_width(&self, shell: &Shell) -> Option<f32> {
        let width = (self.graph_viewport_with_overview(shell).0 - 390.).min(260.);
        (width >= 64. && self.document.editable()?.view == View::Flowchart).then_some(width)
    }

    pub(super) fn run_strip(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let live = self.run_goes_on();
        let width = self.strip_width(shell)?;
        if draft.view != View::Flowchart || (!live && self.results_summary().is_none()) {
            return None;
        }
        let steps = subflow_steps::all(draft.root().nodes);
        let stop = self.canvas_stop_id();
        let mut done = 0;
        let mut end = None;
        let mut seen = false;
        let mut ids = Vec::with_capacity(steps.len());
        let mut marks = Vec::with_capacity(steps.len());
        for node in steps {
            let id = node.id();
            let stopped = stop == Some(id);
            let (mark, finished, failed) = if live {
                match self.running_mark(id) {
                    Some(RunningMark::Now | RunningMark::Next) => {
                        (Some(theme.accent), false, false)
                    }
                    Some(RunningMark::Failed) => (Some(theme.danger), false, true),
                    Some(RunningMark::Done) => (Some(theme.success), true, false),
                    None => (None, false, false),
                }
            } else if stopped {
                (Some(theme.muted), false, false)
            } else {
                match self.run_terminal_mark(id) {
                    Some(TerminalMark::Completed) => (Some(theme.success), true, false),
                    Some(TerminalMark::Caught) => (Some(theme.warning), false, false),
                    Some(TerminalMark::NotTaken) | None => (None, false, false),
                    Some(_) => (Some(theme.danger), false, true),
                }
            };
            if stopped || failed {
                end = Some((stopped, draft.localized_title(node, self.locale).to_owned()));
            }
            done += usize::from(finished);
            seen |= mark.is_some();
            ids.push(id.clone());
            marks.push((mark.unwrap_or(theme.control_outline), stopped, failed));
        }
        if !seen {
            return None;
        }
        let total = ids.len();
        let mut label = match self.locale {
            Locale::En => format!("{done} of {total} done"),
            Locale::Vi => format!("Đã xong {done}/{total} bước"),
        };
        if let Some((stopped, title)) = end {
            let word = if stopped {
                Msg::Source("stopped at", "dừng tại")
            } else {
                Msg::Source("failed at", "lỗi tại")
            };
            label.push_str(&format!(", {} {title}", self.locale.label(word)));
        }
        let elapsed = self.canvas_elapsed();
        if let Some(time) = &elapsed {
            label.push_str(&format!(", {time}"));
        }
        let width = width.min(28. * total as f32);
        let measured = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let place = measured.clone();
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let cursor = self
            .strip_cursor
            .as_ref()
            .filter(|(p, _)| p == &pin)
            .map_or(0, |(_, i)| (*i).min(total - 1));
        let value = draft
            .localized_title(draft.node(&ids[cursor])?, self.locale)
            .to_owned();
        let keys = Rc::new(ids);
        let clicks = keys.clone();
        let click_pin = pin.clone();
        let focus = self.strip_focus.clone();
        let strip = div()
            .id("canvas-run-strip")
            .debug_selector(|| "canvas-run-strip".into())
            .track_focus(&self.strip_focus)
            .role(Role::Slider)
            .aria_label(label)
            .aria_value(format!("{} / {total} · {value}", cursor + 1))
            .focus_visible(move |d| theme.focus_ring(d))
            .relative()
            .h(px(22.))
            .w(px(width))
            .occlude()
            .cursor_pointer()
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                if e.keystroke.modifiers.modified() || !pin.same_steps(s) {
                    return;
                }
                let at = s
                    .strip_cursor
                    .as_ref()
                    .filter(|(p, _)| p == &pin)
                    .map_or(0, |(_, i)| (*i).min(total - 1));
                let next = match e.keystroke.key.as_str() {
                    "left" => at.saturating_sub(1),
                    "right" => (at + 1).min(total - 1),
                    "enter" => {
                        s.visit_strip_step(&keys[at], &pin, live, w, c);
                        at
                    }
                    _ => return,
                };
                s.strip_cursor = Some((pin.clone(), next));
                c.stop_propagation();
                c.notify();
            }))
            .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
                let b = measured.get();
                if !b.contains(&event.position()) || !click_pin.same_steps(s) {
                    return;
                }
                let at = ((f32::from(event.position().x - b.left()) / width * total as f32)
                    as usize)
                    .min(total - 1);
                s.strip_cursor = Some((click_pin.clone(), at));
                s.visit_strip_step(&clicks[at], &click_pin, live, w, c);
            }))
            .child(
                canvas(
                    move |b, _, _| place.set(b),
                    move |b, (), w, _| {
                        let pitch = width / total as f32;
                        for (i, (ink, stopped, failed)) in marks.into_iter().enumerate() {
                            let at = point(b.left() + px((i as f32 + 0.5) * pitch), b.center().y);
                            let wide = (pitch - 3.).max(pitch * 0.65);
                            let rect = Bounds::centered_at(at, size(px(wide), px(5.)));
                            w.paint_quad(gpui::fill(rect, rgb(ink)).corner_radii(px(2.5)));
                            if stopped || failed {
                                let marker = Bounds::centered_at(
                                    at,
                                    size(px(if stopped { 10. } else { 3. }), px(10.)),
                                );
                                w.paint_quad(gpui::fill(marker, rgb(ink)));
                                if failed {
                                    w.paint_quad(gpui::fill(at_marker(at, 7.), rgb(ink)));
                                }
                            }
                            if i == cursor && focus.is_focused(w) {
                                w.paint_quad(gpui::fill(at_marker(at, 8.), rgb(theme.ink)));
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        Some(
            div()
                .absolute()
                .right(px(14.))
                .bottom(px(12.))
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(9.))
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(strip)
                .children(elapsed)
                .into_any_element(),
        )
    }
}
fn at_marker(at: Point<Pixels>, below: f32) -> Bounds<Pixels> {
    Bounds::centered_at(point(at.x, at.y + px(below)), size(px(3.), px(2.)))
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
                ["Cắt khoảng trắng", "Ghi nhật ký", "Dừng với lỗi tự đặt"],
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
