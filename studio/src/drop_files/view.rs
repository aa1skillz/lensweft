//! What a drop shows: while the files hang over the window, while they are
//! read, and what was found between them. The two files are the two edges of
//! the same cloth that Results draw after the run.
use super::*;
use crate::style::DIALOG_SCRIM;
use crate::ui::{
    dialog,
    parts::{Button, Density, Parts, Surface},
};
use gpui::{Animation, AnimationExt as _, Hsla, canvas, relative};
use lensweft_runtime::{csv::Delimiter, table_intake::Format};
use results_compare::{RowState, Strands};
use results_weave::{EDGE, HEIGHT, Shown, Weave};
use std::time::Duration;

/// The files find each other in front of the user.
const FOUND: Duration = Duration::from_millis(520);
const WIDE: f32 = 640.;
const NARROW: f32 = 440.;
/// The names of the files, before their threads.
const NAMES: f32 = 168.;

/// What the files over the window would do, and where.
#[derive(Clone, PartialEq)]
pub(in crate::studio) struct Hint {
    home: bool,
    files: Vec<String>,
    words: Msg,
    wrong: bool,
}

/// What was found between two files.
struct Found {
    names: [String; 2],
    /// How each one was read, for the one who wonders.
    formats: [String; 2],
    weave: Option<Rc<Weave>>,
    line: String,
    facts: Option<String>,
    info: Option<String>,
    /// The rule that ties more rows, and whether it is on.
    rule: Option<(usize, bool)>,
}

enum Body {
    /// The names of the files that are read now.
    Reading(Vec<String>),
    /// What stands in the way, and one way on.
    Notice(String),
    /// One of a few, or of many.
    Choice(String, Option<String>),
    Found(Box<Found>),
}

pub(super) struct Page {
    title: String,
    body: Body,
    /// The first one is where the keyboard begins, the last one cancels.
    buttons: Vec<(String, Pick, FocusHandle)>,
    scroll: ScrollHandle,
}

