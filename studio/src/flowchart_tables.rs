//! The tables that a step gives, beside the line that leaves its card, with the
//! rows each one had in the last run.
use super::*;
use crate::ui::parts::{Density, Parts};
use lensweft_runtime::runtime_v1::CompareSummary;

/// Leave the insertion point beside the two groups of badges.
const BESIDE: f32 = 18.;
const HEIGHT: f32 = 20.;
/// In a lane beside another one there is only the rest of the card's width.
const LANE: f32 = 118.;
const OPEN: f32 = 132.;
/// One table with its rows has the canvas beside the line for itself.
const ROOM: f32 = 260.;

const CARD_COLUMNS: usize = 5;

fn card_cell(
    column: Option<&lensweft_runtime::runtime_v1::ShortText>,
    text: &str,
    locale: Locale,
) -> String {
    if column.is_none_or(|name| name.cut || private_values::is_secret(&name.text)) {
        return locale.label(Msg::Source("Hidden", "Đã ẩn")).into();
    }
    run_results::readable(&results::preview_text(text, locale))
}
/// Where the rows begin, how high one is, and what is free below them.
const CARD_HEAD: f32 = 52.;
const CARD_LINE: f32 = 15.5;
const CARD_FOOT: f32 = 5.;

/// The height below the name of a card, and how far it is open.
fn room_below(zoom: f32) -> (f32, f32) {
    let room = 60. * zoom - CARD_HEAD - CARD_FOOT;
    // Names without a value under them say nothing.
    (room, ((room / CARD_LINE - 1.5) / 0.5).clamp(0., 1.))
}

/// What an open card holds below its name.
pub(super) struct CardRows {
    pub top: f32,
    pub rows: AnyElement,
}

/// What a comparison found, in the place of its number of rows: eight rows may
/// be five and three that have no partner. True: no row has one.
fn compare_words(found: &CompareSummary, locale: Locale) -> (String, bool) {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let alone = found.only_left + found.only_right;
    if results::none_matched(
        found.same + found.different,
        found.only_left,
        found.only_right,
    ) {
        return (say("no row matched", "không hàng nào khớp").into(), true);
    }
    let parts = [
        (found.different, say("different", "khác nhau")),
        (alone, say("in one table only", "chỉ ở một bảng")),
    ];
    let parts: Vec<_> = { parts.into_iter() }
        .filter(|(count, _)| *count > 0)
        .map(|(count, words)| format!("{} {words}", locale.quantity(count)))
        .collect();
    if parts.is_empty() {
        return (say("no differences", "không có chỗ khác").into(), false);
    }
    (parts.join(" · "), false)
}

