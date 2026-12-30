//! The tables that a step gives, beside the line that leaves its card, with the
//! rows each one had in the last run.
use super::*;
use crate::ui::parts::{Density, Parts};

/// Leave the insertion point beside the two groups of badges.
const BESIDE: f32 = 18.;
const HEIGHT: f32 = 20.;
/// In a lane beside another one there is only the rest of the card's width.
const LANE: f32 = 118.;
const OPEN: f32 = 132.;

#[derive(IntoElement)]
struct BadgeFocusTip {
    control: CanvasControl,
    label: String,
    theme: Theme,
}

impl RenderOnce for BadgeFocusTip {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        div().absolute().size_0().when(
            self.control.focus.is_focused(window) && window.last_input_was_keyboard(),
            |anchor| {
                anchor.child(deferred(
                    anchored()
                        .anchor(gpui::Anchor::TopLeft)
                        .attach(self.control.bounds.get(), gpui::Anchor::BottomLeft)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            Parts::new(self.theme, Density::Compact)
                                .tooltip("flowchart-table-focus-tip", self.label)
                                .debug_selector(|| "flowchart-table-focus-tip".into())
                                .max_w(px(320.))
                                .whitespace_normal(),
                        ),
                ))
            },
        )
    }
}

/// The tables in the order of the form.
fn tables(draft: &Draft, node: &Node) -> Vec<(Id, String)> {
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = node
    else {
        return Vec::new();
    };
    let variables = draft.document().variables();
    let counts = file_form::name_counts(variables);
    ["table", "valid", "errors", "duplicates", "unmatched"]
        .iter()
        .filter_map(|key| step.bindings().outputs.get(*key))
        .filter_map(|id| {
            let table = variables.iter().find(|variable| {
                variable.id == *id && variable.ty == lensweft_editor::Scalar::DataTable
            })?;
            Some((id.clone(), file_form::variable_label(table, &counts)))
        })
        .collect()
}

