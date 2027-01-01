//! Anchor keyboard menus to the whole control so an upward flip clears the row.
//! A pointer has no extent, and can flip on either axis.
use super::*;
use gpui::{Anchor, Size};

const MARGIN: f32 = 8.;

pub(in crate::studio) fn menu_size(width: i32, height: i32) -> Size<Pixels> {
    let available = |extent: i32| px((extent as f32 - MARGIN * 2.).max(0.));
    size(available(width), available(height))
}

pub(super) fn window_menu(corner: Anchor) -> gpui::Anchored {
    anchored()
        .anchor(corner)
        .snap_to_window_with_margin(px(MARGIN))
}

pub(super) fn node_menu(anchor: Bounds<Pixels>) -> gpui::Anchored {
    let menu = window_menu(Anchor::TopLeft);
    if anchor.is_empty() {
        menu.attach(anchor, Anchor::BottomRight)
            .offset(point(px(2.), px(2.)))
    } else {
        menu.attach(anchor, Anchor::BottomLeft)
    }
}

/// Beside a card, on the right where there is room, and never over the bar at
/// the top, which shows what the workflow is and how it is seen.
pub(super) fn beside(card: Bounds<Pixels>, room: Bounds<Pixels>, menu: Size<Pixels>) -> gpui::Anchored {
    let gap = px(MARGIN);
    let lowest = (room.bottom() - gap - menu.height).max(room.top() + gap);
    let top = card.top().clamp(room.top() + gap, lowest);
    let fits = |left: Pixels| left >= room.left() + gap && left + menu.width <= room.right() - gap;
    let (right, left) = (card.right() + gap, card.left() - gap);
    if !fits(right) && fits(left - menu.width) {
        window_menu(Anchor::TopRight).position(point(left, top))
    } else {
        window_menu(Anchor::TopLeft).position(point(right, top))
    }
}

#[cfg(test)]
#[path = "menu_test.rs"]
mod menu_test;
