//! The selected workflow remains above a scrollable history. Only visible lines
//! of the history need GPUI elements, even while file previews are arriving.
use super::*;
use crate::catalog::drawings;
use gpui::{Animation, AnimationExt, img};

fn drawing(bead: &sketch::Bead, dark: bool, width: f32) -> Div {
    let tile = div()
        .flex_none()
        .w(px(width))
        .h(px(width * 30. / 44.))
        .flex()
        .items_center()
        .justify_center();
    match bead.drawing.and_then(|(id, v)| drawings::find(id, v)) {
        Some(d) => tile.child(img(d.path(dark)).size_full()),
        None => tile.child(bead.icon.glyph(if dark {
            Theme::DARK.muted
        } else {
            Theme::LIGHT.muted
        })),
    }
}

impl Studio {
    fn shelf_picture(&self, steps: &Sketch, sample: bool, theme: Theme, room: f32) -> Div {
        let mut line = div().flex().items_center().flex_none();
        let count = steps.beads.len().clamp(1, 3) as f32;
        let width = ((room - 52. - (count - 1.) * 28.) / count).min(255.);
        for (i, b) in steps.beads.iter().take(4).enumerate() {
            if i > 0 {
                line = line.child(div().flex_none().w(px(28.)).h(px(2.)).bg(rgb(theme.edge)))
            }
            let tile = div()
                .flex()
                .flex_col()
                .gap_2()
                .flex_none()
                .p(px(13.))
                .w(px(width))
                .rounded(px(12.))
                .bg(rgb(theme.workspace))
                .shadow(theme.floats())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(drawing(b, self.dark, 30.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(b.name.clone()),
                        ),
                );
            let tile = if sample && i == 2 {
                tile.debug_selector(|| "home-sample-gives".into()).children(
                    Sample::of(self.locale)
                        .gives
                        .into_iter()
                        .map(|[label, value]| {
                            div()
                                .flex()
                                .justify_between()
                                .text_size(px(12.))
                                .child(label)
                                .child(value)
                        }),
                )
            } else if sample {
                let (label, n) = if i == 0 {
                    (Msg::Source("Orders", "Số đơn"), "36")
                } else {
                    (Msg::Source("Paid orders", "Đơn đã trả"), "29")
                };
                tile.child(
                    div()
                        .flex()
                        .justify_between()
                        .child(self.locale.label(label))
                        .child(n),
                )
            } else {
                tile.when_some(
                    b.drawing.and_then(|(id, v)| drawings::find(id, v)),
                    |tile, d| {
                        tile.child(
                            div()
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .child(d.name(self.locale)),
                        )
                    },
                )
            };
            line = line.child(tile)
        }
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .overflow_hidden()
            .rounded(px(16.))
            .bg(rgb(theme.canvas))
            .shadow(theme.floats())
            .when(steps.beads.len() <= 3, |pane| pane.justify_center())
            .when(steps.beads.len() > 3, |pane| pane.pl(px(24.)))
            .child(dotted(theme))
            .child(line)
            .when(steps.beads.len() > 3, |pane| {
                pane.child(div().absolute().right_0().top_0().bottom_0().w(px(72.)).bg(
                    gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(gpui::rgba(theme.canvas << 8), 0.),
                        gpui::linear_color_stop(rgb(theme.canvas), 1.),
                    ),
                ))
            })
    }

    fn shelf_actions(
        &self,
        home: &Home,
        at: usize,
        k: &Known,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        if let Some(ways) = self.ways_out(home, at, k, t, cx) {
            return ways;
        }
        let stop = home.stop(&k.row, cx);
        let (open, run, seen) = (k.row.clone(), k.row.clone(), k.seen.clone());
        div()
            .flex()
            .gap_2()
            .items_center()
            .when(k.can_run() && k.sketch.steps > 0, |buttons| {
                buttons.child(
                    self.act_on(
                        ("home-row-run", at),
                        Button::Run,
                        self.locale.label(if k.failed() { AGAIN } else { RUN }),
                        k,
                        &stop.act,
                        t,
                    )
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.choose_row(run.clone(), Act::Run(seen.clone()), w, c)
                    })),
                )
            })
            .child(
                self.act_on(
                    ("home-read", at),
                    Button::Secondary,
                    self.locale.label(Msg::Source("Open", "Mở")),
                    k,
                    &stop.other,
                    t,
                )
                .on_click(
                    cx.listener(move |s, _, w, c| s.choose_row(open.clone(), Act::Look, w, c)),
                ),
            )
            .when_some(k.stopped().filter(|_| k.failed()), |buttons, (n, id)| {
                buttons.when_some(id, |buttons, id| {
                    let row = k.row.clone();
                    let seen = k.seen.clone();
                    let text = format!(
                        "{} {n}",
                        self.locale.label(Msg::Source("Open step", "Mở bước"))
                    );
                    buttons.child(
                        Parts::new(t, Density::Compact)
                            .action(("home-row-step", at), Button::Quiet, text.clone())
                            .child(text)
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.choose_row(row.clone(), Act::Step(seen.clone(), id.clone()), w, c)
                            })),
                    )
                })
            })
    }

    fn shelf_tile(
        &self,
        home: &Home,
        pos: (usize, usize),
        k: &Known,
        t: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (at, selected) = pos;
        let row = k.row.clone();
        let mut route = div()
            .flex()
            .items_center()
            .opacity(if k.lost() { 0.38 } else { 1. });
        for (i, b) in k.sketch.beads.iter().take(5).enumerate() {
            if i != 0 {
                route = route.child(div().w(px(10.)).h(px(1.)).bg(rgb(t.edge)))
            }
            route = route.child(
                div()
                    .p(px(5.))
                    .rounded(px(6.))
                    .bg(rgb(t.panel))
                    .child(drawing(b, self.dark, 25.)),
            )
        }
        if k.lost() && k.sketch.beads.is_empty() {
            route = route.child(Icon::ChooseFolder.glyph(t.muted))
        }
        div()
            .id(k.id())
            .debug_selector(move || format!("home-row-{at}"))
            .role(Role::ListItem)
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .gap(px(6.))
            .child(Self::card_at(home, at, &row))
            .child(
                button_base(t, ("home-row-open", at))
                    .debug_selector(move || format!("home-row-open-{at}"))
                    .track_focus(&home.stop(&row, cx).row.clone().tab_stop(at == selected))
                    .w_full()
                    .h(px(84.))
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(t.workspace))
                    .border_1()
                    .border_color(rgb(if selected == at { t.accent } else { t.border }))
                    .aria_label(k.sentence(self.locale))
                    .child(route)
                    .on_click(cx.listener(move |s, e: &gpui::ClickEvent, w, c| {
                        if e.click_count() == 2 || e.is_keyboard() {
                            s.choose_row(row.clone(), Act::Look, w, c)
                        } else if let Some(h) = s.home.as_mut() {
                            h.give_keys_to(&row, w, c);
                            c.notify()
                        }
                    })),
            )
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(k.name.clone()),
            )
            .when(k.lost() || k.failed() || k.folder.is_some(), |tile| {
                tile.child(
                    div()
                        .text_size(px(12.))
                        .truncate()
                        .text_color(rgb(if k.failed() { t.danger } else { t.muted }))
                        .child(if k.lost() || k.failed() {
                            k.line.clone()
                        } else {
                            k.folder.clone().unwrap_or_default()
                        }),
                )
            })
    }
    pub(in crate::studio::home) fn shelf(
        &self,
        home: &Home,
        frame: Frame,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let label = |en, vi| self.locale.label(Msg::Source(en, vi));
        let rows = self.home_order(&self.home_query(cx));
        home.shown.set(rows.len());
        let selected = home.tab_at(&rows);
        let current = self
            .known(home, rows.get(selected).cloned().into_iter().collect())
            .pop();
        let first = current.is_none();
        let mut left = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(14.))
            .w(px(frame.page * 0.3))
            .flex_none();
        let empty = Sketch::default();
        let title = |name: String| {
            div()
                .debug_selector(|| "home-heading".into())
                .role(Role::Heading)
                .w_full()
                .text_size(px(30.))
                .line_height(px(38.))
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(name)
        };
        let steps = if let Some(k) = &current {
            left = left
                .child(title(k.name.clone()))
                .child(div().text_color(rgb(t.muted)).child(k.line.clone()))
                .child(self.shelf_actions(home, selected, k, t, cx));
            &*k.sketch
        } else {
            let text = label("Open the sample", "Mở mẫu");
            left = left
                .child(
                    div()
                        .text_color(rgb(t.muted))
                        .child(label("Sample workflow", "Quy trình mẫu")),
                )
                .child(title(label("Orders by shop", "Đơn theo cửa hàng").into()))
                .child(label(
                    "Count paid orders by shop in a sample of 36 orders.",
                    "Đếm đơn đã trả của từng cửa hàng trong 36 đơn mẫu.",
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            ui::dialog::primary(t, button_base(t, "home-try"))
                                .debug_selector(|| "home-try".into())
                                .h(px(38.))
                                .px_3()
                                .aria_label(text)
                                .child(text)
                                .on_click(cx.listener(|s, _, w, c| s.try_sample(w, c))),
                        )
                        .child(self.new_button(true, t, cx))
                        .child(self.open_button(t, cx)),
                );
            home.sample.as_ref().unwrap_or(&empty)
        };
        let preview = self.shelf_picture(steps, first, t, frame.page * 0.7 - 36.);
        let hero = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(36.))
            .h(px(if first {
                frame.room * 0.44
            } else if frame.low {
                222.
            } else {
                300.
            }))
            .flex_none()
            .child(left)
            .map(|hero| {
                if cx.reduce_motion() {
                    hero.child(preview)
                } else {
                    hero.child(preview.with_animation(
                        ("preview", selected),
                        Animation::new(Duration::from_millis(150)),
                        |p, f| p.opacity(0.45 + f * 0.55),
                    ))
                }
            });
        let mut page = div().flex().flex_col().w_full().gap(px(22.));
        if first {
            home.lines.borrow_mut().clear();
            return page
                .pt(px(frame.room * 0.17))
                .child(hero)
                .child(self.templates_link(home, t, cx));
        }
        page = page.child(hero).child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .child(label("Your workflows", "Quy trình của bạn")),
                )
                .child(self.new_button(true, t, cx))
                .child(self.open_button(t, cx))
                .child(self.templates_link(home, t, cx)),
        );
        let cols = if frame.page > 1400. { 6 } else { 5 };
        let high = (frame.room - if frame.low { 360. } else { 450. }).max(164.);
        let top = -f32::from(home.shelf_scroll.offset().y);
        let mut list = div()
            .id("home-recent")
            .debug_selector(|| "home-recent".into())
            .role(Role::List)
            .w_full()
            .h(px(high))
            .overflow_y_scroll()
            .track_scroll(&home.shelf_scroll)
            .flex()
            .flex_col();
        let now = jiff::Zoned::now();
        let group = |row: &Row| {
            let Row::File(path) = row else { return 0 };
            let Some(stamp) = self.recent_history.opened.get(path) else {
                return 2;
            };
            let Ok(time) = jiff::Timestamp::from_microsecond(*stamp as i64) else {
                return 2;
            };
            let day = time.to_zoned(now.time_zone().clone()).date();
            if day >= now.date() {
                0
            } else if day.duration_until(now.date()).as_secs() <= 7 * 86400 {
                1
            } else {
                2
            }
        };
        let mut y = 0.;
        let mut start = 0;
        let mut lines = home.lines.borrow_mut();
        lines.clear();
        for (g, text) in [
            label("Today", "Hôm nay"),
            label("Past 7 days", "7 ngày qua"),
            label("Older", "Trước đó"),
        ]
        .into_iter()
        .enumerate()
        {
            let n = rows[start..]
                .iter()
                .take_while(|row| group(row) == g)
                .count();
            if n == 0 {
                continue;
            }
            list = list.child(
                div()
                    .flex_none()
                    .h(px(30.))
                    .text_color(rgb(t.muted))
                    .child(format!("{text}   {n}")),
            );
            y += 30.;
            for (j, chunk) in rows[start..start + n].chunks(cols).enumerate() {
                let at = start + j * cols;
                lines.extend(std::iter::repeat_n(y, chunk.len()));
                let mut line = div().flex_none().w_full().h(px(148.)).flex().gap(px(16.));
                if y + 148. >= top && y <= top + high {
                    for (i, k) in self.known(home, chunk.to_vec()).iter().enumerate() {
                        line = line.child(self.shelf_tile(home, (at + i, selected), k, t, cx))
                    }
                    line = line.children((chunk.len()..cols).map(|_| div().flex_1()));
                }
                list = list.child(line);
                y += 148.;
            }
            start += n;
        }
        page.child(list)
    }
}
