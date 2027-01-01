//! What a step card on the canvas says about its state, in two channels that
//! never borrow from each other. The outline and the ground say what the user
//! does: selected, pointed at, focused. One small mark says what a run did,
//! with its word on hover. A wider halo follows the active step. An unsuccessful
//! ending leaves an inner frame so that selection remains independently visible.
use super::*;
use crate::style::Family;

const RING: f32 = 2.;
/// The line around a chosen card, and how far its soft edge reaches.
const LINE: f32 = 2.;
const SOFT: f32 = 3.;
const MARK: f32 = 16.;

/// What a run says about one step.
#[derive(Clone, Copy)]
pub(super) struct RunMark {
    /// Part of the stable id: a live observation, or the end of the run.
    pub(super) kind: &'static str,
    pub(super) label: &'static str,
    pub(super) glyph: (Icon, u32),
    /// The run ended here, and not well.
    pub(super) ended: bool,
}

impl RunMark {
    /// The same mark on a card and on a row of Steps.
    pub(super) fn view(self, step: &str, scale: f32, theme: Theme) -> Stateful<Div> {
        let selector = format!("r4-run-{}-mark-{step}", self.kind);
        let (icon, tone) = self.glyph;
        // The run waits here for the user, so this one is seen from afar.
        let waits = matches!(icon, Icon::Pause);
        let ink = if waits { theme.workspace } else { tone };
        div()
            .id(selector.clone())
            .debug_selector(move || selector)
            .role(Role::Label)
            .aria_label(self.label)
            .absolute()
            .right(px(metrics::SPACE_8 * scale))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .size(px(MARK * scale))
            .bg(gpui::rgba((tone << 8) | if waits { 0xff } else { 0x18 }))
            .child(icon.glyph(ink).size(px(12. * scale)))
            .child(self.word(step, theme))
    }

    /// The word on hover. A cover lies over the designer during a run and
    /// takes the pointer, so this alone lies above the cover. It has no ground
    /// and answers no press.
    fn word(self, step: &str, theme: Theme) -> impl IntoElement {
        let id = SharedString::from(format!("run-mark-word-{step}"));
        canvas(
            move |bounds, window, cx| {
                let mut target = div()
                    .id(id)
                    .size_full()
                    .tooltip(move |_, cx| {
                        cx.new(|_| rail::RailTip::flow_node(self.label.to_owned(), theme))
                            .into()
                    })
                    .into_any_element();
                target.layout_as_root(bounds.size.into(), window, cx);
                let visible = window.content_mask();
                window.defer_draw(target, bounds.origin, 0, Some(visible));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset(px(-4.))
    }
}

/// The body of a card without its state.
pub(super) fn base(card: Stateful<Div>, zoom: f32, theme: Theme) -> Stateful<Div> {
    card.rounded(px(flowchart_paint::CARD_RADIUS * zoom))
        .shadow(flowchart_paint::card_shadow(zoom))
        .bg(rgb(theme.node))
        .border_color(rgb(theme.border))
}

pub(super) fn state(
    card: Stateful<Div>,
    step: &str,
    selected: bool,
    mark: Option<RunMark>,
    zoom: f32,
    theme: Theme,
) -> Stateful<Div> {
    let detailed = flowchart_paint::show_detail(zoom);
    let running = mark.is_some_and(|m| m.kind == "node" && matches!(m.glyph.0, Icon::Start));
    card.when(selected, |card| card.child(selection(step, zoom, theme)))
        .when(running, |card| {
            let selector = format!("flowchart-running-{step}");
            card.bg(rgb(tinted(theme.node, theme.accent))).child(
                div()
                    .absolute()
                    .debug_selector(move || selector)
                    .inset(px(-3.))
                    .rounded(px(flowchart_paint::CARD_RADIUS * zoom + 3.))
                    .border(px(3.))
                    .border_color(rgb(theme.accent))
                    .child(
                        div()
                            .absolute()
                            .inset(px(-9.))
                            .rounded(px(flowchart_paint::CARD_RADIUS * zoom + 9.))
                            .border(px(6.))
                            .border_color(gpui::rgba((theme.accent << 8) | 0x32)),
                    ),
            )
        })
        .when_some(mark, |card, mark| {
            let card = card.when(matches!(mark.glyph.0, Icon::Pause), |card| {
                let selector = format!("flowchart-next-{step}");
                card.bg(rgb(theme.selection)).child(
                    div()
                        .debug_selector(move || selector)
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(flowchart_paint::CARD_RADIUS * zoom + 1.))
                        .border(px(RING))
                        .border_color(rgb(theme.accent)),
                )
            });
            card.when(mark.ended, |card| {
                card.bg(rgb(tinted(theme.node, mark.glyph.1)))
                    .child(ended(step))
            })
            .child(
                mark.view(step, zoom.clamp(0.75, 1.), theme)
                    // Below the number of the step.
                    .when(detailed, |mark| mark.bottom(px(8. * zoom))),
            )
        })
}

/// In place of the border, so nothing inside the card moves. The keyboard adds
/// its outline right behind this line: the two read as one line that is wider,
/// never as a frame in a frame.
fn selection(step: &str, zoom: f32, theme: Theme) -> Div {
    let selector = format!("flowchart-selection-{step}");
    div()
        .debug_selector(move || selector)
        .absolute()
        .inset(px(-LINE))
        .rounded(px(flowchart_paint::CARD_RADIUS * zoom + 1.))
        .border(px(LINE))
        .border_color(rgb(theme.accent))
        // A shadow would also tint the card, because this line has no ground.
        .child(
            div()
                .absolute()
                .inset(px(-LINE - SOFT))
                .rounded(px(flowchart_paint::CARD_RADIUS * zoom + 1. + SOFT))
                .border(px(SOFT))
                .border_color(gpui::rgba((theme.accent << 8) | 0x2b)),
        )
}

/// A light ground in the colour of the ending. The outline is only for what the
/// user chose, so there is never a frame in a frame.
fn tinted(ground: u32, tone: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |mixed, shift| {
        let channel = |rgb: u32| (rgb >> shift) & 0xff;
        mixed | ((channel(tone) + channel(ground) * 13) / 14) << shift
    })
}

