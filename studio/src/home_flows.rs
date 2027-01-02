//! Home as the canvas seen from far away: the workflows that ran last with their
//! steps, and beside them the ways to begin.
#[path = "home_shelf.rs"]
mod shelf;
use super::known::{FIND, FORGET, Known};
use super::sample::Sample;
use super::sketch::{NAMES, Scale, Sketch, Went, picture};
use super::*;
use crate::style::Family;
use commands::tip;
use gpui::{Hsla, PathBuilder, canvas};
use palette::Command as Cmd;
use ui::parts::{Button, Density, Parts};
use view::{HEADING, NEW, OPEN};

/// What people begin with. There is room for a sixth.
pub(super) const FIRSTS: [(Msg, &str, u32); 5] = [
    (
        Msg::Source("Read an Excel file", "Đọc tệp Excel"),
        "excel.read_file",
        1,
    ),
    (
        Msg::Source("Get data from a web service", "Lấy dữ liệu từ dịch vụ web"),
        "http.request",
        2,
    ),
    (
        Msg::Source("Run a Python step", "Chạy bước Python"),
        "script.python",
        2,
    ),
    (
        Msg::Source("Compare two files", "So sánh hai tệp"),
        COMPARE,
        0,
    ),
    (
        Msg::Source("Repeat for each row", "Lặp lại theo từng hàng"),
        crate::catalog::LOOP_ID,
        0,
    ),
];
pub(super) const COMPARE: &str = "data.join";
const RUN: Msg = Msg::Source("Run", "Chạy");
const AGAIN: Msg = Msg::Source("Run again", "Chạy lại");
const TRY: Msg = Msg::Source("Try it with sample data", "Thử với dữ liệu mẫu");
const MORE: Msg = Msg::Source("Templates", "Mẫu có sẵn");

const PILL: f32 = 142.;
const SPREAD: f32 = 60.;
const FAN: f32 = PILL + SPREAD + 260.;
const FIRST: f32 = 44.;
/// From here on the ways to begin stand beside the workflows.
const BESIDE: f32 = 1180.;
/// Under this height everything stands closer.
const LOW: f32 = 800.;

fn icon_of(id: &str, version: u32) -> (Icon, Family) {
    match id {
        crate::catalog::LOOP_ID => (library::library_icon(&crate::catalog::LOOP), Family::Logic),
        COMPARE => (library::icons::compare_tables(), Family::Table),
        _ => (
            crate::catalog::registered_entry(id, version)
                .map_or(Icon::Actions, library::library_icon),
            library::icons::family(id),
        ),
    }
}

pub(super) fn dotted(theme: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            flowchart_paint::paint_dots(bounds, [12., 12.], 1., theme, window);
        },
    )
    .absolute()
    .size_full()
}

/// Where everything stands in this window.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) page: f32,
    /// The workflows, without the ways to begin.
    left: f32,
    beside: bool,
    pub(super) columns: usize,
    cell: f32,
    low: bool,
    gap: f32,
    line: f32,
    caption: f32,
    room: f32,
}

impl Frame {
    pub(super) fn new(window: &Window, shell: &Shell) -> Self {
        let size = window.viewport_size();
        let (wide, high) = (f32::from(size.width), f32::from(size.height));
        let edge = match wide {
            1600.0.. => 72.,
            BESIDE.. => 40.,
            _ => 20.,
        };
        let page = (wide - edge * 2.).min(1560.);
        let beside = wide >= BESIDE;
        let left = if beside { page - FAN - 48. } else { page };
        let columns = match left {
            960.0.. => 3,
            560.0.. => 2,
            _ => 1,
        };
        let low = high < LOW;
        let gap = if low { 14. } else { 20. };
        let cell = ((left - gap * (columns - 1) as f32) / columns as f32).floor();
        Self {
            page,
            left,
            beside,
            columns,
            cell,
            low,
            gap,
            line: shell.line,
            caption: shell.caption,
            room: high - shell.layout.chrome.tabs as f32,
        }
    }