impl Page {
    fn new(
        title: impl Into<String>,
        body: Body,
        options: impl IntoIterator<Item = (String, Pick)>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let buttons = options
            .into_iter()
            .chain([(locale.label(Msg::Cancel).into(), Pick::Cancel)])
            .map(|(label, pick)| (label, pick, cx.focus_handle().tab_stop(true)))
            .collect();
        Self {
            title: title.into(),
            body,
            buttons,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn reading(sources: &[Source], locale: Locale, cx: &mut Context<Studio>) -> Self {
        let names = sources.iter().map(|source| source.name.clone()).collect();
        Self::new(
            locale.label(Msg::Source("Reading the files…", "Đang đọc tệp…")),
            Body::Reading(names),
            [],
            locale,
            cx,
        )
    }

    pub(super) fn question(
        question: Question,
        sources: &[Source],
        locale: Locale,
        error: Option<Msg>,
        cx: &mut Context<Studio>,
    ) -> Self {
        let body = |at: usize| {
            Body::Choice(
                sources[at].name.clone(),
                error.map(|words| locale.label(words).into()),
            )
        };
        match question {
            Question::Separator(at) => {
                let choices = Delimiter::ALL
                    .map(|d| (separator(d, locale).to_owned(), Pick::Separator(at, d)));
                Self::new(
                    locale.label(Msg::Source("Choose the separator", "Chọn dấu phân cách")),
                    body(at),
                    choices,
                    locale,
                    cx,
                )
            }
            Question::Sheet(at, sheets) => {
                let choices = sheets
                    .into_iter()
                    .map(|name| (run_results::readable(&name), Pick::Sheet(at, name)));
                Self::new(
                    locale.label(Msg::Source("Choose the sheet", "Chọn trang tính")),
                    body(at),
                    choices,
                    locale,
                    cx,
                )
            }
        }
    }

    pub(super) fn review(visit: &Visit, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compare = || say("Compare", "So sánh").to_owned();
        let format = |at: usize| match &visit.tables[at].format {
            Format::Csv {
                delimiter,
                encoding,
            } => format!("{} · {}", separator(*delimiter, locale), encoding.id()),
            Format::Excel { sheet } => run_results::readable(sheet),
        };
        let mut found = Found {
            names: [0, 1].map(|at| visit.sources[at].name.clone()),
            formats: [0, 1].map(format),
            weave: None,
            line: say(
                "No column matches the rows of both files yet",
                "Chưa có cột nào ghép được hàng của hai tệp",
            )
            .into(),
            facts: None,
            info: None,
            rule: None,
        };
        let mut options = Vec::new();
        if let Some(advice) = &visit.advice {
            found.line.clone_from(&advice.line);
            found.info.clone_from(&advice.info);
            // Without the rule nothing would match: then it is no question.
            let on = advice.rule.is_some() && (visit.ruled || advice.keys.is_empty());
            let keys = match &advice.rule {
                Some((_, keys)) if on => keys,
                _ => &advice.keys,
            };
            if !keys.is_empty() {
                options.push((compare(), Pick::Apply(keys.clone())));
            }
            if let Some((name, _)) = &advice.rule {
                if on && let Some(after) = &advice.after {
                    found.line.clone_from(after);
                }
                if !advice.keys.is_empty() {
                    found.rule = Some((options.len(), on));
                    options.push((name.clone(), Pick::Rule));
                } else {
                    found.info = Some(name.clone());
                }
            }
            if let Some(strands) = advice.partners[usize::from(on)].clone() {
                found.facts = Some(alone(&strands, &found.names, locale));
                found.weave = Some(Rc::new(Weave::new(strands, false)));
            }
        }
        if options.is_empty()
            && let [a, b] = visit.tables.as_slice()
            && let Some(key) = inspect::guess([a, b])
        {
            let name = run_results::readable(&key.0[0]);
            options.push((
                match locale {
                    Locale::En => format!("Compare by {name}"),
                    Locale::Vi => format!("So sánh theo {name}"),
                },
                Pick::Apply(vec![key]),
            ));
        }
        options.push((
            say("Choose another column", "Chọn cột ghép khác").into(),
            Pick::ReviewKey,
        ));
        Self::new(
            locale.label(COMPARE),
            Body::Found(Box::new(found)),
            options,
            locale,
            cx,
        )
    }

    pub(super) fn omitted(names: &[String], locale: Locale, cx: &mut Context<Studio>) -> Self {
        Self::new(
            locale.label(Msg::Source(
                "Shared columns cannot be compared with this key",
                "Không thể so sánh các cột chung với khóa này",
            )),
            Body::Notice(
                names
                    .iter()
                    .map(|name| run_results::readable(name))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            [(
                locale
                    .label(Msg::Source("Choose another column", "Chọn cột ghép khác"))
                    .into(),
                Pick::ReviewKey,
            )],
            locale,
            cx,
        )
    }

    pub(super) fn key(
        visit: &Visit,
        side: usize,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let choices = visit.tables[side].columns.iter().map(|name| {
            (
                run_results::readable(name),
                Pick::KeyColumn(side, name.clone()),
            )
        });
        Self::new(
            locale.label(Msg::Source(
                "Which column names each row?",
                "Cột nào cho biết mỗi hàng là gì?",
            )),
            Body::Choice(visit.sources[side].name.clone(), None),
            choices,
            locale,
            cx,
        )
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.buttons[0].2, cx);
    }

    /// The rule stays under the finger that switched it.
    pub(super) fn focus_rule(&self, window: &mut Window, cx: &mut App) {
        let rule = { self.buttons.iter() }.find(|(_, pick, _)| matches!(pick, Pick::Rule));
        match rule {
            Some((_, _, focus)) => window.focus(focus, cx),
            None => self.focus(window, cx),
        }
    }

    pub(super) fn pick(&self, index: usize) -> Option<Pick> {
        self.buttons.get(index).map(|(_, pick, _)| pick.clone())
    }

    /// The buttons as they are read: the rule beside what it changes, then the
    /// footer from Cancel to the main one.
    fn order(&self) -> Vec<usize> {
        let count = self.buttons.len();
        let rule = |at: &usize| matches!(self.buttons[*at].1, Pick::Rule);
        match self.body {
            Body::Found(_) | Body::Notice(_) => (0..count)
                .filter(rule)
                .chain((0..count).rev().filter(|at| !rule(at)))
                .collect(),
            _ => (0..count).collect(),
        }
    }
}

/// The rows without a partner, in the words that Results use later.
fn alone(strands: &Strands, names: &[String; 2], locale: Locale) -> String {
    let count = |state| strands.iter().filter(|one| one.state == state).count();
    let alone = [count(RowState::OnlyFirst), count(RowState::OnlySecond)];
    let words = { alone.into_iter().zip(names) }
        .filter(|(count, _)| *count > 0)
        .map(|(count, name)| {
            let count = locale.quantity(count);
            match locale {
                Locale::En => format!("{count} only in {name}"),
                Locale::Vi => format!("{count} chỉ có ở {name}"),
            }
        })
        .collect::<Vec<_>>();
    if words.is_empty() {
        let words = Msg::Source("Every row has its partner", "Hàng nào cũng có cặp");
        return locale.label(words).into();
    }
    words.join(" · ")
}

fn separator(delimiter: Delimiter, locale: Locale) -> &'static str {
    locale.label(match delimiter {
        Delimiter::Comma => Msg::Source("Comma (,)", "Dấu phẩy (,)"),
        Delimiter::Semicolon => Msg::Source("Semicolon (;)", "Dấu chấm phẩy (;)"),
        Delimiter::Tab => Msg::Source("Tab", "Tab"),
        Delimiter::Pipe => Msg::Source("Pipe (|)", "Dấu gạch đứng (|)"),
    })
}

/// The names stand in the threads of their files.
fn names_of(names: &[String], notes: Option<&[String]>, theme: Theme) -> Div {
    let yarn = theme.yarn();
    let line = |(at, name): (usize, &String)| {
        div()
            .h(px(2. * EDGE))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(yarn.tables[at]))
                    .child(name.clone()),
            )
            .children(notes.map(|notes| {
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(notes[at].clone())
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(6.))
                    .h(px(2.))
                    .bg(rgb(yarn.tables[at])),
            )
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .justify_between()
        .children(names.iter().take(2).enumerate().map(line))
}

/// Files whose rows nobody has read yet: loose ends, all alike.
fn loose_ends(names: &[String], theme: Theme) -> Div {
    let sides = names.len().min(2);
    let yarn = theme.yarn();
    let high = if sides == 1 { 2. * EDGE + 22. } else { HEIGHT };
    div()
        .w_full()
        .h(px(high))
        .flex()
        .child(names_of(names, None, theme).max_w(relative(0.45)))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    results_weave::paint_loose_ends(bounds, sides, yarn, window);
                },
            )
            .flex_1()
            .h_full(),
        )
}

