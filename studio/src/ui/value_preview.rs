//! R4 visual-only preview of already-authorized Text. Never grants data access,
//! changes source bytes, or serves as a clipboard/serialization format.
use std::fmt::Write as _;

pub struct Preview {
    pub visible: String,
    pub spoken: String,
    pub truncated: bool,
    pub bytes: usize,
}

pub(crate) fn unsafe_format(character: char) -> bool {
    character.is_control()
        || matches!(character,
            '\u{061c}' | '\u{200e}' | '\u{200f}' |
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
        )
}

/// Bound by original Unicode scalar count before expanding escape chips.
/// Only actual leading/trailing ASCII spaces are drawn as middle dots.
pub fn preview_text(value: &str, max_chars: usize) -> Preview {
    let leading = value.len() - value.trim_start_matches(' ').len();
    let trailing_start = value.trim_end_matches(' ').len();
    let mut chars = value.char_indices();
    let mut visible = String::from("\"");
    for (offset, character) in chars.by_ref().take(max_chars) {
        match character {
            ' ' if offset < leading || offset >= trailing_start => visible.push('·'),
            '"' => visible.push_str("\\\""),
            '\\' => visible.push_str("\\\\"),
            character if unsafe_format(character) => {
                // Brackets delimit chips without inserting the actual control.
                let _ = write!(visible, "[U+{:04X}]", u32::from(character));
            }
            character => visible.push(character),
        }
    }
    let truncated = chars.next().is_some();
    visible.push('"');
    if truncated {
        visible.push('…');
    }
    Preview {
        spoken: visible.clone(),
        visible,
        truncated,
        bytes: value.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_escapes_bidi_and_edges_without_changing_utf8_count_or_truncation() {
        let exact = preview_text("  Đơn/2026/08  ", 160);
        assert_eq!(exact.visible, "\"··Đơn/2026/08··\"");
        assert_eq!(exact.bytes, "  Đơn/2026/08  ".len());
        assert!(!exact.truncated);
        assert_eq!(preview_text("Đơn-2026-08", 160).bytes, 13);
        let dangerous = "x\t\n\u{202e}\u{2067}y";
        let preview = preview_text(dangerous, 160);
        assert_eq!(preview.visible, "\"x[U+0009][U+000A][U+202E][U+2067]y\"");
        for output in [&preview.visible, &preview.spoken] {
            assert!(!output.chars().any(unsafe_format));
        }
        assert_eq!(preview.bytes, dangerous.len());
        let long = preview_text(&"ắ".repeat(161), 160);
        assert!(long.truncated && long.visible.ends_with("\"…"));
        assert_eq!(long.bytes, "ắ".repeat(161).len());
        let prefix = preview_text("a b", 2);
        assert_eq!(
            prefix.visible, "\"a \"…",
            "internal spaces are not original trailing spaces"
        );
        assert_eq!(preview_text("", 160).visible, "\"\"");
    }
}