fn ended(step: &str) -> Div {
    let selector = format!("flowchart-ended-{step}");
    div().debug_selector(move || selector).absolute().inset_0()
}

/// The whole text of a card that shortens it, and the word for its mark. The
/// name of a result takes the place of the word on whether the step runs, so
/// here that word comes back when it does not.
pub(super) fn tip(
    title: &str,
    detail: &str,
    named: Option<library::RunSupport>,
    mark: Option<&'static str>,
    locale: Locale,
) -> String {
    let refused = named.filter(|support| !support.runs());
    [title, detail]
        .into_iter()
        .chain(refused.map(|support| locale.label(support.short())))
        .chain(mark)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A condition the way people say it.
pub(super) fn condition_words(
    draft: &Draft,
    condition: &lensweft_editor::IfV2Condition,
    locale: Locale,
) -> String {
    match condition {
        lensweft_editor::IfV2Condition::Literal(value) => locale.label(always(*value)).into(),
        lensweft_editor::IfV2Condition::Variable(id) => {
            let variables = draft.document().variables();
            let Some(variable) = variables.iter().find(|variable| variable.id == *id) else {
                return locale
                    .label(Msg::Source("Choose a condition", "Chọn điều kiện"))
                    .into();
            };
            let name = file_form::variable_label(variable, &file_form::name_counts(variables));
            format!("{name} {}", locale.label(Msg::Source("is true", "là đúng")))
        }
        lensweft_editor::IfV2Condition::Rules(rules) => locale
            .label(match rules.rule_match {
                lensweft_editor::workflow::typed_table::RuleMatch::All => {
                    Msg::Source("All rules are true", "Mọi quy tắc đều đúng")
                }
                lensweft_editor::workflow::typed_table::RuleMatch::Any => {
                    Msg::Source("Any rule is true", "Ít nhất một quy tắc đúng")
                }
            })
            .into(),
    }
}

pub(super) fn always(value: bool) -> Msg {
    if value {
        Msg::Source("Always yes", "Luôn đúng")
    } else {
        Msg::Source("Always no", "Luôn sai")
    }
}

/// What a step does with the table or value chosen in Data, on the edge of its
/// card. The list beside the table says the same to a screen reader.
pub(super) fn data_pill(words: String, family: Family, zoom: f32, theme: Theme) -> Option<Div> {
    let tone = theme.tone(family);
    flowchart_paint::show_detail(zoom).then(|| {
        div()
            .absolute()
            .debug_selector(|| "flowchart-data-pill".into())
            .left(px(10. * zoom))
            .top(px(-9.))
            .max_w(gpui::relative(0.85))
            .h(px(18.))
            .px(px(7.))
            .rounded_full()
            .bg(rgb(tone.ink))
            .text_color(rgb(theme.workspace))
            .text_size(px(metrics::CAPTION))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .truncate()
            .child(words)
    })
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "flowchart_card_test.rs"]
mod tests;
