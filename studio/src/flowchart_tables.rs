//! The tables that a step gives, beside the line that leaves its card, with the
//! rows each one had in the last run.
use super::*;

/// From the middle of the line, past the place for a new step.
const BESIDE: f32 = 24.;
const HEIGHT: f32 = 20.;
/// In a lane beside another one there is only the rest of the card's width.
const LANE: f32 = 118.;
const OPEN: f32 = 420.;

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
        let named = tables.iter().map(|(id, name)| {
            let rows = rows(id);
            let selector = format!("flowchart-table-{}-{}", node.id().as_str(), id.as_str());
            let kept = rows.is_some();
            let tip = if kept {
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
            let (step, table) = (node.id().clone(), id.clone());
            div()
                .id(selector.clone())
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_label(match &rows {
                    Some(rows) => format!("{name}. {rows}"),
                    None => name.clone(),
                })
                .flex()
                .flex_none()
                .items_center()
                .h_full()
                .px(px(6. * zoom))
                .rounded(px(HEIGHT / 2. * zoom))
                // The dots of the canvas do not show through the words.
                .bg(rgb(theme.canvas))
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(theme.hover)))
                .tooltip(rail::status_tip(theme, self.locale.label(tip)))
                // The canvas would start to move.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.choose_table(&step, &table, window, cx);
                }))
                .gap(px(5. * zoom))
                .child(Icon::Table.glyph(theme.muted).size(px(12. * zoom)))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.ink))
                        .child(name.clone()),
                )
                .children(rows.map(|rows| div().child(rows)))
        });
        Some(
            div()
                .debug_selector(move || selector)
                .absolute()
                .left(px(line.0 + (BESIDE - 6.) * zoom))
                .top(px(
                    line.1 + (crate::graph::Graph::MIDDLE - HEIGHT / 2.) * zoom
                ))
                .h(px(HEIGHT * zoom))
                .max_w(px((if alone { OPEN } else { LANE }) * zoom))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(4. * zoom))
                .whitespace_nowrap()
                .text_size(caption)
                .text_color(rgb(theme.muted))
                .children(named)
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
