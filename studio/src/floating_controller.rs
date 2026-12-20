//! FC-01 presentation only. Neither placement nor paint carries a runtime
//! handle, acquires permission, advances a frame or requests any command.
use crate::{
    catalog::Locale,
    studio::live_presentation::Evidence,
    style::{Theme, metrics},
};
use gpui::{
    Bounds, Div, FontWeight, MouseButton, Pixels, Point, Role, Stateful, canvas, div, prelude::*,
    px, rgb,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[cfg(test)]
#[path = "floating_controller_test.rs"]
mod tests;

const COMPACT_WIDTH: f32 = 320.;
const REGULAR_WIDTH: f32 = 416.;
const INSET: f32 = 16.;
const MIN_SURFACE_WIDTH: f32 = 184.;

fn width(compact: bool) -> f32 {
    if compact {
        COMPACT_WIDTH
    } else {
        REGULAR_WIDTH
    }
}

fn text(locale: Locale, en: &'static str, vi: &'static str) -> &'static str {
    match locale {
        Locale::En => en,
        Locale::Vi => vi,
    }
}

pub(crate) fn controller_title(locale: Locale) -> &'static str {
    text(locale, "Floating controller", "Bộ điều khiển nổi")
}

pub(crate) fn stop_unavailable(locale: Locale) -> &'static str {
    text(
        locale,
        "Stop is unavailable without an authorized control connection.",
        "Chưa thể dừng khi không có kết nối điều khiển được cấp quyền.",
    )
}

/// No focus handle or event listener: observation cannot request Stop.
pub(crate) fn unavailable_stop(locale: Locale, theme: Theme) -> Stateful<Div> {
    let label = text(locale, "Stop", "Dừng");
    div()
        .id("floating-stop")
        .debug_selector(|| "floating-stop".into())
        .accessibility_id("floating-stop")
        .role(Role::Button)
        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        .aria_label(label)
        .aria_description(stop_unavailable(locale))
        .text_color(rgb(theme.muted))
        .border_1()
        .border_color(rgb(theme.control_outline))
        .rounded(px(metrics::CONTROL_RADIUS))
        .min_h(px(metrics::BUTTON))
        .px_3()
        .py_1()
        .flex()
        .items_center()
        .justify_center()
        .child(label)
}

/// The embedded preview keeps its own inert Stop explanation. The separate
/// window pins Stop and recovery outside the scrolling observation.
pub(crate) fn observation(
    locale: Locale,
    theme: Theme,
    evidence: Evidence,
    compact: bool,
    scoped_stop: bool,
) -> Stateful<Div> {
    let labels = evidence.labels(locale);
    let title = controller_title(locale);
    let description = if scoped_stop {
        text(
            locale,
            "Scoped Stop request",
            "Yêu cầu dừng trong phạm vi đã cấp",
        )
    } else {
        text(locale, "Read-only observation", "Quan sát chỉ đọc")
    };
    let request = text(locale, "Request", "Yêu cầu");
    let result = text(locale, "Action result", "Kết quả thao tác");
    let field = |id: &'static str, title: &'static str, value: &'static str| {
        div()
            .id(id)
            .role(Role::Status)
            .aria_label(format!("{title}: {value}"))
            .flex()
            .flex_col()
            .min_w_0()
            .text_size(px(metrics::CAPTION))
            .child(div().text_color(rgb(theme.muted)).child(title))
            .child(div().text_color(rgb(theme.ink)).child(value))
    };
    div()
        .id("floating-controller")
        .debug_selector(|| "floating-controller".into())
        .accessibility_id("floating-controller")
        .role(Role::Group)
        .aria_label(title)
        .aria_description(description)
        .w(px(width(compact)))
        .max_w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(rgb(theme.panel))
        .text_color(rgb(theme.ink))
        .text_size(px(metrics::BODY))
        .line_height(px(18.))
        .border_1()
        .border_color(rgb(theme.control_outline))
        .rounded(px(metrics::DIALOG_RADIUS * 2.))
        .shadow_lg()
        .child(
            div()
                .id("floating-controller-title")
                .role(Role::Heading)
                .aria_label(title)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(metrics::HEADING))
                .child(title),
        )
        .child(
            div()
                .id("floating-observation")
                .role(if labels.needs_review {
                    Role::Alert
                } else {
                    Role::Status
                })
                .aria_label(labels.heading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if labels.needs_review {
                    theme.warning
                } else {
                    theme.ink
                }))
                .child(labels.heading),
        )
        .when_some(labels.request, |card, value| {
            card.child(field("floating-request", request, value))
        })
        .when_some(labels.outcome, |card, value| {
            card.child(field("floating-result", result, value))
        })
}

