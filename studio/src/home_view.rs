//! How Home looks: the bar, and under it the ground of the canvas with what
//! there is to open and to begin with.
use super::*;
use commands::tip;
use flows::Frame;

const HOME: Msg = Msg::Source("Home", "Trang chủ");
pub(super) const HEADING: Msg = Msg::Source(
    "What do you want to automate?",
    "Bạn muốn tự động hóa việc gì?",
);
const SEARCH: Msg = Msg::Source("Search workflows and templates", "Tìm quy trình và mẫu");
pub(super) const OPEN: Msg = Msg::Source("Open…", "Mở…");
pub(super) const NEW: Msg = Msg::Source("New workflow", "Quy trình mới");
const START: Msg = Msg::Source("Start from a template", "Bắt đầu từ mẫu");
const NOTHING: Msg = Msg::Source(
    "No matching workflows or templates",
    "Không tìm thấy quy trình hoặc mẫu phù hợp",
);
const CLEAR: Msg = Msg::Source("Clear search", "Xóa nội dung tìm kiếm");

const FIND_WIDTH: f32 = 420.;
const LOGO: f32 = 24.;

impl Studio {
    pub(in crate::studio) fn home_view(
        &self,
        home: &Home,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let scale = cx.text_scale_factor();
        #[cfg(test)]
        let scale = cx
            .try_global::<StudioHeaderTestScale>()
            .map_or(scale, |s| s.0);
        let shell = self.measure_shell(window, scale);
        // The names of the steps are in the language that was here then.
        if home.locale != self.locale {
            cx.defer_in(window, |studio, window, cx| {
                if (studio.home.as_ref()).is_some_and(|home| home.locale != studio.locale) {
                    studio.look_at_recents(window, cx);
                }
            });
        }
        div()
            .id("lensweft-home")
            .debug_selector(|| "home".into())
            .role(Role::Application)
            .aria_label("Lensweft Studio")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(theme.ground))
            .text_color(rgb(theme.ink))
            .font(crate::style::interface_font())
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .track_focus(&home.focus)
            .key_context(if self.settings.is_some() {
                "Appearance"
            } else {
                "Home"
            })
            .on_action(cx.listener(|this, _: &Dismiss, w, c| this.dismiss_home(w, c)))
            .on_action(cx.listener(|this, _: &SearchCommands, w, c| this.focus_home_search(w, c)))
            .on_action(
                cx.listener(|this, _: &NextCommand, w, c| this.move_in_home(Way::Down, w, c)),
            )
            .on_action(cx.listener(|this, _: &PreviousCommand, w, c| {
                this.move_in_home(Way::Up, w, c);
            }))
            .on_action(cx.listener(|this, _: &Left, w, c| this.move_in_home(Way::Left, w, c)))
            .on_action(cx.listener(|this, _: &Right, w, c| this.move_in_home(Way::Right, w, c)))
            .on_action(cx.listener(|this, _: &RunHere, w, c| this.run_focused_row(w, c)))
            .on_action(cx.listener(|this, _: &Submit, w, c| this.open_found(w, c)))
            .on_action(cx.listener(|this, _: &NewWorkflow, w, c| {
                this.start_example(Example::Blank, w, c);
            }))
            .on_action(cx.listener(|this, _: &Open, w, c| this.open_file_from_home(w, c)))
            .on_action(cx.listener(|this, _: &OpenSettings, w, c| {
                this.choose_place(Place::Settings, w, c);
            }))
            .on_action(
                cx.listener(|this, _: &ChooseSetting, w, c| this.choose_focused_setting(w, c)),
            )
            .on_action(cx.listener(|this, _: &Tab, w, c| this.tab_in_home(false, w, c)))
            .on_action(cx.listener(|this, _: &BackTab, w, c| this.tab_in_home(true, w, c)))
            .child(self.home_bar(home, &shell, theme, cx))
            .child(self.home_panel(home, &shell, theme, window, cx))
            .when_some(self.settings.as_ref(), |root, settings| {
                root.child(self.below_bar(self.appearance(settings, theme, cx)))
            })
            .into_any_element()
    }

    fn tab_in_home(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.focus_step(back, window, cx);
            return;
        } else if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        self.reveal_in_home(window, cx);
    }

    fn home_bar(
        &self,
        home: &Home,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let own_frame = self.own_frame;
        let back = (!self.nothing_open).then(|| {
            format!(
                "{} {}",
                locale.label(Msg::Source("Back to", "Về lại")),
                self.bar_title()
            )
        });
        let logo = button_base(theme, "home-logo")
            .debug_selector(|| "home-logo".into())
            .h(px(shell.control()))
            .px_1()
            .child(shell_bar::bird(LOGO, theme))
            .map(|logo| match back {
                Some(back) => logo
                    .hover(move |logo| logo.bg(rgb(theme.hover)))
                    .aria_label(back.clone())
                    .tooltip(tip(theme, &format!("{back} · Esc")))
                    .on_click(cx.listener(|this, _, w, c| this.leave_home(w, c))),
                None => logo
                    .role(Role::Image)
                    .aria_label("Lensweft")
                    .tab_stop(false)
                    .cursor_default(),
            });
        let acts = move |part: Div| if own_frame { part.occlude() } else { part };
        div()
            .debug_selector(|| "home-bar".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(shell.layout.chrome.tabs as f32))
            .pl(px(crate::workbench::m::GUTTER as f32 + 4.))
            .pr(px(shell.bar_end + crate::workbench::m::GUTTER as f32))
            .gap_3()
            .children(self.bar_drag_area())
            .child(
                div().flex().flex_1().min_w_0().child(
                    acts(div()).flex().items_center().gap_1().child(logo).child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(locale.label(HOME)),
                    ),
                ),
            )
            .child(
                acts(div())
                    .debug_selector(|| "home-search".into())
                    .key_context("HomeSearch")
                    .w(px(FIND_WIDTH))
                    .flex_shrink(1.)
                    .min_w_0()
                    .child(
                        home.search
                            .quiet_glass_field(locale.label(SEARCH), "home-search"),
                    ),
            )
            // The search stands in the middle of the bar, not of what is left.
            .child(
                div().flex().flex_1().justify_end().child(
                    acts(div())
                        .flex()
                        .gap_1()
                        .child(self.bar_icon(home, Place::Help, theme, cx))
                        .child(self.bar_icon(home, Place::Settings, theme, cx)),
                ),
            )
    }

    fn bar_icon(
        &self,
        home: &Home,
        place: Place,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (text, icon, id) = match place {
            Place::Settings => (
                Msg::Source("Settings", "Cài đặt"),
                Icon::Settings,
                "home-settings",
            ),
            _ => (Msg::Source("Help", "Trợ giúp"), Icon::Info, "home-help"),
        };
        let text = self.locale.label(text);
        button(theme, id)
            .debug_selector(move || id.into())
            .track_focus(&home.places[place as usize].clone().tab_stop(true))
            .size(px(32.))
            .justify_center()
            .aria_label(text)
            .tooltip(tip(theme, text))
            .child(icon.glyph(theme.muted))
            .on_click(cx.listener(move |this, _, w, c| this.choose_place(place, w, c)))
    }

    fn home_panel(
        &self,
        home: &Home,
        shell: &Shell,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let query = self.home_query(cx);
        let frame = Frame::new(window, shell);
        let shelf = frame.page >= 980.
            && shell.line <= 26.
            && home.page == Page::Workflows
            && (query.is_empty()
                || (!self.home_order(&query).is_empty() && self.home_starts(&query).is_empty()));
        home.on_shelf.set(shelf);
        let content = if shelf {
            self.shelf(home, frame, theme, cx)
        } else if !query.is_empty() {
            self.home_found(home, &query, shell, frame, theme, window, cx)
        } else if home.page == Page::Templates {
            self.home_templates(home, shell, frame, theme, cx)
        } else {
            self.home_day(home, frame, theme, window, cx)
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .map(|panel| {
                if shelf {
                    let sketch = match home.at_row.as_ref().or(self.home_order(&query).first()) {
                        Some(Row::File(path)) => home.facts.get(path).map(|f| f.sketch.as_ref()),
                        Some(Row::Open) => home.open.as_ref().map(|f| f.sketch.as_ref()),
                        None => home.sample.as_ref(),
                    };
                    let (air, to) = if self.dark {
                        (0x162523, 0x17191a)
                    } else {
                        (0xe0efed, 0xf0f0ea)
                    };
                    let from = sketch
                        .and_then(|s| s.beads.first())
                        .map_or(air, |b| theme.tone(b.family).fill);
                    panel.bg(gpui::linear_gradient(
                        165.,
                        gpui::linear_color_stop(rgb(from), 0.),
                        gpui::linear_color_stop(rgb(to), 1.),
                    ))
                } else {
                    panel.child(flows::dotted(theme))
                }
            })
            .child(
                div()
                    .id("home-panel")
                    .debug_selector(|| "home-panel".into())
                    .relative()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&home.scroll)
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(frame.page))
                            .pt(px(frame.top()))
                            .pb(px(metrics::SPACE_24))
                            .when_some(self.home_trouble(home), |content, problem| {
                                content.child(self.home_problem(problem, theme, cx))
                            })
                            .child(content),
                    ),
            )
    }

    /// What has the words of the search in it: workflows, and then templates.
    #[allow(clippy::too_many_arguments)]
    fn home_found(
        &self,
        home: &Home,
        query: &str,
        shell: &Shell,
        frame: Frame,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let known = self.known(home, self.home_rows(query));
        let starts = self.home_starts(query);
        let count = known.len();
        let tab = home.tab_at(known.iter().map(|known| &known.row));
        div()
            .flex()
            .flex_col()
            .gap(px(metrics::SPACE_24))
            .when(count > 0, |found| {
                let cards = { known.iter().enumerate() }.map(|(at, known)| {
                    self.flow_card(home, (at, tab), known, frame, theme, window, cx)
                });
                found.child(self.home_list(frame).children(cards))
            })
            .when(!starts.is_empty(), |found| {
                found.child(self.home_cards(home, &starts, shell, frame, theme, cx))
            })
            .when(count == 0 && starts.is_empty(), |found| {
                found.child(self.home_nothing(theme, cx))
            })
    }

    fn home_list(&self, frame: Frame) -> Stateful<Div> {
        div()
            .id("home-recent")
            .debug_selector(|| "home-recent".into())
            .role(Role::List)
            .aria_label(self.locale.label(Msg::Source("Recent", "Gần đây")))
            .flex()
            .flex_wrap()
            .gap(px(frame.gap()))
    }

    fn home_nothing(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let label = |text: Msg| self.locale.label(text);
        div()
            .debug_selector(|| "home-nothing".into())
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .pt(px(64.))
            .child(
                div()
                    .id("home-nothing")
                    .role(Role::Status)
                    .aria_label(label(NOTHING))
                    .text_color(rgb(theme.muted))
                    .child(label(NOTHING)),
            )
            .child(
                ui::dialog::secondary(theme, button(theme, "home-clear-search"))
                    .debug_selector(|| "home-clear-search".into())
                    .aria_label(label(CLEAR))
                    .child(label(CLEAR))
                    .on_click(cx.listener(|this, _, w, c| {
                        this.dismiss_home(w, c);
                        this.focus_home_search(w, c);
                    })),
            )
    }

    /// The page of the templates, with the way back to the workflows.
    fn home_templates(
        &self,
        home: &Home,
        shell: &Shell,
        frame: Frame,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let back = self.locale.label(Msg::Source("Workflows", "Quy trình"));
        let title = self.locale.label(START);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(metrics::SPACE_12))
            .child(
                button(theme, "home-workflows")
                    .debug_selector(|| "home-workflows".into())
                    .track_focus(
                        &home.places[Place::Workflows as usize]
                            .clone()
                            .tab_stop(true),
                    )
                    .ml(px(-10.))
                    .px(px(10.))
                    .gap(px(8.))
                    .text_color(rgb(theme.muted))
                    .aria_label(back)
                    .child(Icon::Back.glyph(theme.muted))
                    .child(back)
                    .on_click(cx.listener(|this, _, w, c| {
                        this.choose_place(Place::Workflows, w, c);
                    })),
            )
            .child(
                div()
                    .id("home-heading")
                    .debug_selector(|| "home-heading".into())
                    .role(Role::Heading)
                    .aria_label(title)
                    .text_size(px(metrics::HEADING))
                    .line_height(px(metrics::HEADING_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(theme.ground))
                    .child(title),
            )
            .child(self.home_cards(home, &self.home_starts(""), shell, frame, theme, cx))
            .child(div().flex().flex_wrap().gap_2().children(
                (0..flows::FIRSTS.len()).map(|at| self.first(home, at, theme, cx).w(px(260.))),
            ))
    }

    fn home_problem(&self, text: SharedString, theme: Theme, cx: &Context<Self>) -> Div {
        let close = self.locale.label(Msg::Source("Close", "Đóng"));
        div().pt_4().child(
            div()
                .id("home-problem")
                .debug_selector(|| "home-problem".into())
                .role(Role::Alert)
                .aria_label(text.clone())
                .flex()
                .items_center()
                .gap_2()
                .pl_3()
                .pr_1()
                .py_1()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.danger))
                .child(Icon::Warning.glyph(theme.danger).flex_none())
                .child(div().flex_1().min_w_0().child(text))
                .child(
                    button(theme, "home-problem-close")
                        .debug_selector(|| "home-problem-close".into())
                        .size(px(28.))
                        .justify_center()
                        .aria_label(close)
                        .tooltip(tip(theme, close))
                        .child(Icon::Close.glyph(theme.muted))
                        .on_click(cx.listener(|this, _, w, c| {
                            if let Some(home) = &mut this.home {
                                home.problem = None;
                                home.told = this.notice_epoch;
                                w.focus(&home.focus, c);
                                c.notify();
                            }
                        })),
                ),
        )
    }

    fn home_cards(
        &self,
        home: &Home,
        starts: &[Example],
        shell: &Shell,
        frame: Frame,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let at_start = home.at_start.min(starts.len().saturating_sub(1));
        let cards = starts.iter().copied().enumerate().map(|(index, start)| {
            let (title, line) = start_text(start, locale);
            let icons = STARTS
                .iter()
                .position(|known| *known == start)
                .map(|at| home.drawings[at].clone())
                .unwrap_or_default();
            button_base(theme, ("home-start", index))
                .debug_selector(move || format!("home-start-{index}"))
                .track_focus(&home.starts[index].clone().tab_stop(at_start == index))
                .aria_label(format!("{title}. {line}"))
                .h_auto()
                .flex_col()
                .items_start()
                .gap(px(metrics::SPACE_10))
                .p(px(metrics::SPACE_20))
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.workspace))
                .shadow(theme.floats())
                .hover(move |card| card.bg(rgb(theme.panel)))
                .child(div().flex().gap(px(6.)).children(icons.into_iter().map(
                    |(icon, family)| {
                        let family = theme.tone(family);
                        library::tile_ground()
                            .bg(rgb(family.fill))
                            .child(icon.glyph(family.ink))
                    },
                )))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(px(4.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .text_size(px(shell.font))
                                .text_color(rgb(theme.ink))
                                .child(line),
                        ),
                )
                .on_click(cx.listener(move |this, _, w, c| this.start_example(start, w, c)))
        });
        div()
            .id("home-starts")
            .debug_selector(|| "home-starts".into())
            .role(Role::List)
            .aria_label(locale.label(START))
            .w_full()
            .grid()
            .grid_cols((frame.page / 380.).clamp(1., 3.) as u16)
            .gap(px(metrics::SPACE_12))
            .children(cards)
    }
}