impl Studio {
    pub(in crate::studio) fn compare_files_button(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self.locale.label(COMPARE);
        Parts::new(theme, Density::Compact)
            .action("home-compare-files", Button::Secondary, label)
            .debug_selector(|| "home-compare-files".into())
            .aria_keyshortcuts("Control+Shift+O")
            .track_focus(&self.compare_files_focus)
            .child(label)
            .on_click(cx.listener(|studio, _, window, cx| studio.choose_comparison(window, cx)))
    }

    pub(in crate::studio) fn with_home_drop(
        &self,
        screen: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.file_drop_zone(
            div().id("home-file-drop").size_full().relative(),
            None,
            true,
            cx,
        )
        .on_action(
            cx.listener(|studio, _: &CompareFiles, window, cx| {
                studio.choose_comparison(window, cx)
            }),
        )
        .child(screen)
        .children(self.drop_message(true))
        .into_any_element()
    }

    pub(in crate::studio) fn file_drop_zone(
        &self,
        target: Stateful<Div>,
        gap: Option<InsertionSlot>,
        home: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme();
        let precise = gap.is_some();
        target
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                if precise {
                    style.bg(rgb(theme.selection))
                } else {
                    style
                }
            })
            .on_drag_move(cx.listener(
                move |studio, event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    if precise {
                        return;
                    }
                    let paths = event.drag(cx).paths();
                    let (words, wrong) = match kinds(paths, false) {
                        Ok(_) if paths.len() == 1 => (
                            Msg::Source("Drop to read this file", "Thả để đọc tệp này"),
                            false,
                        ),
                        Ok(_) => (
                            Msg::Source("Drop to compare both files", "Thả để so sánh hai tệp"),
                            false,
                        ),
                        Err(words) => (words, true),
                    };
                    let name = |path: &PathBuf| {
                        let name = path.file_name().map(|name| name.to_string_lossy());
                        run_results::readable(&name.unwrap_or_default())
                    };
                    let hint = Hint {
                        home,
                        files: paths.iter().take(2).map(name).collect(),
                        words,
                        wrong,
                    };
                    if event.bounds.contains(&event.event.position)
                        && studio.drop_hint.as_ref() != Some(&hint)
                        && studio.intake_destination(None, cx).is_some()
                    {
                        studio.drop_hint = Some(hint);
                        cx.notify();
                    } else if !event.bounds.contains(&event.event.position)
                        && studio.drop_hint.is_some()
                    {
                        studio.drop_hint = None;
                        cx.notify();
                    }
                },
            ))
            .on_drop(
                cx.listener(move |studio, paths: &ExternalPaths, window, cx| {
                    studio.drop_paths(paths, gap.clone(), window, cx);
                }),
            )
    }

    /// What the files over the window would become. On Home that is all there
    /// is to look at. The canvas stays in sight below it.
    pub(in crate::studio) fn drop_message(&self, home: bool) -> Option<Stateful<Div>> {
        let hint = self.drop_hint.as_ref().filter(|hint| hint.home == home)?;
        let words = self.locale.label(hint.words);
        let theme = self.theme();
        let color = if hint.wrong { theme.warning } else { theme.ink };
        let card = div()
            .w(px(if home { 560. } else { 420. }))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(metrics::SPACE_16))
            .when(!hint.wrong, |card| {
                card.child(loose_ends(&hint.files, theme))
            })
            .child(
                div()
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(home, |words| words.text_size(px(18.)).line_height(px(26.)))
                    .text_color(rgb(color))
                    .child(words),
            );
        let card = match home {
            true => card,
            false => card
                .p(px(metrics::SPACE_16))
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.workspace))
                .shadow(theme.floats()),
        };
        let veil: Hsla = rgb(theme.canvas).into();
        Some(
            div()
                .id("file-drop-message")
                .debug_selector(|| "file-drop-message".into())
                .role(Role::Status)
                .aria_label(words)
                .absolute()
                .inset_0()
                .p(px(metrics::SPACE_16))
                .flex()
                .justify_center()
                .map(|place| match home {
                    true => place.items_center().bg(veil.opacity(0.98)),
                    false => place.items_end().pb(px(56.)),
                })
                .font_family(adaptive::FAMILY)
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .text_color(rgb(theme.ink))
                .child(card),
        )
    }

    pub(in crate::studio) fn intake_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let visit = self.drop_visit.as_ref()?;
        let page = &visit.page;
        let theme = self.theme();
        let parts = Parts::new(theme, Density::Compact);
        let title = page.title.clone();
        let last = page.buttons.len() - 1;
        let listen = |at: usize, button: Stateful<Div>| {
            button
                .debug_selector(move || format!("intake-choice-{at}"))
                .track_focus(&page.buttons[at].2)
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.intake_pick(at, window, cx);
                }))
        };
        let action = |at: usize, kind: Button| {
            let label = &page.buttons[at].0;
            let button = parts.action(("intake-choice", at), kind, label.clone());
            listen(at, button.child(label.clone()))
        };
        // One of a few: a list to choose from, and not a pile of buttons.
        let row = |at: usize| {
            let label = &page.buttons[at].0;
            let row = parts.row(("intake-choice", at), label.clone(), true);
            listen(
                at,
                row.px_2()
                    .child(div().min_w_0().truncate().child(label.clone())),
            )
        };
        let (wide, body) = match &page.body {
            Body::Reading(names) => (
                WIDE,
                div()
                    .pt_1()
                    .child(loose_ends(names, theme))
                    .into_any_element(),
            ),
            Body::Notice(words) => (
                NARROW,
                div()
                    .whitespace_normal()
                    .text_color(rgb(theme.muted))
                    .child(words.clone())
                    .into_any_element(),
            ),
            Body::Choice(name, error) => (
                NARROW,
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .truncate()
                            .text_color(rgb(theme.muted))
                            .child(name.clone()),
                    )
                    .children(error.clone().map(|words| {
                        div()
                            .flex_none()
                            .text_color(rgb(theme.warning))
                            .child(words)
                    }))
                    .child(
                        div()
                            .id("file-intake-scroll")
                            .overflow_y_scroll()
                            .track_scroll(&page.scroll)
                            .min_h_0()
                            // Room for the focus ring of a row.
                            .mx(px(-10.))
                            .p(px(2.))
                            .flex()
                            .flex_col()
                            .children((0..last).map(row)),
                    )
                    .into_any_element(),
            ),
            Body::Found(found) => (WIDE, self.found(found, page, &listen).into_any_element()),
        };
        let footer = match &page.body {
            Body::Found(_) | Body::Notice(_) => page.order(),
            _ => vec![last],
        };
        let rule = |at: usize| matches!(page.buttons[at].1, Pick::Rule);
        let footer = footer.into_iter().filter(|at| !rule(*at)).map(|at| {
            let kind = match at {
                0 if last > 0 => Button::Primary,
                at if at == last => Button::Quiet,
                _ => Button::Secondary,
            };
            action(at, kind)
        });
        let footer = dialog::footer().children(footer);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(DIALOG_SCRIM))
                .font_family(adaptive::FAMILY)
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    parts
                        .surface("file-intake", Surface::Dialog, title.clone())
                        .role(Role::Dialog)
                        .aria_label(title.clone())
                        .w_full()
                        .max_w(px(wide))
                        .max_h_full()
                        .gap(px(metrics::SPACE_16))
                        .p(px(24.))
                        .capture_key_down(cx.listener(Self::intake_key))
                        .child(parts.dialog_header(title, div()))
                        .child(body)
                        .child(footer),
                )
                .into_any_element(),
        )
    }

    /// The rows of both files, each one tied to its partner or loose.
    fn found(
        &self,
        found: &Found,
        page: &Page,
        listen: &dyn Fn(usize, Stateful<Div>) -> Stateful<Div>,
    ) -> Div {
        let theme = self.theme();
        let parts = Parts::new(theme, Density::Compact);
        let sizes = found
            .weave
            .as_ref()
            .map(|weave| { weave.sizes }.map(|rows| results::row_words(rows, self.locale)));
        let tip = [0, 1].map(|at| format!("{}: {}", found.names[at], found.formats[at]));
        let cloth = found.weave.clone().map(|weave| {
            let (yarn, ground, veil) = (theme.yarn(), theme.workspace, theme.hover);
            let cloth = move |part: f32| {
                let weave = Rc::clone(&weave);
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let shown = Shown {
                            window: None,
                            only: None,
                            chosen: None,
                            yarn,
                            ground,
                            veil,
                            part,
                            whole: false,
                        };
                        weave.paint(bounds, &shown, window);
                    },
                )
                .size_full()
            };
            let found = Animation::new(FOUND).with_easing(gpui::ease_in_out);
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                // The one with the rule is another cloth. It is made anew.
                .with_animation(
                    ("intake-cloth", usize::from(page_ruled(page))),
                    found,
                    move |el, part| el.child(cloth(part)),
                )
        });
        let spoken = [Some(&found.line), found.facts.as_ref(), found.info.as_ref()];
        let spoken = { spoken.into_iter().flatten() }
            .cloned()
            .collect::<Vec<_>>()
            .join(". ");
        div()
            .flex()
            .flex_col()
            .gap(px(metrics::SPACE_16))
            .child(match cloth {
                Some(cloth) => div()
                    .id("intake-weave")
                    .role(Role::Image)
                    .aria_label(spoken)
                    .tooltip(rail::status_tip(theme, &tip.join("\n")))
                    .w_full()
                    .h(px(HEIGHT))
                    .flex()
                    .child(
                        names_of(&found.names, sizes.as_ref().map(|sizes| &sizes[..]), theme)
                            .w(px(NAMES)),
                    )
                    .child(cloth)
                    .into_any_element(),
                None => loose_ends(&found.names, theme).into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(found.line.clone()),
                    )
                    .children(
                        [&found.facts, &found.info]
                            .into_iter()
                            .flatten()
                            .map(|words| {
                                div()
                                    .whitespace_normal()
                                    .text_color(rgb(theme.muted))
                                    .child(words.clone())
                            }),
                    ),
            )
            .children(found.rule.map(|(at, on)| {
                let label = page.buttons[at].0.clone();
                div()
                    .flex()
                    .child(listen(at, parts.check(("intake-choice", at), label, on)))
            }))
    }

    pub(super) fn intake_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = self.drop_visit.as_ref() else {
            return;
        };
        let page = &visit.page;
        let buttons = &page.buttons;
        let order = page.order();
        let last = buttons.len() - 1;
        let current = buttons
            .iter()
            .position(|(_, _, focus)| focus.is_focused(window))
            .unwrap_or(0);
        let place = order.iter().position(|at| *at == current).unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                window.prevent_default();
                self.intake_pick(last, window, cx);
                return;
            }
            "enter" | "space" => {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held {
                    self.intake_pick(current, window, cx);
                }
                return;
            }
            "tab" if event.keystroke.modifiers.shift => place + last,
            "up" => place + last,
            "tab" | "down" => place + 1,
            _ => return,
        };
        let next = order[next % order.len()];
        cx.stop_propagation();
        window.prevent_default();
        window.focus(&buttons[next].2, cx);
        page.scroll.scroll_to_item(next);
        cx.notify();
    }
}

/// The rule that ties more rows is on.
fn page_ruled(page: &Page) -> bool {
    matches!(&page.body, Body::Found(found) if found.rule.is_some_and(|(_, on)| on))
}
