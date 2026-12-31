//! How Home looks: the bar, the entries at the left on the ground, and one
//! white panel with what there is to open and to start from.
use super::*;
use commands::tip;
use palette::Command as Cmd;

const HOME: Msg = Msg::Source("Home", "Trang chủ");
const HEADING: Msg = Msg::Source(
    "What do you want to automate?",
    "Bạn muốn tự động hóa việc gì?",
);
const SEARCH: Msg = Msg::Source("Search workflows and templates", "Tìm quy trình và mẫu");
const OPEN: Msg = Msg::Source("Open…", "Mở…");
const NEW: Msg = Msg::Source("New workflow", "Quy trình mới");
const RECENT: Msg = Msg::Source("Recent", "Gần đây");
const START: Msg = Msg::Source("Start from a template", "Bắt đầu từ mẫu");
const RUN: Msg = Msg::Source("Run", "Chạy");
const FIND: Msg = Msg::Source("Find file…", "Tìm tệp…");
const FORGET: Msg = Msg::Source("Remove from list", "Bỏ khỏi danh sách");
const BROKEN: Msg = Msg::Source("Can't be opened", "Không mở được");
const LOOK_ONLY: Msg = Msg::Source("Can only be viewed", "Chỉ xem được");
const GONE: Msg = Msg::Source("File not found", "Không tìm thấy tệp");
const IS_OPEN: Msg = Msg::Source("Open now", "Đang mở");
const UNSAVED: Msg = Msg::Source("Open now, not saved", "Đang mở, chưa lưu");
const CHANGED: Msg = Msg::Source("Open now, unsaved changes", "Đang mở, có thay đổi chưa lưu");
const NOTHING: Msg = Msg::Source(
    "No matching workflows or templates",
    "Không tìm thấy quy trình hoặc mẫu phù hợp",
);
const CLEAR: Msg = Msg::Source("Clear search", "Xóa nội dung tìm kiếm");

/// The entries with their words, and with the icons alone.
const SIDE: f32 = 208.;
const SIDE_ICONS: f32 = 52.;
/// From here the entries have their words.
const WIDE: i32 = 900;
const ENTRY: f32 = 36.;
const ROW: f32 = 46.;
/// Lines longer than this are hard to follow to their end.
const MEASURE: f32 = 1040.;
const FIND_WIDTH: f32 = 420.;
const LOGO: f32 = 24.;

impl Place {
    fn text(self) -> (Msg, Icon, &'static str) {
        match self {
            Self::Workflows => (
                Msg::Source("Workflows", "Quy trình"),
                Icon::Workflows,
                "home-workflows",
            ),
            Self::Templates => (
                Msg::Source("Templates", "Mẫu"),
                Icon::Templates,
                "home-templates",
            ),
            Self::Settings => (
                Msg::Source("Settings", "Cài đặt"),
                Icon::Settings,
                "home-settings",
            ),
            Self::Help => (Msg::Source("Help", "Trợ giúp"), Icon::Info, "home-help"),
        }
    }
}

/// One line about the file for the row, and whether it is a problem.
struct Told {
    text: String,
    wrong: bool,
}

