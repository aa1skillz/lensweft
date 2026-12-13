//! Anchor keyboard menus to the whole control so an upward flip clears the row.
//! A pointer has no extent, and can flip on either axis.
use super::*;
use gpui::Anchor;

pub(super) fn node_menu(anchor: Bounds<Pixels>) -> gpui::Anchored {
    let menu = anchored().snap_to_window_with_margin(px(8.));
    if anchor.is_empty() {
        menu.attach(anchor, Anchor::BottomRight)
            .offset(point(px(2.), px(2.)))
    } else {
        menu.attach(anchor, Anchor::BottomLeft)
    }
}

#[cfg(test)]
#[path = "menu_test.rs"]
mod menu_test;
