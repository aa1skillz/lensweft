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
        // The words of the place before End are wider than a ring.
        let last = draft.document().body().last();
        let beside = if last.is_some_and(|one| one.id() == node.id()) {
            crate::graph::Graph::LAST_WORDS / 2. + 8.
        } else {
            BESIDE
        };
        let selector = format!("flowchart-tables-{}", node.id().as_str());
        let caption = px(flowchart_paint::caption_size(metrics::CAPTION, zoom));
        let named = tables.iter().map(|(id, name)| {
            let rows = rows(id);
            div()
                .flex()
                .flex_none()
                .items_center()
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
                .left(px(line.0 + beside * zoom))
                .top(px(
                    line.1 + (crate::graph::Graph::MIDDLE - HEIGHT / 2.) * zoom
                ))
                .h(px(HEIGHT * zoom))
                .max_w(px((if alone { OPEN } else { LANE }) * zoom))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(12. * zoom))
                .whitespace_nowrap()
                .text_size(caption)
                .text_color(rgb(theme.muted))
                .children(named)
                .into_any_element(),
        )
    }
}
