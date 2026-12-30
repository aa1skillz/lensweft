//! Shared ordering and row anatomy for Actions and Add action.
use super::*;
use crate::catalog::Group;

pub(in crate::studio) const SHOW_ALL: Msg =
    Msg::Source("Show what can't run yet", "Hiện cả mục chưa chạy được");
pub(in crate::studio) const SHOW_ANYWAY: Msg = Msg::Source("Show anyway", "Vẫn hiện");
pub(in crate::studio) const EDIT_ONLY: Msg =
    Msg::Source("Can add · Cannot run yet", "Thêm được · Chưa chạy được");
pub(in crate::studio) const LOCKED: Msg = Msg::Source("Cannot add yet", "Chưa thể thêm");

/// The drawing of an action on the ground of its family.
pub(in crate::studio) fn action_tile(entry: &Entry, quiet: bool, theme: Theme) -> Div {
    let family = theme.tone(icons::family(entry.id));
    tile_ground()
        .when(!quiet, |tile| tile.bg(rgb(family.fill)))
        .child(library_icon(entry).glyph(if quiet { theme.muted } else { family.ink }))
}

/// The same drawing for a table step, which has no row in the catalog list.
pub(in crate::studio) fn step_tile(id: &str, theme: Theme) -> Div {
    let family = theme.tone(icons::family(id));
    tile_ground()
        .bg(rgb(family.fill))
        .child(icons::glyph(id).unwrap_or(Icon::Actions).glyph(family.ink))
}

/// The square behind the icon of an action, a step or a workflow.
pub(in crate::studio) fn tile_ground() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(metrics::TILE))
        .rounded(px(metrics::CONTROL_RADIUS))
}

/// An action that can be added and that a run knows.
pub(in crate::studio) fn runs(entry: &Entry) -> bool {
    entry.can_insert() && RunSupport::of(entry).runs()
}

/// What a list of actions shows, in the Actions panel and in the Add popup:
/// those that run, the everyday ones first while there is nothing to look for,
/// and those with the words in their name first when there is.
pub(in crate::studio) fn listed(
    mut entries: Vec<&'static Entry>,
    show_all: bool,
    whole: bool,
    query: &str,
    locale: Locale,
) -> Vec<&'static Entry> {
    entries.retain(|entry| show_all || runs(entry));
    let words = fold_search(query.trim());
    if words.is_empty() {
        if whole && !show_all {
            entries.sort_by_key(|entry| browse_rank(entry));
        }
        return entries;
    }
    let named = |entry: &Entry| {
        // The loop itself takes its common name before "Thoát vòng lặp"
        // (Break), which contains the same words at the end.
        if entry.id == crate::catalog::LOOP_ID && words == "vong lap" {
            return 0;
        }
        // An English word finds its action in a Vietnamese window too.
        let titles = [locale, Locale::En].map(|of| fold_search(of.label(entry.title)));
        let places = titles.iter().filter_map(|title| title.find(&words));
        places.min().map_or(2, |at| u8::from(at > 0))
    };
    // A family stays in one piece, at the place of its best match.
    let mut best = [2; Group::Clipboard as usize + 1];
    for entry in &entries {
        let family = &mut best[entry.group as usize];
        *family = named(entry).min(*family);
    }
    entries.sort_by_cached_key(|entry| {
        let family = entry.group as usize;
        (best[family], family, named(entry))
    });
    entries
}

/// Presentation only. Neither ordering nor a matching type grants execution.
pub(in crate::studio) fn browse_rank(entry: &Entry) -> (u8, u8) {
    let family = match entry.group {
        Group::Excel => 0,
        Group::File => 1,
        Group::Text => 2,
        Group::Data => 3,
        Group::Flow => 4,
        _ => 5 + entry.group as u8,
    };
    let priority = match entry.id {
        "text.trim" | "file.read_text" | "csv.read" | crate::catalog::IF_ID => 0,
        "text.replace" | "file.list" | "number.add" | crate::catalog::LOOP_ID => 1,
        "text.split" => 2,
        _ => 3,
    };
    (family, priority)
}

pub(in crate::studio) fn row_text(
    theme: Theme,
    title: &'static str,
    detail: Option<&'static str>,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(title))
        .when_some(detail, |row, detail| {
            row.child(
                div()
                    .truncate()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(detail),
            )
        })
}