    fn scale(self, scale: Scale) -> Scale {
        if self.low { scale.low() } else { scale }
    }

    pub(super) fn top(self) -> f32 {
        if self.low { 20. } else { 28. }
    }

    pub(super) fn gap(self) -> f32 {
        self.gap
    }

    fn lead_pad(self) -> f32 {
        if self.low { 14. } else { 24. }
    }

    fn small(self) -> f32 {
        let around = if self.low { 26. } else { 40. };
        self.line * 2. + around + self.scale(Scale::SMALL).height()
    }

    /// How many workflows are shown: as many as fit, and never fewer than six.
    fn fits(self, lines: f32) -> usize {
        let lead = metrics::HEADING_LINE
            + self.line * lines
            + self.lead_pad() * 2.
            + self.lead_gap()
            + self.scale(Scale::LARGE).height();
        let left = self.room - self.top() - lead - 16.;
        let rows = (left / (self.small() + self.gap)).floor().max(0.) as usize;
        (1 + rows * self.columns).max(6)
    }

    fn lead_gap(self) -> f32 {
        if self.low { 10. } else { 20. }
    }
}

impl Studio {
    /// Everything on Home while nothing is looked for.
    pub(super) fn home_day(
        &self,
        home: &Home,
        frame: Frame,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let calm = home.troubles.as_ref().is_none_or(Vec::is_empty);
        let lines = if calm { 1. } else { 2. };
        home.shown.set(frame.fits(lines));
        let known = self.known(home, self.home_rows(""));
        let tab = home.tab_at(known.iter().map(|known| &known.row));
        if known.is_empty() {
            return self.first_day(home, frame, theme, cx);
        }
        let failed = known[0].failed();
        let several = self.several(&known);
        let flows = div()
            .id("home-recent")
            .debug_selector(|| "home-recent".into())
            .role(Role::List)
            .aria_label(self.locale.label(Msg::Source("Recent", "Gần đây")))
            .w(px(frame.left))
            .flex()
            .flex_col()
            .gap(px(frame.gap))
            .when_some(several, |all, words| {
                all.child(
                    div()
                        .id("home-several")
                        .debug_selector(|| "home-several".into())
                        .self_start()
                        .bg(rgb(theme.ground))
                        .role(Role::Status)
                        .aria_label(words.clone())
                        .mb(px(-frame.gap * 0.4))
                        .text_color(rgb(theme.muted))
                        .child(words),
                )
            })
            .child(self.lead(home, &known[0], tab, frame, theme, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(frame.gap))
                    .w(px(frame.left))
                    .children(known.iter().enumerate().skip(1).map(|(at, known)| {
                        self.flow_card(home, (at, tab), known, frame, theme, window, cx)
                    })),
            );
        if frame.beside {
            return div()
                .flex()
                .gap(px(48.))
                .child(flows)
                .child(self.fan(home, failed, PILL, FAN, theme, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(frame.gap))
            .child(self.begin_row(home, failed, theme, cx))
            .child(flows)
            .child(
                div().pt(px(8.)).flex().flex_wrap().gap(px(10.)).children(
                    (0..FIRSTS.len()).map(|at| self.first(home, at, theme, cx).w(px(260.))),
                ),
            )
            .child(self.templates_link(home, theme, cx))
    }

    pub(super) fn new_button(
        &self,
        quiet: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let new = locale.label(NEW);
        if quiet {
            ui::dialog::secondary(theme, button(theme, "home-new")).bg(rgb(theme.workspace))
        } else {
            ui::dialog::primary(theme, button_base(theme, "home-new"))
        }
        .debug_selector(|| "home-new".into())
        .h(px(40.))
        .justify_center()
        .gap(px(6.))
        .aria_label(new)
        .aria_keyshortcuts("Control+N")
        .tooltip(tip(theme, &format!("{new} Ctrl+N")))
        .child(Icon::Plus.glyph(if quiet { theme.ink } else { theme.accent_on }))
        .child(new)
        .on_click(cx.listener(|this, _, w, c| this.start_example(Example::Blank, w, c)))
    }

    fn open_button(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let open = locale.label(OPEN);
        Parts::new(theme, Density::Compact)
            .action("home-open", Button::Quiet, open)
            .debug_selector(|| "home-open".into())
            .bg(rgb(theme.ground))
            .h(px(36.))
            .justify_center()
            .aria_keyshortcuts("Control+O")
            .tooltip(tip(theme, &format!("{} Ctrl+O", Cmd::Open.label(locale))))
            .child(open)
            .on_click(cx.listener(|this, _, w, c| this.open_file_from_home(w, c)))
    }

    fn templates_link(&self, home: &Home, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let words = self.locale.label(MORE);
        Parts::new(theme, Density::Compact)
            .action("home-templates", Button::Quiet, words)
            .debug_selector(|| "home-templates".into())
            .bg(rgb(theme.ground))
            .track_focus(
                &home.places[Place::Templates as usize]
                    .clone()
                    .tab_stop(true),
            )
            .flex_none()
            .gap(px(8.))
            .text_color(rgb(theme.muted))
            .child(Icon::Templates.glyph(theme.muted))
            .child(words)
            .on_click(cx.listener(|this, _, w, c| this.choose_place(Place::Templates, w, c)))
    }

    /// In a narrow window: the two ways in stand in one line.
    fn begin_row(&self, _: &Home, quiet: bool, theme: Theme, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .gap(px(8.))
            .child(self.new_button(quiet, theme, cx).w(px(PILL)))
            .child(self.open_button(theme, cx).h(px(40.)))
    }

    /// One thing to begin with. It opens a new workflow at that step.
    pub(super) fn first(
        &self,
        home: &Home,
        at: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (text, id, version) = FIRSTS[at];
        let (icon, family) = icon_of(id, version);
        let tone = theme.tone(family);
        let text = self.locale.label(text);
        let named: &'static str = match id {
            COMPARE => "home-compare-files",
            _ => [
                "home-first-0",
                "home-first-1",
                "home-first-2",
                "home-first-3",
                "home-first-4",
            ][at],
        };
        button_base(theme, named)
            .debug_selector(move || named.into())
            .when(id == COMPARE, |way| {
                way.aria_keyshortcuts("Control+Shift+O")
            })
            .relative()
            .child(Self::placed(&home.ways, at))
            .track_focus(&home.firsts[at].clone().tab_stop(home.at_first == at))
            .aria_label(text)
            .h(px(FIRST))
            .px(px(8.))
            .gap(px(11.))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.node))
            .shadow(theme.floats())
            .hover(move |card| card.bg(rgb(theme.hover)))
            .child(
                library::tile_ground()
                    .bg(rgb(tone.fill))
                    .child(icon.glyph(tone.ink)),
            )
            .child(div().min_w_0().truncate().child(text))
            .on_click(cx.listener(move |this, _, w, c| this.begin_with(at, w, c)))
    }

    /// A new workflow, with the form of its first step.
    fn begin_with(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (_, id, version) = FIRSTS[at];
        if id == COMPARE {
            return self.choose_comparison(window, cx);
        }
        if self.blocked(cx) {
            return;
        }
        let entry = match id {
            crate::catalog::LOOP_ID => Some(&crate::catalog::LOOP),
            _ => crate::catalog::registered_entry(id, version),
        };
        let (Some(entry), Ok(blank)) = (entry, Example::Blank.draft()) else {
            return;
        };
        let document = Document::Editable(Box::new(Draft::from_template(blank)));
        self.before_replacing(window, cx, move |studio, window, cx| {
            studio.replace_document(document, "", window, cx);
            if let Some(draft) = studio.document.editable() {
                let target = draft.target_after_selection();
                studio.stage_entry(entry, target, window, cx);
            }
        });
    }

    /// The start of a canvas, with a line to every first step.
    fn fan(
        &self,
        home: &Home,
        quiet: bool,
        pill: f32,
        wide: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        const STEP: f32 = 58.;
        let count = FIRSTS.len();
        let high = STEP * (count - 1) as f32 + FIRST;
        let families = FIRSTS.map(|(_, id, version)| icon_of(id, version).1);
        let lines = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                for (at, family) in families.into_iter().enumerate() {
                    let from = bounds.origin + point(px(pill), px(high / 2.));
                    let y = STEP * at as f32 + FIRST / 2.;
                    let to = bounds.origin + point(px(pill + SPREAD), px(y));
                    let bend = px(SPREAD * 0.55);
                    let mut path = PathBuilder::stroke(px(2.));
                    path.move_to(from);
                    path.cubic_bezier_to(to, from + point(bend, px(0.)), to - point(bend, px(0.)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, Hsla::from(rgb(theme.wire(family))));
                    }
                }
            },
        );
        div()
            .relative()
            .flex_none()
            .w(px(wide))
            .h(px(high + 48.))
            .child(lines.absolute().size_full())
            .child(
                self.new_button(quiet, theme, cx)
                    .absolute()
                    .left_0()
                    .top(px(high / 2. - 20.))
                    .w(px(pill)),
            )
            .child(
                self.open_button(theme, cx)
                    .absolute()
                    .left_0()
                    .top(px(high / 2. + 26.))
                    .w(px(pill)),
            )
            .children((0..count).map(|at| {
                div()
                    .absolute()
                    .left(px(pill + SPREAD))
                    .top(px(STEP * at as f32))
                    .child(self.first(home, at, theme, cx).w(px(wide - pill - SPREAD)))
            }))
            .child(
                div()
                    .absolute()
                    .left(px(pill + SPREAD - 2.))
                    .top(px(high + 12.))
                    .child(self.templates_link(home, theme, cx)),
            )
    }

    /// Where a card is, and which one is that of the open workflow.
    fn card_at(home: &Home, at: usize, row: &Row) -> Div {
        let open = (*row == Row::Open).then(|| home.open_card.clone());
        let mark = open.map(|open| {
            canvas(move |bounds, _, _| open.set(Some(bounds)), |_, (), _, _| {})
                .absolute()
                .size_full()
        });
        div()
            .absolute()
            .inset_0()
            .child(Self::placed(&home.cards, at))
            .children(mark)
    }

    /// Where this is, for the arrows and for the way into the canvas.
    fn placed(spots: &Spots, at: usize) -> impl IntoElement + use<> {
        let cards = spots.clone();
        canvas(
            move |bounds, _, _| {
                let mut cards = cards.borrow_mut();
                if cards.len() <= at {
                    cards.resize(at + 1, None);
                }
                cards[at] = Some(bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The steps of a card. The way into the canvas begins with them.
    fn drawn(home: &Home, at: usize, known: &Known, scale: Scale, room: f32, theme: Theme) -> Div {
        let pictures = home.pictures.clone();
        let (sketch, went) = (known.sketch.clone(), known.went());
        let note = canvas(
            move |place, _, _| {
                let steps = zoom::Steps {
                    sketch,
                    went,
                    scale,
                    room,
                    place,
                };
                pictures.borrow_mut().insert(at, steps);
            },
            |_, (), _, _| {},
        );
        picture(&known.sketch, known.went(), scale, room, theme).child(note.absolute().inset_0())
    }

    /// The whole card opens the workflow; its own buttons lie over that.
    #[allow(clippy::too_many_arguments)]
    fn opens(
        &self,
        home: &Home,
        (at, tab): (usize, usize),
        known: &Known,
        path: Option<&Path>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let row = known.row.clone();
        button_base(theme, ("home-row-open", at))
            .debug_selector(move || format!("home-row-open-{at}"))
            .track_focus(&home.stop(&row, cx).row.clone().tab_stop(tab == at))
            .absolute()
            .inset_0()
            .h_auto()
            .rounded(px(metrics::CARD_RADIUS))
            .aria_label(known.sentence(self.locale))
            .aria_keyshortcuts("Control+Enter")
            .when_some(path, |row, path| {
                row.tooltip(tip(theme, &path.display().to_string()))
            })
            .on_click(cx.listener(move |this, _, w, c| {
                this.choose_row(row.clone(), Act::Look, w, c);
            }))
    }

    fn act_on(
        &self,
        (id, at): (&'static str, usize),
        kind: Button,
        text: &str,
        known: &Known,
        focus: &FocusHandle,
        theme: Theme,
    ) -> Stateful<Div> {
        Parts::new(theme, Density::Compact)
            .action((id, at), kind, format!("{text} {}", known.name))
            .debug_selector(move || format!("{id}-{at}"))
            .track_focus(&focus.clone().tab_stop(true))
            .flex_none()
            .child(text.to_owned())
    }

    /// The first card: what waits for its person, else what was open last.
    fn lead(
        &self,
        home: &Home,
        known: &Known,
        tab: usize,
        frame: Frame,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let stop = home.stop(&known.row, cx);
        let failed = known.failed();
        let path = self.path_of(&known.row);
        let (open, run) = (known.row.clone(), known.row.clone());
        let look = known.stopped().filter(|_| failed);
        let look = look.and_then(|(at, step)| Some((at, step?)));
        let (seen, before) = (known.seen.clone(), known.seen.clone());
        let pad = frame.lead_pad();
        let empty = known.read && known.sketch.steps == 0;
        div()
            .id(known.id())
            .debug_selector(|| "home-row-0".into())
            .role(Role::ListItem)
            .relative()
            .p(px(pad))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.workspace))
            .shadow(theme.floats())
            .flex()
            .flex_col()
            .gap(px(frame.lead_gap()))
            .hover(move |card| card.bg(rgb(theme.panel)))
            .child(Self::card_at(home, 0, &known.row))
            .child(self.opens(home, (0, tab), known, path.as_deref(), theme, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(metrics::HEADING))
                                            .line_height(px(metrics::HEADING_LINE))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(known.name.clone()),
                                    )
                                    .children(known.folder.clone().map(|folder| {
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(rgb(theme.muted))
                                            .child(folder)
                                    })),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "home-row-told-0".into())
                                    .min_h(px(frame.line))
                                    .truncate()
                                    .text_color(rgb(if failed {
                                        theme.danger
                                    } else {
                                        theme.muted
                                    }))
                                    .child(known.line.clone()),
                            )
                            .children(known.why(locale).map(|why| {
                                div()
                                    .debug_selector(|| "home-why".into())
                                    .text_color(rgb(theme.muted))
                                    .child(why)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_2()
                            .when(known.can_run() && !empty, |acts| {
                                let words = locale.label(if failed { AGAIN } else { RUN });
                                acts.child(
                                    self.act_on(
                                        ("home-row-run", 0),
                                        Button::Secondary,
                                        words,
                                        known,
                                        &stop.act,
                                        theme,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, w, c| {
                                            c.stop_propagation();
                                            let act = Act::Run(seen.clone());
                                            this.choose_row(run.clone(), act, w, c);
                                        },
                                    )),
                                )
                            })
                            .when_some(look, |acts, (at, step)| {
                                let words = match locale {
                                    Locale::En => format!("Open step {at}"),
                                    Locale::Vi => format!("Mở bước {at}"),
                                };
                                acts.child(
                                    self.act_on(
                                        ("home-row-step", 0),
                                        Button::Primary,
                                        &words,
                                        known,
                                        &stop.other,
                                        theme,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, w, c| {
                                            c.stop_propagation();
                                            let act = Act::Step(before.clone(), step.clone());
                                            this.choose_row(open.clone(), act, w, c);
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .children(self.ways_out(home, 0, known, theme, cx))
            .when(!known.lost() && !empty, |card| {
                let scale = frame.scale(Scale::LARGE);
                card.child(Self::drawn(
                    home,
                    0,
                    known,
                    scale,
                    frame.left - pad * 2.,
                    theme,
                ))
            })
    }

    /// For a file that moved or does not open: look for it, or let it go.
    fn ways_out(
        &self,
        home: &Home,
        at: usize,
        known: &Known,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let Row::File(path) = &known.row else {
            return None;
        };
        if !known.lost() {
            return None;
        }
        let stop = home.stop(&known.row, cx);
        let (find, forget) = (path.clone(), path.clone());
        let locale = self.locale;
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .when(known.state == State::Missing, |ways| {
                    let words = locale.label(FIND);
                    ways.child(
                        self.act_on(
                            ("home-row-find", at),
                            Button::Secondary,
                            words,
                            known,
                            &stop.act,
                            theme,
                        )
                        .on_click(cx.listener(move |this, _, w, c| {
                            c.stop_propagation();
                            this.choose_from_home(Some(find.clone()), w, c);
                        })),
                    )
                })
                .child(
                    // Alone it begins where the name does.
                    self.act_on(
                        ("home-row-forget", at),
                        Button::Quiet,
                        locale.label(FORGET),
                        known,
                        &stop.other,
                        theme,
                    )
                    .when(known.state != State::Missing, |act| act.ml(px(-10.)))
                    .on_click(cx.listener(move |this, _, w, c| {
                        c.stop_propagation();
                        this.forget_from_home(forget.clone(), w, c);
                    })),
                ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn flow_card(
        &self,
        home: &Home,
        (at, tab): (usize, usize),
        known: &Known,
        frame: Frame,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let stop = home.stop(&known.row, cx);
        let seen = known.seen.clone();
        let lively = home.hovered == Some(at) || stop.holds(window);
        let run = known.row.clone();
        let path = self.path_of(&known.row);
        // The button lies over the end of both lines.
        let beside = if lively && known.can_run() { 62. } else { 0. };
        let (top, side) = if frame.low { (10., 16.) } else { (14., 18.) };
        let ways = self.ways_out(home, at, known, theme, cx);
        let wrapped = ways.is_some();
        div()
            .id(known.id())
            .debug_selector(move || format!("home-row-{at}"))
            .role(Role::ListItem)
            .relative()
            .w(px(frame.cell))
            .map(|card| {
                let high = px(frame.small());
                if wrapped {
                    card.min_h(high)
                } else {
                    card.h(high)
                }
            })
            .px(px(side))
            .pt(px(top))
            .pb(px(top))
            .flex()
            .flex_col()
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.workspace))
            .shadow(theme.floats())
            .hover(move |card| card.bg(rgb(theme.panel)))
            .on_hover(cx.listener(move |this, over: &bool, _, c| {
                if let Some(home) = &mut this.home {
                    if *over {
                        home.hovered = Some(at);
                    } else if home.hovered == Some(at) {
                        home.hovered = None;
                    }
                    c.notify();
                }
            }))
            .child(Self::card_at(home, at, &known.row))
            .child(self.opens(home, (at, tab), known, path.as_deref(), theme, cx))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .pr(px(beside))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(known.lost(), |name| name.text_color(rgb(theme.muted)))
                            .child(known.name.clone()),
                    )
                    .children(known.folder.clone().map(|folder| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(frame.caption))
                            .text_color(rgb(theme.muted))
                            .child(folder)
                    })),
            )
            .child(
                div()
                    .debug_selector(move || format!("home-row-told-{at}"))
                    .min_h(px(frame.line))
                    .text_size(px(frame.caption))
                    .text_color(rgb(if known.failed() {
                        theme.danger
                    } else {
                        theme.muted
                    }))
                    .pr(px(beside))
                    .truncate()
                    .child(known.line.clone()),
            )
            .child(div().flex_1())
            .map(|card| match ways {
                Some(ways) => card.child(ways.pt(px(8.))),
                None => {
                    let scale = frame.scale(Scale::SMALL);
                    card.child(Self::drawn(
                        home,
                        at,
                        known,
                        scale,
                        frame.cell - side * 2.,
                        theme,
                    ))
                }
            })
            .when(lively && known.can_run(), |card| {
                card.child(
                    self.act_on(
                        ("home-row-run", at),
                        Button::Secondary,
                        self.locale.label(RUN),
                        known,
                        &stop.act,
                        theme,
                    )
                    .absolute()
                    .top(px(top))
                    .right(px(side - 4.))
                    .bg(rgb(theme.workspace))
                    .on_click(cx.listener(move |this, _, w, c| {
                        c.stop_propagation();
                        this.choose_row(run.clone(), Act::Run(seen.clone()), w, c);
                    })),
                )
            })
    }

    fn path_of(&self, row: &Row) -> Option<PathBuf> {
        match row {
            Row::Open => self.document.path().map(Path::to_path_buf),
            Row::File(path) => Some(path.clone()),
        }
    }

    // The first day.

    /// What the sample gives, as its run gives it.
    fn gives(&self, theme: Theme) -> Div {
        let sample = Sample::of(self.locale);
        let line = |(at, [shop, orders]): (usize, [&'static str; 2])| {
            div()
                .flex()
                .justify_between()
                .h(px(30.))
                .items_center()
                .px(px(14.))
                .when(at == 0, |line| line.font_weight(FontWeight::SEMIBOLD))
                .when(at > 0, |line| {
                    line.border_t_1().border_color(rgb(theme.border))
                })
                .child(shop)
                .child(orders)
        };
        div()
            .debug_selector(|| "home-sample-gives".into())
            .flex_none()
            .w(px(196.))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(theme.workspace))
            .shadow(theme.floats())
            .children(sample.gives.into_iter().enumerate().map(line))
    }

    /// The sample from its start to what it gives. The button is the start.
    fn sample_line(&self, home: &Home, whole: bool, theme: Theme, cx: &Context<Self>) -> Div {
        const HIGH: f32 = 122.;
        let text = self.locale.label(TRY);
        let scale = Scale {
            dot: false,
            on: true,
            high: 44.,
            ..Scale::LARGE
        };
        let press = ui::dialog::primary(theme, button_base(theme, "home-try"))
            .debug_selector(|| "home-try".into())
            .w(px(206.))
            .h(px(44.))
            .flex_none()
            .justify_center()
            .gap(px(8.))
            .aria_label(text)
            .child(Icon::Start.glyph(theme.accent_on))
            .child(text)
            .on_click(cx.listener(|this, _, w, c| this.try_sample(w, c)));
        if !whole {
            return div()
                .flex()
                .flex_wrap()
                .gap(px(20.))
                .items_center()
                .child(press)
                .child(self.gives(theme));
        }
        let above = px(HIGH / 2. - 22.);
        let empty = Sketch::default();
        let steps = home.sample.as_ref().unwrap_or(&empty);
        div()
            .flex()
            .flex_none()
            .h(px(HIGH.max(22. + 44. + NAMES)))
            .child(press.mt(above))
            .child(
                div()
                    .pt(above)
                    .child(picture(steps, Went::Unknown, scale, 640., theme)),
            )
            .child(self.gives(theme))
    }

    fn first_day(&self, home: &Home, frame: Frame, theme: Theme, cx: &Context<Self>) -> Div {
        let whole = frame.page >= 800.;
        div()
            .flex()
            .flex_col()
            .gap(px(if frame.low { 28. } else { 44. }))
            .map(|all| {
                if whole {
                    all.items_start().mx_auto()
                } else {
                    all
                }
            })
            .child(
                div()
                    .id("home-heading")
                    .debug_selector(|| "home-heading".into())
                    .role(Role::Heading)
                    .aria_label(self.locale.label(HEADING))
                    .text_size(px(metrics::PAGE))
                    .line_height(px(metrics::PAGE_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(theme.ground))
                    .child(self.locale.label(HEADING)),
            )
            .child(self.sample_line(home, whole, theme, cx))
            .map(|all| {
                if whole {
                    all.child(self.fan(home, true, 206., 206. + SPREAD + 280., theme, cx))
                } else {
                    all.child(self.begin_row(home, true, theme, cx))
                        .child(div().flex().flex_wrap().gap(px(10.)).children(
                            (0..FIRSTS.len()).map(|at| self.first(home, at, theme, cx).w(px(260.))),
                        ))
                        .child(self.templates_link(home, theme, cx))
                }
            })
    }
}
