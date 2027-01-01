//! The name of the chosen step in the panel that shows it.
//! Exact ids, versions and effects are in Action support details.
use super::*;

pub(super) struct Header<'a> {
    pub entry: &'static Entry,
    pub tile: Option<Div>,
    pub compact: bool,
    /// The place of the step under its name, and not before it.
    pub step_below: bool,
    pub step: Option<usize>,
    pub authored: Option<&'a str>,
    pub locale: Locale,
    pub theme: Theme,
    pub surface: &'static str,
    pub identity: ElementId,
    pub show_tip: bool,
}

impl Header<'_> {
    pub(super) fn render(self) -> Stateful<Div> {
        let Self {
            entry,
            authored,
            step,
            step_below,
            compact,
            tile,
            locale,
            theme,
            surface,
            identity,
            show_tip,
        } = self;
        let catalog = locale.label(entry.title);
        let title = authored
            .filter(|label| !label.trim().is_empty())
            .unwrap_or(catalog);
        let position = step.map(|row| locale.format(Pattern::StepPosition { row }));
        let mut description = catalog.to_owned();
        if let Some(step) = &position {
            description.push_str(&format!(" · {step}"));
        }
        let tip = format!("{title} · {description}");
        // The name alone is the heading. The card has the number of the step,
        // so below it stands only what a name of one's own hides.
        let below = (title != catalog).then(|| catalog.to_owned());
        let position = position.filter(|_| !step_below);
        let tone = theme.tone(library::icons::family(entry.id));
        div()
            .id(identity)
            .debug_selector(move || format!("{surface}-action-header"))
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(title.to_owned())
            .aria_description(description)
            .when(show_tip, |head| {
                head.tooltip(super::super::commands::tip(theme, &tip))
            })
            .flex()
            .items_start()
            .gap_2()
            .min_w_0()
            .flex_none()
            .child(
                tile.unwrap_or_else(|| {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .size(px(if compact { 20. } else { 28. }))
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .bg(rgb(tone.fill))
                        .child(library::library_icon(entry).glyph(tone.ink))
                })
                .debug_selector(move || format!("{surface}-action-icon")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    // The first line stands in the middle of the icon.
                    .pt(px(if compact { 1. } else { 4. }))
                    .when(!step_below, |names| names.gap_1())
                    .child(
                        div()
                            .debug_selector(move || format!("{surface}-action-title"))
                            .text_size(px(if compact {
                                metrics::BODY
                            } else {
                                metrics::TITLE
                            }))
                            .line_height(px(if compact { 18. } else { 20. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(position.map_or_else(
                                || title.to_owned(),
                                |step| format!("{step} · {title}"),
                            )),
                    )
                    .when_some(below, |names, below| {
                        names.child(
                            div()
                                .debug_selector(move || format!("{surface}-catalog-title"))
                                .text_color(rgb(theme.muted))
                                .text_size(px(metrics::CAPTION))
                                .truncate()
                                .child(below),
                        )
                    }),
            )
    }
}