/// Preview retains the same bounded, real renderer and disabled-Stop semantics.
pub(crate) fn surface(
    locale: Locale,
    theme: Theme,
    evidence: Evidence,
    compact: bool,
) -> Stateful<Div> {
    observation(locale, theme, evidence, compact, false).child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .border_t_1()
            .border_color(rgb(theme.border))
            .pt_2()
            .child(unavailable_stop(locale, theme))
            .child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(stop_unavailable(locale)),
            ),
    )
}

/// GPUI layout coordinates (not physical pixels). A qualified native host
/// would source these from PlatformDisplay::visible_bounds and a non-nil UUID.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkArea {
    pub monitor: Option<String>,
    pub bounds: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub area: usize,
    pub bounds: [f32; 4],
}

/// A manual move is remembered relative to available travel on the chosen
/// work area. This keeps the same relative anchor after DPI/taskbar changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Remembered {
    pub monitor: String,
    pub relative: [f32; 2],
}

fn valid(area: &[f32; 4]) -> bool {
    area.iter().all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        && area[2] >= (MIN_SURFACE_WIDTH + 2. * INSET)
        && area[3] > 2. * INSET
}

fn travel(area: &[f32; 4], compact: bool, height: f32) -> Option<([f32; 2], [f32; 2])> {
    if !valid(area) || !height.is_finite() || height <= 0. {
        return None;
    }
    let [_, _, w, h] = *area;
    if height > h - 2. * INSET {
        return None;
    }
    let size = [width(compact).min(w - 2. * INSET), height];
    Some((size, [w - 2. * INSET - size[0], h - 2. * INSET - size[1]]))
}

/// Choose an eligible work area (stable remembered display, explicit current
/// selection, then primary first). Never returns unreachable, invalid or
/// clipped positions. A qualified host keeps Studio visible if this is None.
pub fn place(
    areas: &[WorkArea],
    selected: Option<usize>,
    memory: Option<&Remembered>,
    compact: bool,
    height: f32,
) -> Option<Placement> {
    let anchor =
        memory.filter(|m| !m.monitor.is_empty() && m.relative.iter().all(|x| x.is_finite()));
    let remembered = anchor.and_then(|m| {
        let mut matches = areas
            .iter()
            .enumerate()
            .filter(|(_, area)| area.monitor.as_deref() == Some(m.monitor.as_str()));
        let (i, _) = matches.next()?;
        matches.next().is_none().then_some(i)
    });
    for i in remembered.into_iter().chain(selected).chain(0..areas.len()) {
        let Some(area) = areas.get(i) else {
            continue;
        };
        let Some(([w, h], [dx, dy])) = travel(&area.bounds, compact, height) else {
            continue;
        };
        let [relative_x, relative_y] = if Some(i) == remembered {
            anchor?.relative
        } else {
            [1., 1.]
        };
        let [x, y, _, _] = area.bounds;
        return Some(Placement {
            area: i,
            bounds: [
                x + INSET + dx * relative_x.clamp(0., 1.),
                y + INSET + dy * relative_y.clamp(0., 1.),
                w,
                h,
            ],
        });
    }
    None
}

/// Record the final pointer-driven location, not streamed motion or
/// unverified OS state. A disconnected/ambiguous display is not persisted.
pub fn remember(
    areas: &[WorkArea],
    pointer: [f32; 2],
    origin: [f32; 2],
    compact: bool,
    height: f32,
) -> Option<Remembered> {
    if !pointer.iter().chain(&origin).all(|v| v.is_finite()) {
        return None;
    }
    let (area, [dx, dy]) = areas.iter().find_map(|area| {
        let [x, y, w, h] = area.bounds;
        let (_, [dx, dy]) = travel(&area.bounds, compact, height)?;
        (pointer[0] >= x && pointer[0] < x + w && pointer[1] >= y && pointer[1] < y + h)
            .then_some((area, [dx, dy]))
    })?;
    let monitor = area.monitor.as_ref().filter(|id| !id.is_empty())?;
    if areas
        .iter()
        .filter(|a| a.monitor.as_ref() == Some(monitor))
        .count()
        != 1
    {
        return None;
    }
    let [x, y, _, _] = area.bounds;
    let fraction = |value: f32, start: f32, slack: f32| {
        if slack > 0. {
            ((value - start - INSET) / slack).clamp(0., 1.)
        } else {
            1.
        }
    };
    Some(Remembered {
        monitor: monitor.clone(),
        relative: [fraction(origin[0], x, dx), fraction(origin[1], y, dy)],
    })
}

/// The preview only moves within its own Studio panel, and only in response
/// to a user gesture. It never moves an OS window or changes an automation
/// target. Coordinates survive toggling this panel's preview/summary mode.
#[derive(Clone)]
pub(crate) struct PreviewPlacement {
    relative: Rc<Cell<[f32; 2]>>,
    arena: Rc<Cell<Bounds<Pixels>>>,
    card: Rc<Cell<Bounds<Pixels>>>,
    drag_offset: Rc<RefCell<Option<Point<Pixels>>>>,
}

