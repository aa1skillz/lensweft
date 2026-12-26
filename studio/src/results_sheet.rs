//! How high Data and Results stand under the workflow: as high as their rows
//! need, or as high as the user made them.
use super::*;

/// The run outcome and page switcher.
pub(super) const HEAD: f32 = metrics::BAR;
const VIEWER_BAR: f32 = 48.;
const LEAST: f32 = 168.;
/// What the workflow above keeps, and what it keeps in a low window.
const ABOVE: [f32; 2] = [220., 160.];
const STEP: f32 = 24.;

#[derive(Clone, Copy)]
struct Drag {
    from: Pixels,
    height: f32,
    before: Option<u16>,
}

pub(super) struct Sheet {
    /// The tab Results is open. Data knows by itself.
    pub(super) results: bool,
    pub(super) last: lower_panel::Tab,
    /// A newly delivered run has not yet been inspected.
    pub(super) unread: bool,
    /// The user gave it the room of the workflow too.
    pub(super) full: bool,
    /// The window is too low for both.
    pub(super) low: bool,
    /// Picking a value by hand pauses following on that tab only.
    pub(super) follow: [bool; 2],
    drag: Option<Drag>,
    pub(super) panel: FocusHandle,
    pub(super) edge: FocusHandle,
    pub(super) tabs: [FocusHandle; 2],
    pub(super) chip: FocusHandle,
    pub(super) enlarge: FocusHandle,
    pub(super) close: FocusHandle,
}

impl Sheet {
    pub(super) fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            results: false,
            last: lower_panel::Tab::Data,
            unread: false,
            full: false,
            low: false,
            follow: [true; 2],
            drag: None,
            panel: cx.focus_handle(),
            edge: stop(),
            tabs: std::array::from_fn(|_| stop()),
            chip: stop(),
            enlarge: stop(),
            close: stop(),
        }
    }
}

/// `rows` and `items` are the most that the results can show at once, so the
/// height stays while the user looks from one table to the next.
fn natural(rows: usize, items: usize, screen: f32) -> f32 {
    let most = (screen * 0.42).clamp(260., 440.);
    // The names of the columns, and room for the bar that scrolls sideways.
    let table = VIEWER_BAR + (rows + 1) as f32 * metrics::ROW_COMPACT + 14.;
    let list = 40. + items as f32 * (results::ITEM + 2.);
    (HEAD + table.max(list)).clamp(208., most).floor()
}

fn most(screen: f32) -> f32 {
    let above = ABOVE[usize::from(screen < 800.)];
    (screen - above).min(screen * 0.72).max(LEAST).floor()
}

impl Studio {
    /// Results has one line of words to show.
    fn lower_is_line(&self) -> bool {
        self.lower_tab() == Some(lower_panel::Tab::Results)
            && match &self.results {
                Some(results) => results.is_empty() && !results.shows_pages(),
                None => !self.has_run_list(),
            }
    }

    pub(super) fn lower_height(&self, window: &Window) -> f32 {
        let screen = f32::from(window_frame::screen_size(window).height);
        let results = self.results.as_ref().filter(|_| !self.data_open());
        if self.lower_is_line() {
            // It needs no room of a table.
            108.
        } else if let Some(chosen) = self.choices.sheet {
            f32::from(chosen).clamp(LEAST, most(screen))
        } else if let Some(results) = results.filter(|results| !results.shows_pages()) {
            let (rows, items) = results.extent();
            natural(rows, items, screen)
        } else {
            (screen * 0.42).clamp(260., 440.).floor()
        }
    }

