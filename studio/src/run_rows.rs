//! Shared passive rows of a run: heading, note, badge, disc and value line.
//! Consumers: Summary steps, sent inputs, outputs, event trace and attempts.
//! Nothing here reads a run, grants inspection or owns a callback.
use crate::style::{Icon, Theme, metrics};
use gpui::{
    AnyElement, Div, ElementId, FontWeight, Hsla, Role, SharedString, Stateful, div, prelude::*,
    px, relative, rgb,
};

/// One dense row; 28 DIP still exceeds the 24 DIP target floor.
pub(super) const ROW: f32 = 28.;

/// Fill behind a toned glyph. The glyph itself keeps the full-strength tone.
pub(super) fn tint(tone: u32) -> Hsla {
    Hsla::from(rgb(tone)).opacity(0.12)
}

pub(super) fn heading(theme: Theme, title: impl Into<String>, note: Option<&'static str>) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .min_h(px(24.))
        .gap_1()
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(theme.muted))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .when_some(note, |row, note| {
            row.child(div().min_w_0().truncate().child(format!("· {note}")))
        })
}

pub(super) fn note(theme: Theme, text: &'static str) -> Div {
    div()
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(theme.muted))
        .child(text)
}

pub(super) fn badge(theme: Theme, title: impl Into<SharedString>, tone: u32) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .bg(rgb(theme.hover))
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(tone))
        .child(title.into())
}

/// Meaning is never colour alone: the glyph differs per outcome and the caller
/// always renders the state word beside it.
pub(super) fn disc(icon: Icon, tone: u32) -> Div {
    div()
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(tint(tone))
        .child(icon.glyph(tone))
}

/// One text tab of a header strip. The caller adds role, name, focus and keys.
/// The active indicator sits on the bottom edge of the canvas footer.
pub(super) fn strip_tab(theme: Theme, id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    super::button(theme, id)
        .relative()
        .h_full()
        .px_2()
        .text_color(rgb(if active { theme.accent } else { theme.muted }))
        .when(active, |tab| tab.child(tab_mark(theme)))
}

/// The one mark of the active tab. The tab itself must be `relative`.
pub(super) fn tab_mark(theme: Theme) -> Div {
    div()
        .absolute()
        .left_1()
        .right_1()
        .bottom(px(-metrics::SPACE_4))
        .h(px(metrics::FOCUS))
        .rounded_full()
        .bg(rgb(theme.tone(crate::style::Family::Table).ink))
}

/// A list row whose accessible name is the complete fact, not the visible cut.
pub(super) fn row(id: impl Into<ElementId>, selector: String, name: String) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::ListItem)
        .aria_label(name)
        .flex()
        .items_center()
        .min_w_0()
        .min_h(px(ROW))
        .gap_2()
        .px_2()
}

pub(super) struct ValueRow {
    pub(super) selector: String,
    /// Authored name. The caller appends the ID when names collide.
    pub(super) caption: String,
    /// Stable authored ID, always part of the accessible name.
    pub(super) id: String,
    pub(super) kind: &'static str,
    pub(super) value: AnyElement,
    pub(super) size: Option<AnyElement>,
    pub(super) state: (&'static str, u32),
}

impl ValueRow {
    /// Name, type, value and state share one line; only the value may wrap.
    pub(super) fn view(self, theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
        let (state, tone) = self.state;
        // The stable ID is announced only when the caption does not already end in it.
        let named = self.caption == self.id
            || self
                .caption
                .strip_suffix(self.id.as_str())
                .is_some_and(|head| head.ends_with(" · "));
        let name = if named {
            format!("{} · {} · {state}", self.caption, self.kind)
        } else {
            format!("{} · {} · {} · {state}", self.caption, self.id, self.kind)
        };
        row(id, self.selector, name)
            .py_1()
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.4))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.caption),
            )
            .child(note(theme, self.kind).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .child(self.value),
            )
            .children(self.size)
            // A visible value already says it is available. The state stays in the name.
            .when(tone != theme.success, |row| {
                row.child(badge(theme, state, tone))
            })
    }
}
