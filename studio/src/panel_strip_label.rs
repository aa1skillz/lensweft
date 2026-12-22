//! R4 named 32-DIP strip label. The pinned GPUI text element cannot rotate
//! text; its native SVG renderer supports Unicode text shaping and font
//! fallback. Render a complete localized word sequence, not stacked glyphs.
//! The existing containing button owns full accessibility name and focus.
use super::*;

fn label_svg(side: Side, name: &str, height: f32, font: f32) -> String {
    // The string comes from Studio localization. Still keep all XML
    // metacharacters as text (no dynamic markup or external SVG asset).
    let escaped = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let (rotation, anchor) = if side == Side::Left {
        (-90, "end")
    } else {
        (90, "start")
    };
    // R4 left reads bottom-to-top, right top-to-bottom. Both begin near
    // the top chevron with no character-by-character spelling.
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="{height}" viewBox="0 0 24 {height}"><text transform="translate(12 4) rotate({rotation})" x="0" y="4" text-anchor="{anchor}" font-family="system-ui, sans-serif" font-size="{font}" font-weight="600" fill="#000000">{escaped}</text></svg>"##
    )
}

pub(super) fn vertical_name(
    side: Side,
    name: &str,
    theme: Theme,
    text_scale: f32,
) -> impl IntoElement {
    let scale = text_scale.clamp(1., 1.5);
    let height = 116. * scale;
    let data = label_svg(side, name, height, metrics::CAPTION * scale);
    let selector = match side {
        Side::Left => "r4-actions-strip-label",
        Side::Right => "r4-properties-strip-label",
        Side::Bottom => unreachable!("bottom dock has no vertical side strip"),
    };
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .flex_none()
        .w(px(24.))
        .h(px(height))
        .child(
            gpui::svg()
                .data(data.as_bytes())
                .size_full()
                .text_color(rgb(theme.muted)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r4_strip_label_keeps_full_localized_words_and_opposite_reading_directions() {
        let left = label_svg(Side::Left, "Hành động", 116., 12.);
        assert!(left.contains("rotate(-90)"));
        assert!(left.contains("text-anchor=\"end\""));
        assert!(left.contains(">Hành động</text>"));
        let right = label_svg(Side::Right, "Thuộc tính", 116., 12.);
        assert!(right.contains("rotate(90)"));
        assert!(right.contains("text-anchor=\"start\""));
        assert!(right.contains(">Thuộc tính</text>"));
        assert!(label_svg(Side::Right, "A&B<C>", 116., 12.).contains(">A&amp;B&lt;C&gt;</text>"));
    }
}
