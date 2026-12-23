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
    let family = adaptive::FAMILY;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="{height}" viewBox="0 0 24 {height}"><text transform="translate(12 4) rotate({rotation})" x="0" y="4" text-anchor="{anchor}" font-family="{family}, sans-serif" font-size="{font}" font-weight="600" fill="#000000">{escaped}</text></svg>"##
    )
}

/// Clear space above and below the word, matching the 4 DIP start in the SVG.
const ENDS: f32 = 8.;
/// Smallest type the strip may fall back to before it drops the word.
const SMALLEST: f32 = 10.;

/// Length of the whole name along the strip in the application font.
fn length(name: &str, font: f32, window: &Window) -> f32 {
    let run = gpui::TextRun {
        len: name.len(),
        font: gpui::Font {
            weight: FontWeight::SEMIBOLD,
            ..gpui::font(adaptive::FAMILY)
        },
        color: rgb(0).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(name.to_owned().into(), px(font), &[run], None);
    (f32::from(line.width) + ENDS).ceil()
}

/// The largest type at which the whole name fits, and the length it needs.
/// `None` leaves the chevron alone: a cut word says less than no word, and the
/// button keeps its full accessible name and tooltip.
fn fit(room: f32, wanted: f32, length: impl Fn(f32) -> f32) -> Option<(f32, f32)> {
    let mut font = wanted;
    while font >= SMALLEST {
        let needed = length(font);
        if needed <= room {
            return Some((font, needed));
        }
        font -= 1.;
    }
    None
}

pub(super) fn vertical_name(
    side: Side,
    name: &'static str,
    theme: Theme,
    text_scale: f32,
) -> impl IntoElement {
    let wanted = metrics::CAPTION * text_scale.clamp(1., 1.5);
    let selector = match side {
        Side::Left => "r4-actions-strip-label",
        Side::Right => "r4-properties-strip-label",
        Side::Bottom => unreachable!("bottom dock has no vertical side strip"),
    };
    // The strip's real height is only known at layout: the run pane below it
    // can take most of a small window.
    gpui::canvas(
        move |bounds, window, cx| {
            let (font, height) = fit(f32::from(bounds.size.height), wanted, |font| {
                length(name, font, window)
            })?;
            let mut label = div()
                .id(selector)
                .debug_selector(move || selector.into())
                .w(px(24.))
                .h(px(height))
                .child(
                    gpui::svg()
                        .data(label_svg(side, name, height, font).as_bytes())
                        .size_full()
                        .text_color(rgb(theme.muted)),
                )
                .into_any_element();
            label.prepaint_as_root(
                bounds.origin,
                size(px(24.), px(height)).map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
            Some(label)
        },
        |_, label, window, cx| {
            if let Some(mut label) = label {
                label.paint(window, cx);
            }
        },
    )
    .flex_1()
    .min_h_0()
    .w(px(24.))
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
        assert!(right.contains(&format!("font-family=\"{}, ", adaptive::FAMILY)));
        assert!(label_svg(Side::Right, "A&B<C>", 116., 12.).contains(">A&amp;B&lt;C&gt;</text>"));
    }

    #[test]
    fn u1_strip_label_is_whole_or_absent() {
        let length = |font: f32| font * 6.;
        assert_eq!(fit(116., 12., length), Some((12., 72.)));
        assert_eq!(fit(68., 12., length), Some((11., 66.)));
        assert_eq!(fit(59., 12., length), None);
        assert_eq!(fit(100., 18., length), Some((16., 96.)));
    }
}
