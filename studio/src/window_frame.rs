//! The part of the window that the system draws everywhere else. On Windows the
//! one bar also holds minimise, maximise and close, so there is no second row.
//! The platform acts on the painted areas; nothing here moves or closes a
//! window on a pointer event.
use super::*;
use crate::catalog::Msg;
use crate::style::{ON_WINDOW_CLOSE, WINDOW_CLOSE, WINDOW_CLOSE_PRESSED};
use gpui::{Size, WindowControlArea, WindowId};
use std::cell::RefCell;

/// Windows draws no title bar of its own. Everywhere else the system does.
pub(crate) const OWN_FRAME: bool = cfg!(target_os = "windows");

/// A test says itself whether it is about the window buttons. The others lay
/// out the same on every platform, also narrower than Windows lets a window be.
pub(super) const PAINTED: bool = OWN_FRAME && !cfg!(test);

const BUTTON_WIDTH: f32 = 46.;
/// Between Run and the window buttons, so a press meant for one cannot land on
/// the other.
const CLEAR: f32 = 12.;
/// What the bar leaves free at its right end.
pub(super) const ROOM: f32 = 3. * BUTTON_WIDTH + 2. * CLEAR + 1.;
/// The row above a screen that has no bar.
const STRIP: f32 = 32.;
/// Below this height a run shows no bar.
const BAR_MIN_HEIGHT: f32 = 430.;
/// Corners of the drawn glyphs.
const CORNER: f32 = 2.;

#[derive(Clone, Copy, Default)]
struct Taken {
    /// Above every screen that has no bar.
    strip: f32,
    /// Above dialogs, which leave the bar and its window buttons free.
    bar: f32,
}

thread_local! {
    // Layout code only has the window at hand, not the Studio that owns it.
    static TAKEN: RefCell<Vec<(WindowId, Taken)>> = const { RefCell::new(Vec::new()) };
}

fn taken(window: &Window) -> Taken {
    let id = window.window_handle().window_id();
    TAKEN.with_borrow(|all| {
        all.iter()
            .find(|(window, _)| *window == id)
            .map_or_else(Taken::default, |(_, taken)| *taken)
    })
}

/// The room for one whole screen.
pub(super) fn screen_size(window: &Window) -> Size<Pixels> {
    let size = window.viewport_size();
    gpui::size(
        size.width,
        (size.height - px(taken(window).strip)).max(px(0.)),
    )
}

/// The room for a dialog over a screen.
pub(super) fn dialog_size(window: &Window) -> Size<Pixels> {
    let size = screen_size(window);
    gpui::size(
        size.width,
        (size.height - px(taken(window).bar)).max(px(0.)),
    )
}

fn drag_area() -> Div {
    div()
        .absolute()
        .inset_0()
        .window_control_area(WindowControlArea::Drag)
        // Moving the window leaves the keyboard where it is.
        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
}

impl Studio {
    /// Whether the screen shown next has the bar at its top, over the whole
    /// width. Every other screen gets a row of its own for the window buttons.
    fn bar_spans_window(&self, window: &Window) -> bool {
        if self.home.is_some() && self.in_memory.is_none() {
            return true;
        }
        if let Some(panel) = &self.in_memory {
            // Stop is on the bar, so a run keeps it in every window.
            return panel.runs() || f32::from(window.viewport_size().height) >= BAR_MIN_HEIGHT;
        }
        self.smart_layout_preview.is_none()
            && self.subflow_canvas.is_none()
            && self.typed_json_edit.is_none()
            && self
                .binding_lens
                .as_ref()
                .is_none_or(|panel| self.binding_lens_is_contextual(panel, window))
            && self.live_presentation.is_none()
            && self.test_panel.is_none()
            && self.debugger.is_none()
            && (self.variables.as_ref().is_none_or(|v| v.overview.is_some())
                || self.variables_over_workbench())
    }

