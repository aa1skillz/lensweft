//! A few real source rows and the links decided by the step's preview.
use super::*;
use gpui::WeakEntity;
use lensweft_runtime::csv::DataTable;
use std::cell::Cell;

const MAX_ROWS: usize = 4;
const HEADING: f32 = 26.;
const ROW: f32 = 28.;

pub(super) struct Sample {
    sides: [Side; 2],
    links: Vec<[usize; 2]>,
}

struct Side {
    name: String,
    headers: [Option<String>; 2],
    rows: Vec<[Option<String>; 2]>,
}

fn words(text: &str) -> String {
    text.chars()
        .take(72)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

impl Sample {
    pub(super) fn from_pairs(
        tables: [&DataTable; 2],
        names: [String; 2],
        keys: &[String; 2],
        links: impl Iterator<Item = [usize; 2]>,
        fill: bool,
    ) -> Option<Self> {
        if tables.iter().all(|table| table.rows().is_empty()) {
            return None;
        }
        let raw: Vec<_> = links.take(MAX_ROWS).collect();
        if raw.is_empty() && !fill {
            return None;
        }
        let order = [0, 1].map(|side| {
            let mut rows = Vec::new();
            for at in raw.iter().map(|pair| pair[side]).chain(
                0..if fill {
                    MAX_ROWS.min(tables[side].rows().len())
                } else {
                    0
                },
            ) {
                if !rows.contains(&at) && at < tables[side].rows().len() {
                    rows.push(at);
                    if rows.len() == MAX_ROWS {
                        break;
                    }
                }
            }
            rows
        });
        let links = raw
            .iter()
            .filter_map(|[left, right]| {
                Some([
                    order[0].iter().position(|row| row == left)?,
                    order[1].iter().position(|row| row == right)?,
                ])
            })
            .collect();
        let sides = std::array::from_fn(|side| {
            let table = tables[side];
            let key = table.columns().position(|column| column.name == keys[side]);
            let other = table
                .columns()
                .find(|column| Some(column.index) != key)
                .map(|column| column.index);
            let columns = [key, other];
            Side {
                name: words(&names[side]),
                headers: columns.map(|at| {
                    at.and_then(|at| table.columns().nth(at))
                        .map(|column| words(column.name))
                }),
                rows: order[side]
                    .iter()
                    .map(|&at| {
                        let cells = table.rows()[at].cells();
                        columns.map(|column| column.map(|column| words(&cells[column])))
                    })
                    .collect(),
            }
        });
        Some(Self { sides, links })
    }
}

pub(super) struct Diagram {
    sample: Rc<Sample>,
    focus: [Vec<FocusHandle>; 2],
    over: Rc<Cell<Option<(usize, usize)>>>,
}

impl Diagram {
    pub(super) fn new(sample: Sample, cx: &App) -> Self {
        let focus = sample.sides.each_ref().map(|side| {
            side.rows
                .iter()
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect()
        });
        Self {
            sample: Rc::new(sample),
            focus,
            over: Rc::default(),
        }
    }

    pub(super) fn stops(&self) -> impl Iterator<Item = FocusHandle> + '_ {
        self.focus.iter().flatten().cloned()
    }

    pub(super) fn view(&self, theme: Theme, cx: &Context<Studio>) -> impl IntoElement + use<> {
        Picture {
            sample: self.sample.clone(),
            focus: self.focus.clone(),
            over: self.over.clone(),
            studio: cx.entity().downgrade(),
            theme,
        }
    }
}

#[derive(IntoElement)]
struct Picture {
    sample: Rc<Sample>,
    focus: [Vec<FocusHandle>; 2],
    over: Rc<Cell<Option<(usize, usize)>>>,
    studio: WeakEntity<Studio>,
    theme: Theme,
}

impl RenderOnce for Picture {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let theme = self.theme;
        let ink = theme.tone(crate::style::Family::Table);
        let focused = self.focus.iter().enumerate().find_map(|(side, rows)| {
            rows.iter()
                .position(|row| row.is_focused(window))
                .map(|row| (side, row))
        });
        let active = self.over.get().or(focused);
        let links = &self.sample.links;
        let lit = |link: &[usize; 2]| active.is_some_and(|(side, row)| link[side] == row);
        let cell = |column: usize, words: String| {
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .truncate()
                .when(column == 0, |key| {
                    key.bg(rgb(ink.fill)).text_color(rgb(ink.ink))
                })
                .child(words)
        };
        let table = |side: usize| {
            let grid = &self.sample.sides[side];
            let line = |cells: &[Option<String>; 2], height| {
                div()
                    .flex()
                    .min_w_0()
                    .h(px(height))
                    .items_center()
                    .children(
                        cells
                            .iter()
                            .enumerate()
                            .filter_map(|(at, words)| Some(cell(at, words.clone()?))),
                    )
            };
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .h(px(HEADING))
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(grid.name.clone()),
                )
                .child(
                    div()
                        .rounded(px(metrics::CHIP_RADIUS))
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(theme.border))
                        .child(line(&grid.headers, HEADING - 1.).bg(rgb(theme.panel)))
                        .children(grid.rows.iter().enumerate().map(|(at, row)| {
                            let over = self.over.clone();
                            let studio = self.studio.clone();
                            let highlight = active == Some((side, at))
                                || links.iter().any(|link| link[side] == at && lit(link));
                            let aria = row.iter().flatten().cloned().collect::<Vec<_>>().join(", ");
                            line(row, ROW)
                                .id(("paired-row", side * MAX_ROWS + at))
                                .role(Role::ListItem)
                                .aria_label(aria)
                                .track_focus(&self.focus[side][at])
                                .border_t_1()
                                .border_color(rgb(theme.border))
                                .when(highlight, |row| row.bg(rgb(theme.selection)))
                                .focus_visible(move |row| theme.focus_ring(row))
                                .on_hover(move |hovered, _, cx| {
                                    if *hovered {
                                        over.set(Some((side, at)));
                                    } else if over.get() == Some((side, at)) {
                                        over.set(None);
                                    }
                                    let _ = studio.update(cx, |_, cx| cx.notify());
                                })
                        })),
                )
        };
        let wire_links: Vec<_> = links.iter().map(|link| (*link, lit(link))).collect();
        let wires = gpui::canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for ([left, right], lit) in &wire_links {
                    let y = |row: usize| px(2. * HEADING + ROW * (row as f32 + 0.5));
                    let from = bounds.origin + point(px(0.), y(*left));
                    let to = bounds.origin + point(bounds.size.width, y(*right));
                    let bend = point(bounds.size.width * 0.5, px(0.));
                    let mut curve = gpui::PathBuilder::stroke(px(if *lit { 2. } else { 1. }));
                    curve.move_to(from);
                    curve.cubic_bezier_to(to, from + bend, to - bend);
                    if let Ok(path) = curve.build() {
                        window.paint_path(path, rgb(if *lit { ink.ink } else { theme.muted }));
                    }
                }
            },
        );
        div()
            .debug_selector(|| "table-form-paired-sample".into())
            .flex()
            .flex_none()
            .text_size(px(metrics::CAPTION))
            .child(table(0))
            .child(
                div()
                    .relative()
                    .w(px(46.))
                    .flex_none()
                    .child(wires.absolute().inset_0()),
            )
            .child(table(1))
    }
}