impl Studio {
    fn told(&self, row: &Row, fact: Fact) -> Told {
        let label = |text: Msg| self.locale.label(text);
        let text = match row {
            Row::Open => label(if self.document.path().is_none() {
                UNSAVED
            } else if self.document.editable().is_some_and(Draft::is_dirty) {
                CHANGED
            } else {
                IS_OPEN
            })
            .to_owned(),
            Row::File(_) if matches!(fact.state, State::Missing | State::Broken) => {
                let gone = fact.state == State::Missing;
                return Told {
                    text: label(if gone { GONE } else { BROKEN }).to_owned(),
                    wrong: true,
                };
            }
            Row::File(_) if fact.state == State::ReadOnly => label(LOOK_ONLY).to_owned(),
            Row::File(_) => fact.edited.map_or_else(String::new, |edited| {
                let ago = workflow_manager::RecentHistory::elapsed_label(
                    self.locale,
                    edited,
                    preferences::now(),
                );
                let mut letters = ago.chars();
                let ago = letters.next().map_or_else(String::new, |first| {
                    first.to_lowercase().chain(letters).collect()
                });
                format!("{} {ago}", label(Msg::Source("Edited", "Sửa")))
            }),
        };
        Told { text, wrong: false }
    }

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
        let words = adaptive::viewport(window).0 >= WIDE;
        let gutter = px(crate::workbench::m::GUTTER as f32);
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
            .on_action(cx.listener(|this, _: &NextCommand, w, c| this.move_in_home(false, w, c)))
            .on_action(cx.listener(|this, _: &PreviousCommand, w, c| this.move_in_home(true, w, c)))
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
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(gutter)
                    .pl(gutter)
                    .pr(gutter)
                    .pb(gutter)
                    .child(self.home_side(home, words, &shell, theme, window, cx))
                    .child(self.home_panel(home, &shell, theme, window, cx)),
            )
            .when_some(self.settings.as_ref(), |root, settings| {
                root.child(self.below_bar(self.appearance(settings, theme, cx)))
            })
            .into_any_element()
    }

    fn tab_in_home(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.focus_step(back, window, cx);
        } else if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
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
                            .glass_field(locale.label(SEARCH), theme, "home-search"),
                    ),
            )
            // The search stands in the middle of the bar, not of what is left.
            .child(div().flex_1())
    }

    fn home_side(
        &self,
        home: &Home,
        words: bool,
        shell: &Shell,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let here = match home.page {
            Page::Workflows => Place::Workflows,
            Page::Templates => Place::Templates,
        };
        let at = home
            .places
            .iter()
            .position(|place| place.is_focused(window))
            .unwrap_or(here as usize);
        let entry = |place: Place| {
            let index = place as usize;
            let (name, icon, id) = place.text();
            let name = locale.label(name);
            let chosen = place == here;
            button_base(theme, id)
                .debug_selector(move || id.into())
                .track_focus(&home.places[index].clone().tab_stop(at == index))
                .aria_label(name)
                .h(px(ENTRY.max(shell.control())))
                .gap(px(10.))
                .px(px(9.))
                .map(|entry| {
                    if chosen {
                        entry
                            .aria_selected(true)
                            .bg(rgb(theme.workspace))
                            .shadow_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        entry.hover(move |entry| entry.bg(rgb(theme.hover)))
                    }
                })
                // One slot, so that the words of all entries start together.
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .w(px(metrics::GLYPH))
                        .child(icon.glyph(if chosen { theme.ink } else { theme.muted })),
                )
                .when(words, |entry| entry.child(name))
                .when(!words, |entry| {
                    entry.justify_center().tooltip(tip(theme, name))
                })
                .on_click(cx.listener(move |this, _, w, c| this.choose_place(place, w, c)))
        };
        let [workflows, templates, settings, help] = Place::ALL.map(entry);
        div()
            .id("home-side")
            .debug_selector(|| "home-side".into())
            .role(Role::Navigation)
            .aria_label(locale.label(HOME))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if words { SIDE } else { SIDE_ICONS }))
            .gap(px(2.))
            .child(workflows)
            .child(templates)
            .child(div().flex_1())
            .child(settings)
            .child(help)
    }

    fn home_panel(
        &self,
        home: &Home,
        shell: &Shell,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let query = self.home_query(cx);
        let looking = !query.is_empty();
        let rows = if looking || home.page == Page::Workflows {
            self.home_rows(&query)
        } else {
            Vec::new()
        };
        let starts = self.home_starts(&query);
        let nothing = rows.is_empty() && starts.is_empty();
        let heading = |text: Msg| {
            div()
                .id(locale.label(text))
                .pt(px(metrics::SPACE_24))
                .pb(px(metrics::SPACE_8))
                .role(Role::Heading)
                .aria_label(locale.label(text))
                .font_weight(FontWeight::SEMIBOLD)
                .child(locale.label(text))
        };
        let content = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(MEASURE))
            .px(px(metrics::SPACE_20))
            .pt(px(metrics::SPACE_24))
            .pb(px(metrics::SPACE_24))
            .child(self.home_head(home, theme, cx))
            .when_some(self.home_trouble(home), |content, problem| {
                content.child(self.home_problem(problem, theme, cx))
            })
            .when(!rows.is_empty(), |content| {
                content.child(heading(RECENT)).child(
                    div()
                        .id("home-recent")
                        .debug_selector(|| "home-recent".into())
                        .role(Role::List)
                        .aria_label(locale.label(RECENT))
                        .flex()
                        .flex_col()
                        // The icons of the rows stand under the heading.
                        .mx(px(-metrics::SPACE_10))
                        .children(rows.iter().enumerate().map(|(index, row)| {
                            let at = (index, rows.len());
                            self.home_row(home, at, row, shell, theme, window, cx)
                        })),
                )
            })
            .when(!starts.is_empty(), |content| {
                content
                    .child(heading(START))
                    .child(
                        div()
                            .pb(px(metrics::SPACE_12))
                            .text_color(rgb(theme.muted))
                            .child(locale.label(Msg::Source(
                                "Open a copy without running it. Workflow and variable names stay in English.",
                                "Mở bản sao mà không chạy. Tên quy trình và tên biến trong mẫu vẫn giữ nguyên tiếng Anh.",
                            ))),
                    )
                    .child(self.home_cards(home, &starts, shell, theme, cx))
            })
            .when(nothing, |content| {
                content.child(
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
                                .aria_label(locale.label(NOTHING))
                                .text_color(rgb(theme.muted))
                                .child(locale.label(NOTHING)),
                        )
                        .child(
                            ui::dialog::secondary(theme, button(theme, "home-clear-search"))
                                .debug_selector(|| "home-clear-search".into())
                                .aria_label(locale.label(CLEAR))
                                .child(locale.label(CLEAR))
                                .on_click(cx.listener(|this, _, w, c| {
                                    this.dismiss_home(w, c);
                                    this.focus_home_search(w, c);
                                })),
                        ),
                )
            });
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.workspace))
            .child(
                div()
                    .id("home-panel")
                    .debug_selector(|| "home-panel".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&home.scroll)
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(content),
            )
    }

    fn home_head(&self, _: &Home, theme: Theme, cx: &Context<Self>) -> Div {
        let locale = self.locale;
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .id("home-heading")
                    .debug_selector(|| "home-heading".into())
                    .role(Role::Heading)
                    .aria_label(locale.label(HEADING))
                    .text_size(px(metrics::HEADING))
                    .line_height(px(metrics::HEADING_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(HEADING)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .child(self.compare_files_button(theme, cx))
                    .child(
                        ui::dialog::secondary(theme, button(theme, "home-open"))
                            .debug_selector(|| "home-open".into())
                            .px_3()
                            .aria_label(locale.label(OPEN))
                            .aria_keyshortcuts("Control+O")
                            .tooltip(tip(theme, &format!("{} Ctrl+O", Cmd::Open.label(locale))))
                            .child(locale.label(OPEN))
                            .on_click(cx.listener(|this, _, w, c| this.open_file_from_home(w, c))),
                    )
                    .child(
                        ui::dialog::primary(theme, button_base(theme, "home-new"))
                            .debug_selector(|| "home-new".into())
                            .px_3()
                            .gap(px(6.))
                            .aria_label(locale.label(NEW))
                            .aria_keyshortcuts("Control+N")
                            .tooltip(tip(theme, &format!("{} Ctrl+N", locale.label(NEW))))
                            .child(Icon::Plus.glyph(theme.accent_on))
                            .child(locale.label(NEW))
                            .on_click(cx.listener(|this, _, w, c| {
                                this.start_example(Example::Blank, w, c);
                            })),
                    ),
            )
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

    #[allow(clippy::too_many_arguments)]
    fn home_row(
        &self,
        home: &Home,
        (index, count): (usize, usize),
        row: &Row,
        shell: &Shell,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let stop = &home.rows[index];
        let path = match row {
            Row::Open => self.document.path(),
            Row::File(path) => Some(path.as_path()),
        };
        let fact = path
            .and_then(|path| home.facts.get(path))
            .copied()
            .unwrap_or_default();
        // What is open is known better than what lies on the disk.
        let first = match row {
            Row::Open => self
                .document
                .editable()
                .and_then(|draft| draft.document().body().first())
                .map(|node| (node_icon(node), node_family(node))),
            Row::File(_) => fact.first,
        };
        let name = self.row_name(row);
        let told = self.told(row, fact);
        // Two files of one name are told apart by their folders.
        let folder = path.and_then(|path| {
            workflow_manager::duplicate_recent_folder(path, &self.recent_workflows)
        });
        let sentence = [
            Some(name.as_str()),
            folder.as_deref(),
            Some(told.text.as_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        let lively = home.hovered == Some(index) || stop.holds(window);
        let tile = first.map_or_else(
            || library::tile_ground().child(Icon::Workflow.glyph(theme.muted)),
            |(icon, family)| {
                let family = theme.tone(family);
                library::tile_ground()
                    .bg(rgb(family.fill))
                    .child(icon.glyph(family.ink))
            },
        );
        // Tab reaches one row, also when the words left fewer of them.
        let stops = home.at_row.min(count - 1) == index;
        // What a button on the row does is not a press on the row too: each
        // of them ends its click.
        let act = |id: &'static str, text: Msg, focus: &FocusHandle| {
            let text = locale.label(text);
            button(theme, (id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .track_focus(&focus.clone().tab_stop(stops))
                .h(px(28.))
                .px(px(10.))
                .gap(px(6.))
                .bg(rgb(theme.workspace))
                .border_color(rgb(theme.button_edge))
                .aria_label(format!("{text} {name}"))
                .child(text)
        };
        let gone = matches!(row, Row::File(_)) && fact.state == State::Missing;
        let (open, run) = (row.clone(), row.clone());
        let missing = path.map(Path::to_path_buf).filter(|_| gone);
        let can_run = match row {
            Row::Open => self.document.editable().is_some(),
            Row::File(_) => fact.state == State::Fine,
        };
        div()
            .id(("home-row", index))
            .debug_selector(move || format!("home-row-{index}"))
            .role(Role::ListItem)
            .relative()
            .flex()
            .items_center()
            // What to do with a file that is gone goes under its name where
            // the row is too short for both.
            .map(|line| {
                let height = px(ROW.max(shell.line + 20.));
                if gone {
                    line.flex_wrap().min_h(height).py(px(metrics::SPACE_8))
                } else {
                    line.h(height)
                }
            })
            .px(px(metrics::SPACE_10))
            .gap(px(metrics::SPACE_12))
            .rounded(px(metrics::CONTROL_RADIUS))
            .hover(move |row| row.bg(rgb(theme.hover)))
            .on_hover(cx.listener(move |this, over: &bool, _, c| {
                if let Some(home) = &mut this.home {
                    if *over {
                        home.hovered = Some(index);
                    } else if home.hovered == Some(index) {
                        home.hovered = None;
                    }
                    c.notify();
                }
            }))
            // The whole row opens; its own buttons lie over that.
            .child(
                button_base(theme, ("home-row-open", index))
                    .debug_selector(move || format!("home-row-open-{index}"))
                    .track_focus(&stop.row.clone().tab_stop(stops))
                    .absolute()
                    .inset_0()
                    .h_auto()
                    .aria_label(sentence)
                    .when_some(path, |row, path| {
                        row.tooltip(tip(theme, &path.display().to_string()))
                    })
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.choose_row(open.clone(), false, w, c);
                    })),
            )
            .child(tile)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .when_some(folder, |line, folder| {
                        line.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .child(folder),
                        )
                    }),
            )
            .child(
                div()
                    .debug_selector(move || format!("home-row-told-{index}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(shell.caption))
                    .text_color(rgb(if told.wrong {
                        theme.warning
                    } else {
                        theme.muted
                    }))
                    .when(told.wrong, |line| {
                        line.child(Icon::Warning.glyph(theme.warning))
                    })
                    .child(told.text),
            )
            .when(lively && can_run, |line| {
                line.child(act("home-row-run", RUN, &stop.act).on_click(cx.listener(
                    move |this, _, w, c| {
                        c.stop_propagation();
                        this.choose_row(run.clone(), true, w, c);
                    },
                )))
            })
            .when_some(missing, |line, path| {
                let forget = path.clone();
                line.child(act("home-row-find", FIND, &stop.act).on_click(cx.listener(
                    move |this, _, w, c| {
                        c.stop_propagation();
                        this.choose_from_home(Some(path.clone()), w, c);
                    },
                )))
                .child(
                    act("home-row-forget", FORGET, &stop.forget).on_click(cx.listener(
                        move |this, _, w, c| {
                            c.stop_propagation();
                            this.forget_from_home(forget.clone(), w, c);
                        },
                    )),
                )
            })
    }

    fn home_cards(
        &self,
        home: &Home,
        starts: &[Example],
        shell: &Shell,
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
                .border_color(rgb(theme.border))
                .hover(move |card| card.bg(rgb(theme.hover)))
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
            .grid()
            .grid_cols(2)
            .gap(px(metrics::SPACE_12))
            .children(cards)
    }
}