/// The names of the two tables that a step compares.
fn compared(draft: &Draft, node: &Node) -> Option<[String; 2]> {
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = node
    else {
        return None;
    };
    let variables = draft.document().variables();
    let counts = file_form::name_counts(variables);
    let name = |side: &str| {
        let lensweft_editor::Input::Variable(id) = step.bindings().inputs.get(side)? else {
            return None;
        };
        let table = variables.iter().find(|variable| variable.id == *id)?;
        Some(file_form::variable_label(table, &counts))
    };
    Some([name("left")?, name("right")?])
}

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
    /// Close enough to read them, the card has room below its name for what the
    /// step gave: the first rows that the run kept, or what a comparison found.
    pub(super) fn card_opens(
        &self,
        draft: &Draft,
        node: &Node,
        zoom: f32,
        theme: Theme,
    ) -> Option<CardRows> {
        let (room, open) = room_below(zoom);
        if open <= 0. {
            return None;
        }
        let shown = room / CARD_LINE;
        let (id, _) = tables(draft, node).into_iter().next()?;
        let (report, _) = self.last_run().filter(|_| {
            !self.canvas_run_active()
                && !self.last_run_is_old()
                && !self.canvas_loop_step(node.id())
        })?;
        let found = report.cells.iter().find(|cells| cells.node == *node.id());
        let found = found.and_then(|cells| cells.compare.as_ref());
        let lines: Vec<Vec<String>> = match (found, compared(draft, node)) {
            (Some(found), Some([left, right])) => {
                let say = |en, vi| self.locale.label(Msg::Source(en, vi));
                let only = say("Only in", "Chỉ trong");
                [
                    (say("Different", "Khác nhau").into(), found.different),
                    (format!("{only} {left}"), found.only_left),
                    (format!("{only} {right}"), found.only_right),
                    (say("Same", "Giống nhau").into(), found.same),
                ]
                .map(|(words, count)| vec![words, self.locale.quantity(count)])
                .into_iter()
                .fold(vec![Vec::new(), Vec::new()], |mut lines, column| {
                    for (line, cell) in lines.iter_mut().zip(column) {
                        line.push(cell);
                    }
                    lines
                })
            }
            _ => {
                let few = report.first_rows.get(node.id(), &id)?;
                let line = |header: bool, cells: &[lensweft_runtime::runtime_v1::ShortText]| {
                    let cells = cells.iter().take(CARD_COLUMNS);
                    cells
                        .enumerate()
                        .map(|(i, cell)| {
                            if header {
                                return run_results::readable(&cell.text);
                            }
                            card_cell(few.columns.get(i), &cell.text, self.locale)
                        })
                        .collect()
                };
                { std::iter::once(line(true, &few.columns)) }
                    .chain(few.rows.iter().map(|row| line(false, row)))
                    .collect()
            }
        };
        let last = lines.len();
        let selector = format!("flowchart-first-rows-{}", node.id().as_str());
        let lines = lines.into_iter().enumerate().map(|(at, cells)| {
            let cells = cells
                .into_iter()
                .map(|cell| div().flex_1().min_w_0().truncate().child(cell));
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .h(px(CARD_LINE))
                // The next one comes as the room for it does.
                .opacity((shown - at as f32).clamp(0., 1.).powi(3))
                .when(at == 0, |line| line.text_color(rgb(theme.muted)))
                .children(cells)
        });
        let many = (shown.ceil() as usize).min(last);
        let rows = div()
            .debug_selector(move || selector)
            .absolute()
            .left(px(10. * zoom))
            .right(px(10. * zoom + 20.))
            .top(px(CARD_HEAD))
            .h(px(room.max(0.)))
            .overflow_hidden()
            .text_size(px(metrics::CAPTION))
            .line_height(px(CARD_LINE))
            .text_color(rgb(theme.ink))
            .opacity(open)
            .children(lines.take(many));
        Some(CardRows {
            // From the middle of the card to its top.
            top: (60. * zoom - 34. * flowchart_paint::letters(zoom)) / 2. * (1. - open) + 8. * open,
            rows: rows.into_any_element(),
        })
    }

    /// First comes where the line leaves the card, at the zoom that follows.
    pub(super) fn step_tables(
        &self,
        draft: &Draft,
        node: &Node,
        passed: &[subflow_card::Passed],
        (line, zoom): ((f32, f32), f32),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !flowchart_paint::show_detail(zoom) || draft.direction() != Orientation::Vertical {
            return None;
        }
        let mut tables: Vec<_> = { tables(draft, node).into_iter() }
            .map(|(id, name)| (id, name, lensweft_editor::Scalar::DataTable))
            .collect();
        if tables.is_empty() {
            tables = passed.to_vec();
        }
        if tables.is_empty() {
            return None;
        }
        // Of what goes from card to card the first name is enough.
        let runs = matches!(node, Node::Call { .. });
        // Results stand open below with the same answer.
        if draft.selected.as_ref() == Some(node.id()) && self.threads_into_results().is_some() {
            return None;
        }
        // The rows of a run from before a change say nothing about this step.
        let report = self
            .last_run()
            .filter(|_| {
                !self.canvas_run_active()
                    && !self.last_run_is_old()
                    && !self.canvas_loop_step(node.id())
            })
            .map(|(report, _)| report);
        let rows = |table: &Id| {
            let sizes = &report.as_ref()?.tables;
            let size = sizes
                .iter()
                .rev()
                .find(|size| size.node == *node.id() && size.output == *table)?;
            Some(results::row_words(size.rows, self.locale))
        };
        // Nothing came out of a step that failed.
        if report.is_some() && self.last_failed_step() == Some(node.id()) {
            return None;
        }
        let found = report
            .as_ref()
            .filter(|_| tables.len() == 1)
            .and_then(|report| {
                let cells = report.cells.iter().find(|cells| cells.node == *node.id())?;
                Some((cells.compare.clone()?, compared(draft, node)?))
            });
        let told = found.is_some() && room_below(zoom).1 > 0.;
        let alone = draft
            .document()
            .body()
            .iter()
            .any(|one| one.id() == node.id());
        let selector = format!("flowchart-tables-{}", node.id().as_str());
        let caption = px(flowchart_paint::caption_size(metrics::CAPTION, zoom));
        let (whole, zoom) = (zoom, flowchart_paint::letters(zoom));
        let gap = px(BESIDE * zoom);
        let multiple = tables.len() > 1;
        let width = match (alone, multiple) {
            (false, _) => LANE,
            (true, true) => OPEN,
            (true, false) => ROOM,
        };
        let width = px(width * zoom);
        let (left, right) = self
            .world_to_screen((line.0 / whole, line.1 / whole))
            .map_or((width, width), |anchor| {
                let view = self.clear_view();
                let inset = gap + px(3.);
                (
                    (anchor.x - view.left() - inset).clamp(px(0.), width),
                    (view.right() - anchor.x - inset).clamp(px(0.), width),
                )
            });
        let few = px(72. * zoom);
        let compact = multiple && (runs || left.min(right) < few);
        let on_left = left > right && !(runs && right >= few);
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
                .map(|(id, name, _)| match rows(id) {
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
        for (at, (id, name, ty)) in tables.into_iter().take(visible).enumerate() {
            let rows = rows(&id);
            let ran = rows.is_some();
            // The open card above says it with more words.
            let rows = rows.filter(|_| !told);
            let facts = found.as_ref().filter(|_| rows.is_some());
            let (rows, unmatched) = match facts {
                Some((found, _)) => {
                    let (words, unmatched) = compare_words(found, self.locale);
                    (Some(words), unmatched)
                }
                None => (rows, false),
            };
            let selector = format!("flowchart-table-{}-{}", node.id().as_str(), id.as_str());
            let summary = extra.as_ref().filter(|_| at == 1);
            // Without room for both, as in a loop, what was found is worth more
            // than the name of its table, and a name more than its rows.
            let room = f32::from(if at < split { left } else { right });
            let letters = name.chars().count() + rows.as_ref().map_or(0, |r| r.chars().count());
            let tight = room < (letters as f32 * 6.5 + 30.) * zoom;
            let short = tight && facts.is_some();
            let shown = !multiple && (!tight || facts.is_some());
            let spoken = summary.cloned().unwrap_or_else(|| match (&rows, facts) {
                (Some(words), Some((found, tables))) => {
                    let facts = {
                        let tables = tables.each_ref().map(String::as_str);
                        results::compare_counts(found, tables, self.locale).join(", ")
                    };
                    match unmatched {
                        true => format!("{name}. {words}. {facts}"),
                        false => format!("{name}. {facts}"),
                    }
                }
                (Some(rows), None) => format!("{name}. {rows}"),
                (None, _) => name.clone(),
            });
            let label = summary.map_or(name, |_| format!("+{extra_count}"));
            if ty != lensweft_editor::Scalar::DataTable {
                // It has no rows to show, so there is nothing to press.
                let icon = summary.is_none().then(|| subflow_card::type_icon(ty));
                let item = div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Label)
                    .aria_label(spoken.clone())
                    .tooltip(rail::status_tip(theme, &spoken))
                    .min_w_0()
                    .max_w(width)
                    .h_full()
                    .flex()
                    .items_center()
                    .px(px(5. * zoom))
                    .gap(px(4. * zoom))
                    .children(icon.map(|icon| {
                        let glyph = icon.glyph(theme.muted);
                        glyph.size(px(12. * zoom)).flex_none()
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.ink))
                            .child(label),
                    )
                    .into_any_element();
                if at < split {
                    before.push(item);
                } else {
                    after.push(item);
                }
                continue;
            }
            let hint = if ran {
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
            let ink = self.thread_ink(&id, theme).unwrap_or(theme.muted);
            let (step, table) = (node.id().clone(), id);
            let lit = table.clone();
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
                .on_hover(cx.listener(move |s, on: &bool, _, cx| s.light_table(&lit, *on, cx)))
                .tooltip(rail::status_tip(theme, &tip))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .gap(px(4. * zoom))
                .when(summary.is_none(), |item| {
                    let icon = subflow_card::type_icon(ty);
                    item.child(icon.glyph(ink).size(px(12. * zoom)).flex_none())
                })
                .children((!short).then(|| {
                    div()
                        .min_w_0()
                        .truncate()
                        // Names that begin alike differ at their end.
                        .text_ellipsis_middle()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.ink))
                        .child(label)
                }))
                .when(shown, |item| {
                    item.children(rows.map(|rows| {
                        div()
                            .flex_none()
                            .when(unmatched, |rows| rows.text_color(rgb(theme.warning)))
                            .child(rows)
                    }))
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
                before.push(item.into_any_element());
            } else {
                after.push(item.into_any_element());
            }
        }
        Some(
            div()
                .debug_selector(move || selector)
                .absolute()
                .left(px(line.0) - left - gap)
                .top(px(
                    line.1 + crate::graph::Graph::MIDDLE * whole - HEIGHT / 2. * zoom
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_cells_do_not_expose_named_or_nested_secrets() {
        use lensweft_runtime::runtime_v1::ShortText;
        let mut column = ShortText {
            text: "Mật khẩu".into(),
            cut: false,
        };
        assert_eq!(card_cell(Some(&column), "CANARY", Locale::Vi), "Đã ẩn");
        column.text = "Order".into();
        assert_eq!(card_cell(Some(&column), "A1", Locale::En), "A1");
        assert!(!card_cell(Some(&column), r#"{"token":"CANARY"}"#, Locale::En).contains("CANARY"));
        column.cut = true;
        assert_eq!(card_cell(Some(&column), "CANARY", Locale::En), "Hidden");
    }

    #[test]
    fn a_card_opens_only_where_a_value_fits_below_the_names() {
        assert_eq!(room_below(1.).1, 0.);
        assert_eq!(room_below(1.2).1, 0.);
        // At the closest there are the names and three rows.
        let (room, open) = room_below(2.);
        assert_eq!(open, 1.);
        assert!(room >= 4. * CARD_LINE, "{room}");
        // It opens steadily on the way there.
        let mut before = 0.;
        for zoom in (100..=200).map(|zoom| zoom as f32 / 100.) {
            let (_, open) = room_below(zoom);
            assert!(open >= before && open - before < 0.12, "{zoom}: {open}");
            before = open;
        }
    }
}
