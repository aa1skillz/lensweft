//! Read-only action identity shared by the committed Inspector and the staged form.
//! Catalog effect class is descriptive, never a capability grant or run decision.
use super::*;
use herogpui_components::{Chip, ChipLabel, ChipVariant, Size};
use lensweft_catalog::{Effect, Kind};

fn effect_label(entry: &Entry, locale: Locale) -> Option<&'static str> {
    let descriptor = lensweft_catalog::resolve(entry.id, Some(entry.version)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    Some(locale.label(match action.effect {
        Effect::Pure => Msg::Source("Pure", "Thuần túy"),
        Effect::Read => Msg::Source("Read", "Đọc"),
        Effect::Conditional => Msg::Source("Conditional", "Có điều kiện"),
        Effect::Mutation => Msg::Source("Mutation", "Thay đổi"),
        Effect::Destructive => Msg::Source("Destructive", "Phá hủy"),
        Effect::Arbitrary => Msg::Source("Arbitrary", "Tùy ý"),
    }))
}

pub(super) struct Header<'a> {
    pub entry: &'static Entry,
    pub compact: bool,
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
            compact,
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
        let effect = effect_label(entry, locale);
        let identity_copy = format!("{}@{}", entry.id, entry.version);
        let effect_copy = effect.map(|effect| {
            format!(
                "{}: {effect}",
                locale.label(Msg::Source("Catalog effect", "Hiệu ứng Catalog"))
            )
        });
        let mut description = format!("{catalog} · {identity_copy}");
        if let Some(step) = &position {
            description.push_str(&format!(" · {step}"));
        }
        if let Some(copy) = &effect_copy {
            description.push_str(" · ");
            description.push_str(copy);
        }
        description.push_str(". ");
        description.push_str(locale.label(Msg::Source(
            "Catalog classification only, not permission to run.",
            "Chỉ là phân loại Catalog, không phải quyền chạy.",
        )));
        let tip = format!("{title} · {description}");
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
                div()
                    .debug_selector(move || format!("{surface}-action-icon"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size(px(if compact { 20. } else { 28. }))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(theme.selection))
                    .child(library::library_icon(entry).glyph(theme.accent)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(move || format!("{surface}-action-title"))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(position.map_or_else(
                                || title.to_owned(),
                                |step| format!("{step} · {title}"),
                            )),
                    )
                    .when(title != catalog, |names| {
                        names.child(
                            div()
                                .debug_selector(move || format!("{surface}-catalog-title"))
                                .text_color(rgb(theme.muted))
                                .text_size(px(metrics::CAPTION))
                                .truncate()
                                .child(catalog),
                        )
                    }),
            )
            .when_some(effect, |head, short_effect| {
                head.child(
                    div()
                        .debug_selector(move || format!("{surface}-action-effect"))
                        .flex_none()
                        .max_w(px(112.))
                        .min_w_0()
                        .child(
                            Chip::new()
                                .size(Size::Sm)
                                .variant(ChipVariant::Soft)
                                .sx(|chip| chip.max_w(px(112.)).min_w_0())
                                .child(
                                    ChipLabel::new()
                                        .sx(|label| label.min_w_0().truncate())
                                        .child(short_effect),
                                ),
                        ),
                )
            })
    }
}