impl Studio {
    /// `line` is where the line leaves the card, at this zoom.
    pub(super) fn step_tables(
        &self,
        draft: &Draft,
        node: &Node,
        line: (f32, f32),
        zoom: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !flowchart_paint::show_detail(zoom)
            || draft.editor().orientation() != Orientation::Vertical
        {
            return None;
        }
        let tables = tables(draft, node);
        if tables.is_empty() {
            return None;
        }
        // The rows of a run from before a change say nothing about this step.
        let report = self
            .last_run()
            .filter(|_| !self.last_run_is_old())
            .map(|(report, _)| report);
        let rows = |table: &Id| {
            let sizes = &report.as_ref()?.tables;
            let size = sizes
                .iter()
                .rev()
                .find(|size| size.node == *node.id() && size.output == *table)?;
            Some(results::row_words(size.rows, self.locale))
        };
        let alone = draft
            .document()
            .body()
            .iter()
            .any(|one| one.id() == node.id());
        let selector = format!("flowchart-tables-{}", node.id().as_str());
        let caption = px(flowchart_paint::caption_size(metrics::CAPTION, zoom));
        let width = px((if alone { OPEN } else { LANE }) * zoom);
        let gap = px(BESIDE * zoom);
        let multiple = tables.len() > 1;
        let (left, right) =
            self.world_to_screen((line.0 / zoom, line.1 / zoom))
                .map_or((width, width), |anchor| {
                    let view = self.clear_view();
                    let inset = gap + px(3.);
                    (
                        (anchor.x - view.left() - inset).clamp(px(0.), width),
                        (view.right() - anchor.x - inset).clamp(px(0.), width),
                    )
                });
        let compact = multiple && left.min(right) < px(72. * zoom);
        let on_left = left > right;
        let split = if compact {
            if on_left { 2 } else { 0 }
        } else if multiple {
            tables.len().div_ceil(2)
        } else {
            usize::from(right < px(48. * zoom) && on_left)
        };
        let extra = compact.then(|| {
            tables[1..]
                .iter()
                .map(|(id, name)| match rows(id) {
                    Some(count) => format!("{name}. {count}"),
                    None => name.clone(),
                })
                .collect::<Vec<_>>()
                .join(" · ")
        });
        let extra_count = tables.len() - 1;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let visible = if compact { 2 } else { tables.len() };
        for (at, (id, name)) in tables.into_iter().take(visible).enumerate() {
            let rows = rows(&id);
            let selector = format!("flowchart-table-{}-{}", node.id().as_str(), id.as_str());
            let summary = extra.as_ref().filter(|_| at == 1);
            let spoken = summary.cloned().unwrap_or_else(|| match &rows {
                Some(rows) => format!("{name}. {rows}"),
                None => name.clone(),
            });
            let label = summary.map_or(name, |_| format!("+{extra_count}"));
            let hint = if rows.is_some() {
                Msg::Source(
                    "Show the rows of the last run",
                    "Xem các dòng của lần chạy cuối",
                )
            } else {
                Msg::Source(
                    "Rows show here after a run",
                    "Chạy xong sẽ xem được các dòng",
                )
            };
            let tip = format!("{spoken} · {}", self.locale.label(hint));
            let (step, table) = (node.id().clone(), id);
            let item = button_base(theme, selector.clone())
                .debug_selector({
                    let selector = selector.clone();
                    move || selector
                })
                .aria_label(spoken.clone())
                .flex_shrink(if summary.is_some() { 0. } else { 1. })
                .min_w_0()
                .max_w(width)
                .h_full()
                .px(px(5. * zoom))
                .rounded(px(HEIGHT / 2. * zoom))
                .bg(rgb(theme.canvas))
                .hover(move |style| style.bg(rgb(theme.hover)))
                .tooltip(rail::status_tip(theme, &tip))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .gap(px(4. * zoom))
                .when(summary.is_none(), |item| {
                    item.child(
                        Icon::Table
                            .glyph(theme.muted)
                            .size(px(12. * zoom))
                            .flex_none(),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.ink))
                        .child(label),
                )
                .when(!multiple, |item| {
                    item.children(rows.map(|rows| div().flex_none().child(rows)))
                });
            let (item, control) = self.canvas_control_on(item, selector, Some(node.id()), cx);
            let item = in_memory_run::pressed(item, cx, move |s, window, cx| {
                cx.stop_propagation();
                s.choose_table(&step, &table, window, cx);
            })
            .child(BadgeFocusTip {
                control,
                label: tip,
                theme,
            });
            if at < split {
                before.push(item);
            } else {
                after.push(item);
            }
        }
        Some(
            div()
                .debug_selector(move || selector)
                .absolute()
                .left(px(line.0) - left - gap)
                .top(px(
                    line.1 + (crate::graph::Graph::MIDDLE - HEIGHT / 2.) * zoom
                ))
                .h(px(HEIGHT * zoom))
                .flex()
                .items_center()
                .gap(gap * 2.)
                .whitespace_nowrap()
                .text_size(caption)
                .text_color(rgb(theme.muted))
                .child(
                    div()
                        .w(left)
                        .h_full()
                        .flex_none()
                        .flex()
                        .justify_end()
                        .gap(px(2. * zoom))
                        .children(before),
                )
                .child(
                    div()
                        .w(right)
                        .h_full()
                        .flex_none()
                        .flex()
                        .gap(px(2. * zoom))
                        .children(after),
                )
                .into_any_element(),
        )
    }

    /// The label of a table chooses its step and shows its rows, when the last
    /// run kept them. "Show data" in the menu of the step is the same.
    fn choose_table(&mut self, step: &Id, table: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        if let Some(draft) = self.document.editable_mut() {
            draft.additional_steps.clear();
            draft.selected = Some(step.clone());
        }
        self.retire_branch_caller();
        self.open_rows_of_table(step, table, window, cx);
        cx.notify();
    }
}