    /// The upper edge of the results, to drag it or to move it with the keys.
    pub(super) fn sheet_edge(
        &self,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.lower_is_line() {
            return None;
        }
        const HIT: f32 = 9.;
        const GROUP: &str = "sheet-splitter";
        let theme = self.theme();

        let most = most(f32::from(window_frame::screen_size(window).height));
        let active = self.sheet.drag.is_some();
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let edge = div()
            .group(GROUP)
            .id("results-edge")
            .debug_selector(|| "results-edge".into())
            .absolute()
            .left_0()
            .right_0()
            .top(px(-HIT / 2.))
            .flex()
            .items_center()
            .justify_center()
            .h(px(HIT))
            .child(
                div()
                    .w(px(metrics::TOOLBAR))
                    .h(px(metrics::SPACE_4))
                    .rounded_full()
                    .bg(rgb(if active {
                        theme.tone(crate::style::Family::Table).ink
                    } else {
                        theme.meaningful_edge
                    }))
                    .group_hover(GROUP, move |s| {
                        s.bg(rgb(theme.tone(crate::style::Family::Table).ink))
                    }),
            )
            .occlude()
            .cursor_row_resize()
            .track_focus(&self.sheet.edge)
            .role(Role::Splitter)
            .aria_label(say(
                "Height of Data and Results",
                "Chiều cao phần Dữ liệu và Kết quả",
            ))
            .aria_description(say(
                "Up and Down change it. Home goes back to the height of the rows.",
                "Phím Lên và Xuống để đổi. Home để về chiều cao theo số hàng.",
            ))
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_min_numeric_value(LEAST.into())
            .aria_max_numeric_value(most.into())
            .aria_numeric_value(height.into())
            .aria_numeric_value_step(STEP.into())
            .focus_visible(move |s| theme.focus_ring(s.bg(rgb(theme.selection))))
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                if s.blocked(c) || event.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" => Some(height + STEP),
                    "down" => Some(height - STEP),
                    "home" | "enter" => None,
                    _ => return,
                };
                let next = next.map(|next| next.clamp(LEAST, most) as u16);
                s.choose(|choices| choices.sheet = next);
                w.prevent_default();
                c.stop_propagation();
                c.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, event: &gpui::MouseDownEvent, w, c| {
                    w.prevent_default();
                    c.stop_propagation();
                    if s.blocked(c) {
                        return;
                    }
                    w.focus(&s.sheet.edge, c);
                    if event.click_count == 2 {
                        s.choose(|choices| choices.sheet = None);
                    } else {
                        s.sheet.drag = Some(Drag {
                            from: event.position.y,
                            height,
                            before: s.choices.sheet,
                        });
                    }
                    c.notify();
                }),
            );
        Some(edge)
    }

    /// True while the edge of the results is dragged.
    pub(super) fn sheet_drag_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.sheet.drag else {
            return false;
        };
        if self.blocked(cx) || event.pressed_button != Some(MouseButton::Left) {
            return self.sheet_drag_cancel(cx);
        }
        let moved = f32::from(drag.from - event.position.y);
        // A press that hardly moves is no drag.
        if self.choices.sheet != drag.before || moved.abs() >= 3. {
            let most = most(f32::from(window_frame::screen_size(window).height));
            self.choices.sheet = Some((drag.height + moved).clamp(LEAST, most) as u16);
            cx.notify();
        }
        true
    }

    pub(super) fn sheet_drag_end(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.sheet.drag.take() else {
            return false;
        };
        let chosen = std::mem::replace(&mut self.choices.sheet, drag.before);
        self.choose(|choices| choices.sheet = chosen);
        cx.notify();
        true
    }

    pub(super) fn sheet_drag_cancel(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.sheet.drag.take() else {
            return false;
        };
        self.choices.sheet = drag.before;
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{most, natural};

    #[test]
    fn few_rows_take_little_room_and_many_rows_not_all_of_it() {
        assert_eq!(natural(1, 0, 1000.), 208.);
        assert!(natural(6, 0, 1000.) > natural(4, 0, 1000.));
        assert_eq!(natural(10_000, 2, 1000.), 420.);
        assert_eq!(natural(2, 40, 700.), 294.);
        assert_eq!(most(1040.), 748.);
        assert_eq!(most(640.), 460.);
    }
}