    /// Settled before a screen measures itself.
    pub(super) fn settle_window_frame(&mut self, window: &mut Window) {
        let title = self.window_title();
        if self.painted_title != title {
            window.set_window_title(&title);
            self.painted_title = title;
        }
        let taken = if !self.own_frame {
            Taken::default()
        } else if self.bar_spans_window(window) {
            Taken {
                strip: 0.,
                bar: self.bar_height.get(),
            }
        } else {
            Taken {
                strip: STRIP,
                bar: 0.,
            }
        };
        let before = self::taken(window).strip;
        let id = window.window_handle().window_id();
        TAKEN.with_borrow_mut(|all| {
            all.retain(|(window, _)| *window != id);
            if self.own_frame {
                all.push((id, taken));
            }
        });
        // The size of a screen changes with the row, not only with the window.
        if before != taken.strip {
            (self.last_width, self.last_height) = adaptive::viewport(window);
        }
    }

    /// The name people gave it, without the file type.
    pub(super) fn bar_title(&self) -> String {
        let title = self.document.title();
        title.strip_suffix(".lwflow").unwrap_or(&title).to_owned()
    }

    /// For the taskbar and Alt+Tab. The file name, never its folder.
    fn window_title(&self) -> String {
        if self.home.is_some() {
            return "Lensweft Studio".to_owned();
        }
        format!("{} - Lensweft Studio", self.bar_title())
    }

    /// Room at the right end of the bar for the window buttons.
    pub(super) fn bar_end(&self, window: &Window) -> f32 {
        if self.own_frame && taken(window).strip == 0. {
            ROOM
        } else {
            0.
        }
    }