impl Default for PreviewPlacement {
    fn default() -> Self {
        Self {
            relative: Rc::new(Cell::new(Self::DEFAULT_RELATIVE)),
            arena: Rc::default(),
            card: Rc::default(),
            drag_offset: Rc::default(),
        }
    }
}

impl PreviewPlacement {
    const DEFAULT_RELATIVE: [f32; 2] = [1., 1.];

    pub(crate) fn has_moved(&self) -> bool {
        self.relative.get() != Self::DEFAULT_RELATIVE
    }

    pub(crate) fn reset_preview_position(&self) -> bool {
        // A held drag from the replaced placement must not undo Reset on
        // a subsequent pointer event. No native location is stored here.
        self.drag_offset.borrow_mut().take();
        self.relative.replace(Self::DEFAULT_RELATIVE) != Self::DEFAULT_RELATIVE
    }

    fn pointer_move(&self, position: Point<Pixels>) {
        let Some(offset) = *self.drag_offset.borrow() else {
            return;
        };
        let arena = self.arena.get();
        let card = self.card.get();
        let w: f32 = arena.size.width.into();
        let h: f32 = arena.size.height.into();
        let card_w: f32 = card.size.width.into();
        let card_h: f32 = card.size.height.into();
        let dx = (w - card_w - INSET * 2.).max(0.);
        let dy = (h - card_h - INSET * 2.).max(0.);
        let origin = position - offset - arena.origin;
        let fraction = |p: Pixels, slack: f32| {
            if slack > 0. {
                ((f32::from(p) - INSET) / slack).clamp(0., 1.)
            } else {
                1.
            }
        };
        self.relative
            .set([fraction(origin.x, dx), fraction(origin.y, dy)]);
    }

    pub(crate) fn nudge(&self, direction: &str) -> bool {
        let [x, y] = self.relative.get();
        let step = 0.125;
        let [x, y] = match direction {
            "left" => [x - step, y],
            "right" => [x + step, y],
            "up" => [x, y - step],
            "down" => [x, y + step],
            _ => return false,
        };
        self.relative.set([x.clamp(0., 1.), y.clamp(0., 1.)]);
        true
    }
}

pub(crate) fn preview(
    locale: Locale,
    theme: Theme,
    evidence: Evidence,
    placement: &PreviewPlacement,
) -> Stateful<Div> {
    let move_label = text(
        locale,
        "Drag controller preview",
        "Kéo bản xem thử bộ điều khiển",
    );
    let drag = placement.clone();
    let moved = placement.clone();
    let released = placement.clone();
    let released_outside = placement.clone();
    let arena_measure = Rc::clone(&placement.arena);
    let card_measure = Rc::clone(&placement.card);
    let [x, y] = placement.relative.get();
    let space = div().flex_basis(px(0.)).flex_shrink_0();
    div()
        .id("floating-placement-preview")
        .debug_selector(|| "floating-placement-preview".into())
        .role(Role::Group)
        .aria_label(move_label)
        .relative()
        .w_full()
        .min_h(px(286.))
        .flex()
        .flex_col()
        .p(px(INSET))
        .rounded(px(metrics::DIALOG_RADIUS))
        .border_1()
        .border_color(rgb(theme.border))
        .bg(rgb(theme.workspace))
        .child(
            canvas(
                move |current, _, _| arena_measure.set(current),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(space.flex_grow(y))
        .child(
            div()
                .flex()
                .min_w_0()
                .child(div().flex_basis(px(0.)).flex_grow(x).flex_shrink_0())
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .w(px(COMPACT_WIDTH))
                        .max_w_full()
                        .child(
                            canvas(
                                move |current, _, _| card_measure.set(current),
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(
                            div()
                                .id("floating-drag-handle")
                                .debug_selector(|| "floating-drag-handle".into())
                                .role(Role::Label)
                                .aria_label(move_label)
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(move_label)
                                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                    *drag.drag_offset.borrow_mut() =
                                        Some(event.position - drag.card.get().origin);
                                    cx.stop_propagation();
                                }),
                        )
                        .child(surface(locale, theme, evidence, true)),
                )
                .child(div().flex_basis(px(0.)).flex_grow(1. - x).flex_shrink_0()),
        )
        .child(div().flex_basis(px(0.)).flex_grow(1. - y).flex_shrink_0())
        .on_mouse_move(move |event, window, _| {
            if event.dragging() && moved.drag_offset.borrow().is_some() {
                moved.pointer_move(event.position);
                window.refresh();
            } else if !event.dragging() {
                moved.drag_offset.borrow_mut().take();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| {
            released.drag_offset.borrow_mut().take();
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
            released_outside.drag_offset.borrow_mut().take();
        })
}