    /// A screen, with the window buttons where the system leaves them to us.
    pub(super) fn framed(
        &self,
        screen: AnyElement,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !self.own_frame {
            return screen;
        }
        let theme = self.theme();
        let taken = taken(window);
        let active = window.is_window_active();
        if taken.strip == 0. {
            let bar = self.bar_height.get();
            return div()
                .relative()
                .size_full()
                .child(screen)
                // Above every dialog: a window can always be moved and closed.
                .child(
                    deferred(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .flex()
                            .child(
                                div()
                                    .debug_selector(|| "window-separator".into())
                                    .absolute()
                                    .left(px(-CLEAR))
                                    .top(px((bar - 20.) / 2.))
                                    .w(px(1.))
                                    .h(px(20.))
                                    .bg(rgb(theme.border)),
                            )
                            .child(self.window_buttons(bar, active, theme, window, cx)),
                    )
                    .with_priority(usize::MAX),
                )
                .into_any_element();
        }
        let ink = if active { theme.ink } else { theme.muted };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme.titlebar))
            .font(crate::style::interface_font())
            .child(
                div()
                    .debug_selector(|| "window-strip".into())
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(taken.strip))
                    .child(drag_area())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px_3()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(ink))
                            .child(self.bar_title()),
                    )
                    .child(self.window_buttons(taken.strip, active, theme, window, cx)),
            )
            .child(div().relative().flex_1().min_h_0().child(screen))
            .into_any_element()
    }

    /// Dialogs stay below the bar, so their own buttons never lie under the
    /// window buttons. What is left of the bar moves the window and nothing else.
    pub(super) fn below_bar(&self, dialog: impl IntoElement) -> AnyElement {
        if !self.own_frame {
            return dialog.into_any_element();
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .debug_selector(|| "window-dialog-drag".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(self.bar_height.get()))
                    .occlude()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(self.under_bar(dialog))
            .into_any_element()
    }

    /// A form in the right panel stands beside the workflow: the bar above it
    /// goes on working, and so does everything on it.
    pub(super) fn beside_bar(&self, form: impl IntoElement) -> AnyElement {
        match self.own_frame {
            true => self.under_bar(form).into_any_element(),
            false => form.into_any_element(),
        }
    }

    fn under_bar(&self, child: impl IntoElement) -> Div {
        div()
            .absolute()
            .top(px(self.bar_height.get()))
            .left_0()
            .right_0()
            .bottom_0()
            .child(child)
    }

    /// Lies under everything on the bar. Whatever acts has to cover it.
    pub(super) fn bar_drag_area(&self) -> Option<Div> {
        self.own_frame
            .then(|| drag_area().debug_selector(|| "window-drag".into()))
    }

    /// With a menu open the bar still moves the window; a press there closes
    /// the menu, as anywhere else outside it.
    pub(super) fn bar_over_menu_backdrop(&self, cx: &Context<Self>) -> Option<Div> {
        self.own_frame.then(|| {
            drag_area()
                .debug_selector(|| "window-menu-drag".into())
                .bottom_auto()
                .h(px(self.bar_height.get()))
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, c| {
                        this.close_menu(w, c);
                    }),
                )
        })
    }

    /// The same question about unsaved work as the system's own way out.
    fn close_from_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    fn window_buttons(
        &self,
        height: f32,
        active: bool,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let maximized = window.is_maximized();
        // The last place of the pointer outlives its way out of the window.
        let hovered = window.is_window_hovered();
        let studio = cx.weak_entity();
        let ink = if active { theme.ink } else { theme.muted };
        let button = |id: &'static str, name: Msg, area, glyph: Div| {
            let close = area == WindowControlArea::Close;
            let studio = studio.clone();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .group(id)
                .role(Role::Button)
                .aria_label(self.locale.label(name))
                .occlude()
                .window_control_area(area)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(BUTTON_WIDTH))
                .h(px(height))
                // Keep the whole native caption hit area. Only the feedback
                // is inset, leaving space between adjacent targets.
                .child(
                    div()
                        .id("window-button-face")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(metrics::FIELD))
                        .h(px(metrics::BUTTON.min(height - 4.)))
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .when(hovered, |face| {
                            face.group_hover(id, move |d| {
                                d.bg(rgb(if close { WINDOW_CLOSE } else { theme.hover }))
                            })
                        })
                        .group_active(id, move |d| {
                            d.bg(rgb(if close {
                                WINDOW_CLOSE_PRESSED
                            } else {
                                theme.selection
                            }))
                        })
                        .child(glyph),
                )
                // The platform acts on the pointer, so a press by a screen
                // reader is the only one that is answered here.
                .on_a11y_action(gpui::accesskit::Action::Click, move |_, w, c| {
                    let _ = studio.update(c, |s, c| match area {
                        WindowControlArea::Min => w.minimize_window(),
                        WindowControlArea::Max => w.zoom_window(),
                        WindowControlArea::Close => s.close_from_bar(w, c),
                        WindowControlArea::Drag => {}
                    });
                })
        };
        let line = |d: Div| d.border_1().border_color(rgb(ink));
        let square = if maximized {
            // Two sheets: the one behind shows only its upper right corner.
            div()
                .relative()
                .size(px(12.))
                .child(
                    line(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(9.))
                            .rounded(px(CORNER)),
                    )
                    .border_b_0()
                    .border_l_0(),
                )
                .child(line(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .size(px(9.))
                        .rounded(px(CORNER)),
                ))
        } else {
            line(div().size(px(11.)).rounded(px(CORNER)))
        };
        div()
            .debug_selector(|| "window-buttons".into())
            .flex()
            .flex_none()
            .child(button(
                "window-minimize",
                Msg::Source("Minimize", "Thu nhỏ"),
                WindowControlArea::Min,
                div().w(px(11.)).h(px(1.)).rounded_full().bg(rgb(ink)),
            ))
            .child(button(
                if maximized {
                    "window-restore"
                } else {
                    "window-maximize"
                },
                if maximized {
                    Msg::Source("Restore", "Khôi phục")
                } else {
                    Msg::Source("Maximize", "Phóng to")
                },
                WindowControlArea::Max,
                square,
            ))
            .child(button(
                "window-close",
                Msg::Source("Close", "Đóng"),
                WindowControlArea::Close,
                div()
                    .relative()
                    .size(px(metrics::GLYPH))
                    .child(Icon::Close.glyph(ink))
                    // White on red, as on every other window.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .invisible()
                            .when(hovered, |d| d.group_hover("window-close", |d| d.visible()))
                            .child(Icon::Close.glyph(ON_WINDOW_CLOSE)),
                    ),
            ))
    }
}

#[cfg(test)]
#[path = "window_frame_test.rs"]
mod tests;
