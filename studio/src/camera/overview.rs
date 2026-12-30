//! Optional navigation inset for a wide Flowchart. The live Camera and its
//! ScrollHandle remain authoritative; this surface never selects a step.
use super::*;
use gpui::{
    ClickEvent, DispatchPhase, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Role, Stateful,
};

const MIN_WIDTH: f32 = 224.;
const BOTTOM_MAX_CANVAS: f32 = 460.;
/// Beside a column the map stands further in, and up to this width it would
/// lie over "Add a step": 58 of the button and a gap of 8 on one side, 200 of
/// the map on the other, and half of what an arm at the left moves the button.
const BESIDE_COLUMN_MAX: f32 = 590.;
const BOTTOM_STRIP_HEIGHT: f32 = 128.;
const BOTTOM_MAP_WIDTH: f32 = 155.;
const BOTTOM_MAP_HEIGHT: f32 = 116.;
const BOTTOM_MIN_GRAPH: f32 = 64.;
/// The map over a canvas: its size on a narrow one, and the room it may take
/// on a wide one, where it has the shape of the workflow.
const FLOAT: (f32, f32) = (188., 120.);
const FLOAT_MAX_CANVAS: f32 = 820.;
const FLOAT_LOW_CANVAS: f32 = 420.;
const FLOAT_LEAST: (f32, f32) = (216., 56.);
const FLOAT_MOST: (f32, f32) = (288., 176.);
const FLOAT_LONG: f32 = 640.;
/// A short workflow stays a small drawing.
const FLOAT_SCALE: f32 = 0.24;
/// The line over the map with the selected step.
const HEAD: f32 = 34.;
#[derive(Clone, Copy, Eq, PartialEq)]
enum OverviewPlacement {
    Bottom,
    Floating,
}
impl OverviewPlacement {
    /// `width` is what the workflow has, beside a column of controls or not.
    fn for_width(width: f32, stands: bool) -> Self {
        let narrow = if stands {
            BESIDE_COLUMN_MAX
        } else {
            BOTTOM_MAX_CANVAS
        };
        if width <= narrow {
            Self::Bottom
        } else {
            Self::Floating
        }
    }
}
const MIN_HEIGHT: f32 = 230.;
const PAD: f32 = 6.;
const MAX_MARKERS: usize = 2048;
const OUTLINE_DRAG_THRESHOLD: f32 = 4.;

#[derive(Default)]
pub(super) struct Slot {
    current: RefCell<Option<Rc<Visit>>>,
    retired: RefCell<Option<FocusHandle>>,
    toggle: OnceCell<FocusHandle>,
    /// The canvas is large enough for a map, open or not.
    room: Cell<bool>,
}

/// The open map while a zoom retires everything else.
pub(super) struct Kept(Rc<Visit>);

struct Visit {
    placement: OverviewPlacement,
    draft: DraftPin,
    /// Renewed by a zoom, which leaves the map open.
    camera_visit: RefCell<Rc<()>>,
    // A restored visit keeps its caller and focus identity, not its old hitboxes.
    paint_epoch: RefCell<Rc<()>>,
    focus: FocusHandle,
    bounds: Cell<Option<Bounds<Pixels>>>,
    aperture: Cell<Option<Bounds<Pixels>>>,
    outline_press: Cell<Option<OutlinePress>>,
    suppress_click_from: Cell<Option<Point<Pixels>>>,
    selection: RefCell<Option<Selection>>,
    caller: Option<OverviewCaller>,
    revealed_focus: RefCell<Option<Rc<RevealedFocus>>>,
}

impl Visit {
    fn watches(&self, camera: &Rc<()>) -> bool {
        Rc::ptr_eq(&self.camera_visit.borrow(), camera)
    }

    fn selection_can_take_revealed_focus(&self, selection: &Selection) -> bool {
        self.caller
            .as_ref()
            .is_none_or(|caller| !Rc::ptr_eq(&caller.selection.epoch, &selection.epoch))
    }
}

pub(in crate::studio) struct OverviewSearchReturn {
    visit: Rc<Visit>,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    pose: CameraPose,
    selected: Option<Id>,
}

impl OverviewSearchReturn {
    pub(in crate::studio) fn reserves_bottom_strip(&self) -> bool {
        self.visit.placement == OverviewPlacement::Bottom
    }
}

struct OverviewCaller {
    source: FitSelectionPaint,
    selection: Selection,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    pose: CameraPose,
}

struct RevealedFocus {
    selection: Selection,
    source: FitSelectionPaint,
    pose: CameraPose,
}

#[derive(Clone)]
struct Selection {
    id: Id,
    epoch: Rc<()>,
}

#[derive(Clone, Copy)]
struct OutlinePress {
    pointer: Point<Pixels>,
    initial_offset: Point<Pixels>,
    last_offset: Point<Pixels>,
    map: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    map_scale: f32,
    zoom: f32,
}

struct Paint {
    visit: Rc<Visit>,
    epoch: Rc<()>,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    zoom: f32,
    selection: Option<Selection>,
}

impl Paint {
    fn same_epoch(&self) -> bool {
        Rc::ptr_eq(&self.epoch, &self.visit.paint_epoch.borrow())
    }
}

impl Slot {
    pub(super) fn is_open(&self) -> bool {
        self.current.borrow().is_some()
    }

    #[cfg(test)]
    pub(super) fn toggle_is_focused(&self, window: &Window) -> bool {
        self.toggle
            .get()
            .is_some_and(|toggle| toggle.is_focused(window))
    }

    pub(super) fn close(&self) {
        if let Some(current) = self.current.borrow_mut().take() {
            self.retired.replace(Some(current.focus.clone()));
        }
    }

    /// A zoom keeps the map: how much of the workflow shows is what it tells.
    pub(super) fn take_open(&self) -> Option<Kept> {
        self.current.borrow_mut().take().map(Kept)
    }

    pub(super) fn keep_open(&self, kept: Option<Kept>, camera: &Rc<()>) {
        let Some(Kept(visit)) = kept else { return };
        visit.camera_visit.replace(camera.clone());
        visit.outline_press.set(None);
        visit.suppress_click_from.set(None);
        self.current.replace(Some(visit));
    }

    pub(super) fn take_retired_focus(&self) -> Option<FocusHandle> {
        self.retired.borrow_mut().take()
    }

    pub(super) fn contains(&self, point: Point<Pixels>) -> bool {
        self.current
            .borrow()
            .as_ref()
            .and_then(|v| v.bounds.get())
            .is_some_and(|bounds| bounds.contains(&point))
    }
}

/// Letterbox canonical graph coordinates without introducing a second layout.
fn overview_projection(graph: (f32, f32), area: (f32, f32)) -> Option<(f32, (f32, f32))> {
    let (gw, gh) = graph;
    let (aw, ah) = area;
    if ![gw, gh, aw, ah]
        .into_iter()
        .all(|v| v.is_finite() && v > 0.)
    {
        return None;
    }
    let scale = (aw / gw).min(ah / gh);
    (scale.is_finite() && scale > 0.)
        .then_some((scale, ((aw - gw * scale) / 2., (ah - gh * scale) / 2.)))
}

fn overview_world(point: (f32, f32), graph: (f32, f32), area: (f32, f32)) -> Option<(f32, f32)> {
    let (scale, (left, top)) = overview_projection(graph, area)?;
    let world = ((point.0 - left) / scale, (point.1 - top) / scale);
    ([world.0, world.1].into_iter().all(f32::is_finite)
        && (0. ..=graph.0).contains(&world.0)
        && (0. ..=graph.1).contains(&world.1))
    .then_some(world)
}

/// The map over the canvas. On a wide one it has the shape of the workflow, so
/// a long line is a low strip and no room is empty.
fn float_size(extent: (f32, f32), canvas: (f32, f32)) -> (f32, f32) {
    if canvas.0 <= FLOAT_MAX_CANVAS || canvas.1 < FLOAT_LOW_CANVAS {
        return FLOAT;
    }
    // One long line gets up to half the canvas, or its steps are only dots.
    let width = (canvas.0 * 0.5).clamp(FLOAT_MOST.0, FLOAT_LONG);
    let inside = (width - 2. * PAD, FLOAT_MOST.1 - 2. * PAD);
    let Some((scale, _)) = overview_projection(extent, inside) else {
        return FLOAT;
    };
    let scale = scale.min(FLOAT_SCALE);
    (
        (extent.0 * scale + 2. * PAD).max(FLOAT_LEAST.0),
        (extent.1 * scale + 2. * PAD).max(FLOAT_LEAST.1),
    )
}

/// Move along the graph's layout axis; an overview key never changes the
/// orthogonal coordinate or replaces the coordinate chosen by pointer panning.
fn overview_page_target(
    key: &str,
    vertical: bool,
    offset: (f32, f32),
    aperture: (f32, f32),
    maximum: (f32, f32),
    row: f32,
) -> Option<(f32, f32)> {
    if vertical {
        let y = page_camera_axis(key, offset.1, aperture.1, maximum.1, row)?;
        Some((offset.0, y))
    } else {
        let x = page_camera_axis(key, offset.0, aperture.0, maximum.0, row)?;
        Some((x, offset.1))
    }
}

fn overview_drag_offset(
    initial: (f32, f32),
    delta: (f32, f32),
    map_scale: f32,
    zoom: f32,
) -> Option<(f32, f32)> {
    if ![initial.0, initial.1, delta.0, delta.1, map_scale, zoom]
        .into_iter()
        .all(f32::is_finite)
        || map_scale <= 0.
        || zoom <= 0.
    {
        return None;
    }
    let ratio = zoom / map_scale;
    let next = (initial.0 - delta.0 * ratio, initial.1 - delta.1 * ratio);
    (next.0.is_finite() && next.1.is_finite()).then_some(next)
}

fn overview_element(
    name: &'static str,
    seed: impl FnOnce(&mut std::hash::DefaultHasher),
) -> ElementId {
    static IDS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    let mut digest = IDS.build_hasher();
    seed(&mut digest);
    ElementId::NamedInteger(name.into(), digest.finish())
}

#[derive(Clone, Copy)]
struct OverviewGeometry {
    /// The width of the column of controls that the map stands beside, for the
    /// strip with the room around it.
    beside: Option<f32>,
    bar_height: Pixels,
    map_width: f32,
    map_height: f32,
    placement: OverviewPlacement,
}
/// Exact authored identity of the selected marker, short and in full. Steps
/// with the same caption in Then and Else stay distinguishable; the arm comes
/// from the document, never from a condition's value or a run.
fn selected_overview_identity(
    draft: &Draft,
    selected: &Id,
    locale: Locale,
) -> Option<(String, String)> {
    let node = draft.selected_node().filter(|node| node.id() == selected)?;
    let slot = draft.sequence_edge(selected, false)?;
    let scope = properties_scope::selected_scope(draft, selected, locale)?;
    let title = draft.localized_title(node, locale);
    let short = match slot.scope.last() {
        Some(step) => locale
            .label(match step.branch {
                Branch::Body => Msg::Source("Loop body", "Thân vòng lặp"),
                Branch::Then => Msg::ThenBranch,
                Branch::Else => Msg::ElseBranch,
                Branch::Try => crate::model::TRY_ARM,
                Branch::Catch => crate::model::CATCH_ARM,
            })
            .to_owned(),
        None => title.to_string(),
    };
    let mut full = format!("{title} · {scope} · {}", selected.as_str());
    if let Node::IfV2 { condition, .. } = node {
        full.push_str(" · ");
        full.push_str(&typed_condition_editor::caption(draft, condition, locale));
    }
    Some((short, full))
}

fn inset_with_selection(
    map: Stateful<Div>,
    reveal: Option<Stateful<Div>>,
    back: Option<Stateful<Div>>,
    geometry: OverviewGeometry,
    label: &'static str,
    theme: Theme,
) -> Stateful<Div> {
    let OverviewGeometry {
        beside,
        bar_height,
        map_width,
        map_height,
        placement,
    } = geometry;
    let bottom_strip = placement == OverviewPlacement::Bottom;
    div()
        .id(match placement {
            OverviewPlacement::Bottom => "flowchart-overview-bottom-strip",
            OverviewPlacement::Floating => "flowchart-overview-inset",
        })
        .when(bottom_strip, |strip| {
            strip
                .debug_selector(|| "flowchart-overview-bottom-strip".into())
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .px_2()
                // The buttons keep their place under the map.
                .pb(bar_height)
                .map(|strip| match beside {
                    Some(column) => strip.mr(px(column)).border_r_1(),
                    None => strip.w_full(),
                })
                .h(px(BOTTOM_STRIP_HEIGHT) + bar_height)
                .border_t_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.panel))
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(px(7.))
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(label),
                )
        })
        .when(placement == OverviewPlacement::Floating, |inset| {
            inset
                .debug_selector(|| "flowchart-overview-inset".into())
                .absolute()
                .map(|inset| match beside {
                    // The zoom group below is three controls and a line high. The
                    // upper end of the column can grow, the lower one is fixed.
                    Some(column) => inset
                        .right(px(column + 10.))
                        .bottom(-(bar_height * 3. + px(2. * footer::EDGE + 1.))),
                    None => inset.right_0().bottom(bar_height + px(10.)),
                })
                .w(px(map_width + 2.))
                .h(px(HEAD + map_height + 2.))
                .flex()
                .flex_col()
                .justify_end()
                .occlude()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.panel))
                .shadow_lg()
                .when(reveal.is_none(), |inset| {
                    inset.child(
                        div()
                            .absolute()
                            .top_2()
                            // The way back stands on the left.
                            .map(|words| {
                                if back.is_some() {
                                    words.right_2()
                                } else {
                                    words.left(px(10.))
                                }
                            })
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(label),
                    )
                })
        })
        .child(map)
        .when_some(reveal, |inset, reveal| inset.child(reveal))
        .when_some(back, |inset, back| inset.child(back))
}

fn overview_continuation_button(
    theme: Theme,
    id: ElementId,
    selector: &'static str,
    label: &'static str,
    help: &'static str,
    glyph: Icon,
    geometry: OverviewGeometry,
) -> Stateful<Div> {
    let placement = geometry.placement;
    let bottom_strip = placement == OverviewPlacement::Bottom;
    button(theme, id)
        .debug_selector(move || selector.into())
        .absolute()
        .when(bottom_strip, |control| control.left(px(8.)).top(px(70.)))
        .when(placement == OverviewPlacement::Floating, |control| {
            control.left(px(1.)).top(px(1.))
        })
        .h(px(32.))
        .w(px(32.))
        .justify_center()
        .occlude()
        .aria_label(label)
        .aria_description(help)
        .tooltip(commands::tip(theme, help))
        .child(glyph.glyph(theme.ink))
        .capture_any_mouse_down(|event, window, _| {
            if event.button == MouseButton::Left {
                window.prevent_default();
            }
        })
}

impl Studio {
    fn overview_available(&self, cx: &App) -> bool {
        self.camera_local_fit_available(cx)
            && self.navigation.pinch.is_none()
            && self.overview_has_room()
    }

    /// Whether the map and its button are drawn. Under an open menu and during
    /// a pinch they stay as they are and only take no input.
    fn overview_shows(&self, cx: &App) -> bool {
        self.overview_available(cx)
            || (self.menu.is_some() || self.navigation.pinch.is_some()) && self.overview_has_room()
    }

    /// Room comes from the layout of the frame that is drawn. The measured size
    /// of the canvas is still the one from before when a docked map closes.
    fn overview_has_room(&self) -> bool {
        self.navigation.overview.room.get()
    }

    pub(in crate::studio) fn overview_bottom_height(&self, shell: &Shell) -> f32 {
        let (width, height) = shell.graph_viewport();
        if width < MIN_WIDTH
            || OverviewPlacement::for_width(width, shell.controls_stand())
                != OverviewPlacement::Bottom
            || height < BOTTOM_STRIP_HEIGHT + BOTTOM_MIN_GRAPH
            || self
                .document
                .editable()
                .is_none_or(|draft| draft.view != View::Flowchart)
        {
            return 0.;
        }
        let active = self
            .navigation
            .overview
            .current
            .borrow()
            .as_ref()
            .is_some_and(|visit| {
                visit.placement == OverviewPlacement::Bottom
                    && visit.draft.matches(self)
                    && visit.watches(&self.navigation.fit_visit)
            });
        let reserved = self
            .palette
            .as_ref()
            .is_some_and(|palette| palette.reserves_bottom_overview());
        if active || reserved {
            BOTTOM_STRIP_HEIGHT
        } else {
            0.
        }
    }

    pub(in crate::studio) fn graph_viewport_with_overview(&self, shell: &Shell) -> (f32, f32) {
        let (width, height) = shell.graph_viewport();
        (width, (height - self.overview_bottom_height(shell)).max(0.))
    }

    pub(in crate::studio) fn overview_bottom_strip(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        // A row of buttons lies in the strip, a column stands beside it.
        let (beside, buttons) = shell.control_edges();
        let visit = self.navigation.overview.current.borrow().clone()?;
        let label = self
            .locale
            .label(Msg::Source("Flowchart overview", "Tổng quan lưu đồ"));
        self.overview_inset(
            visit,
            label,
            OverviewGeometry {
                beside: (beside > 0.).then_some(beside),
                bar_height: px(buttons),
                map_width: BOTTOM_MAP_WIDTH,
                map_height: BOTTOM_MAP_HEIGHT,
                placement: OverviewPlacement::Bottom,
            },
            theme,
            cx,
        )
    }

    pub(in crate::studio) fn suspend_overview_for_search(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<OverviewSearchReturn> {
        if !self.overview_available(cx)
            || !window.is_window_active()
            || self.navigation.space
            || self.reorder.is_some()
        {
            return None;
        }
        let mut current = self.navigation.overview.current.borrow_mut();
        let visit = current.as_ref()?;
        let viewport = self.flow_bounds()?;
        if !visit.focus.is_focused(window)
            || !visit.focus.is_rendered(window)
            || visit.bounds.get().is_none()
            || visit.outline_press.get().is_some()
            || !visit.draft.matches(self)
            || !visit.watches(&self.navigation.fit_visit)
        {
            return None;
        }
        let selected = self.document.editable()?.selected.clone();
        let visit = current.take()?;
        // Command Search now owns input. Old map controls cannot issue a
        // pan, Reveal, Back, or dismissal even after reconstruction.
        visit.paint_epoch.replace(Rc::new(()));
        visit.bounds.set(None);
        visit.aperture.set(None);
        visit.suppress_click_from.set(None);
        Some(OverviewSearchReturn {
            visit,
            viewport,
            extent: self.navigation.extent.get(),
            pose: self.camera_pose(),
            selected,
        })
    }

    pub(in crate::studio) fn resume_overview_after_search(
        &self,
        receipt: OverviewSearchReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let available = self.overview_available(cx)
            || (receipt.reserves_bottom_strip()
                && self.camera_local_fit_available(cx)
                && self.navigation.pinch.is_none()
                && self.flow_bounds() == Some(receipt.viewport));
        if !available
            || !window.is_window_active()
            || self.navigation.space
            || self.reorder.is_some()
            || !receipt.visit.draft.matches(self)
            || !receipt.visit.watches(&self.navigation.fit_visit)
            || self.flow_bounds() != Some(receipt.viewport)
            || self.navigation.extent.get() != receipt.extent
            || self.camera_pose() != receipt.pose
            || self
                .document
                .editable()
                .is_none_or(|d| d.selected != receipt.selected)
        {
            return false;
        }
        let mut current = self.navigation.overview.current.borrow_mut();
        if current.is_some() {
            return false;
        }
        // Reserve the very same GPUI focus handle; the next frame renders
        // it again. No deferred focus acquisition or camera mutation.
        let focus = receipt.visit.focus.clone();
        *current = Some(receipt.visit);
        drop(current);
        window.focus(&focus, cx);
        true
    }

    fn overview_paint_is_current(&self, p: &Paint, window: &Window, cx: &App) -> bool {
        p.same_epoch()
            && self.overview_available(cx)
            && window.is_window_active()
            && p.visit.focus.is_rendered(window)
            && p.visit.draft.matches(self)
            && p.visit.watches(&self.navigation.fit_visit)
            && self
                .navigation
                .overview
                .current
                .borrow()
                .as_ref()
                .is_some_and(|v| Rc::ptr_eq(v, &p.visit))
            && self.flow_bounds() == Some(p.viewport)
            && self.navigation.extent.get() == p.extent
            && self.camera.scale(
                p.extent,
                (p.viewport.size.width.into(), p.viewport.size.height.into()),
            ) == p.zoom
    }

    fn begin_overview_drag(&self, p: &Paint, event: &MouseDownEvent, window: &Window, cx: &App) {
        if !p.same_epoch() {
            return;
        }
        p.visit.outline_press.set(None);
        p.visit.suppress_click_from.set(None);
        if event.modifiers != Default::default()
            || !self.overview_paint_is_current(p, window, cx)
            || !p
                .visit
                .aperture
                .get()
                .is_some_and(|b| b.contains(&event.position))
        {
            return;
        }
        let Some(map) = p.visit.bounds.get().filter(|b| b.contains(&event.position)) else {
            return;
        };
        let area = (
            f32::from(map.size.width) - 2. * PAD,
            f32::from(map.size.height) - 2. * PAD,
        );
        let Some((map_scale, _)) = overview_projection(p.extent, area) else {
            return;
        };
        let offset = self.scroll.offset();
        p.visit.outline_press.set(Some(OutlinePress {
            pointer: event.position,
            initial_offset: offset,
            last_offset: offset,
            map,
            viewport: p.viewport,
            extent: p.extent,
            map_scale,
            zoom: p.zoom,
        }));
    }

    fn move_overview_drag(
        &self,
        p: &Paint,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.update_overview_drag(
            p,
            event.position,
            event.pressed_button == Some(MouseButton::Left)
                && event.modifiers == Default::default(),
            window,
            cx,
        ) {
            cx.stop_propagation();
        }
    }

    fn update_overview_drag(
        &self,
        p: &Paint,
        position: Point<Pixels>,
        drag_allowed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !p.same_epoch() {
            return false;
        }
        let Some(mut press) = p.visit.outline_press.get() else {
            return false;
        };
        if !drag_allowed
            || !self.overview_paint_is_current(p, window, cx)
            || p.visit.bounds.get() != Some(press.map)
            || p.viewport != press.viewport
            || p.extent != press.extent
            || p.zoom != press.zoom
            || self.scroll.offset() != press.last_offset
        {
            p.visit.outline_press.set(None);
            p.visit.suppress_click_from.set(Some(press.pointer));
            return false;
        }
        let delta = position - press.pointer;
        if p.visit.suppress_click_from.get().is_none()
            && delta.x.abs().max(delta.y.abs()) < px(OUTLINE_DRAG_THRESHOLD)
        {
            return false;
        }
        p.visit.suppress_click_from.set(Some(press.pointer));
        let Some((x, y)) = overview_drag_offset(
            (press.initial_offset.x.into(), press.initial_offset.y.into()),
            (delta.x.into(), delta.y.into()),
            press.map_scale,
            press.zoom,
        ) else {
            p.visit.outline_press.set(None);
            return false;
        };
        if self.scroll_to(point(px(x), px(y)), window) {
            p.visit.revealed_focus.borrow_mut().take();
        }
        press.last_offset = self.scroll.offset();
        p.visit.outline_press.set(Some(press));
        true
    }

    fn finish_overview_drag(
        &self,
        p: &Paint,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left && p.same_epoch() {
            // Release can arrive at a new position without another move.
            // Consume the final drag delta before GPUI synthesizes a click.
            self.update_overview_drag(
                p,
                event.position,
                event.modifiers == Default::default(),
                window,
                cx,
            );
            p.visit.outline_press.set(None);
        }
    }

    fn reveal_overview_selection(&self, p: &Paint, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = p.selection.as_ref() else {
            return;
        };
        if p.visit.outline_press.get().is_some()
            || !self.overview_paint_is_current(p, window, cx)
            || !p.visit.selection.borrow().as_ref().is_some_and(|selected| {
                selected.id == selection.id && Rc::ptr_eq(&selected.epoch, &selection.epoch)
            })
            || self
                .document
                .editable()
                .and_then(|draft| draft.selected.as_ref())
                != Some(&selection.id)
        {
            return;
        }
        let bounds = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", selection.id.as_str()))
            .filter(|target| {
                target.drawn
                    && target.focus.is_rendered(window)
                    && target.node.as_ref() == Some(&selection.id)
            })
            .map(|target| target.bounds.get());
        if let Some(bounds) = bounds
            && self.reveal_camera_bounds(p.viewport, bounds, window)
            && p.visit.selection_can_take_revealed_focus(selection)
            && let Some(source) = self.fit_selection_paint(cx)
        {
            // Preserve Back for the opening selection. A different selection
            // has retired that origin; only an explicit Reveal gives its
            // current epoch a new focus handoff, never the old camera pose.
            p.visit.revealed_focus.replace(Some(Rc::new(RevealedFocus {
                selection: selection.clone(),
                source,
                pose: self.camera_pose(),
            })));
            cx.notify();
        }
    }

    fn current_revealed_overview_focus(&self, p: &Paint) -> Option<Rc<RevealedFocus>> {
        let mut pending = p.visit.revealed_focus.borrow_mut();
        let pose = self.camera_pose();
        if !pending.as_ref().is_some_and(|handoff| {
            p.selection.as_ref().is_some_and(|selected| {
                selected.id == handoff.selection.id
                    && Rc::ptr_eq(&selected.epoch, &handoff.selection.epoch)
                    && p.visit.selection_can_take_revealed_focus(selected)
            }) && handoff.source.draft.matches(self)
                && Rc::ptr_eq(&handoff.source.visit, &self.navigation.fit_visit)
                && pose.camera == handoff.pose.camera
                && (pose.offset.x - handoff.pose.offset.x).abs() <= px(0.02)
                && (pose.offset.y - handoff.pose.offset.y).abs() <= px(0.02)
        }) {
            pending.take();
        }
        pending.clone()
    }

    fn focus_revealed_overview_step(
        &self,
        p: &Paint,
        handoff: &Rc<RevealedFocus>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if p.visit.outline_press.get().is_some()
            || !self.overview_paint_is_current(p, window, cx)
            || !self.reveal_transfer_available(window, cx)
            || !self
                .current_revealed_overview_focus(p)
                .is_some_and(|current| Rc::ptr_eq(&current, handoff))
            || self
                .current_fit_selection_bounds(&handoff.source, window, cx)
                .is_none_or(|bounds| bounds.is_empty() || !p.viewport.contains(&bounds.center()))
        {
            return;
        }
        // The exact card is already visible. Do not change pan or zoom again,
        // and do not replace the selection with a newly computed target.
        self.navigation.overview.close();
        window.focus(&handoff.source.focus, cx);
        cx.notify();
    }

    fn visible_overview_selection(&self, p: &Paint, cx: &App) -> Option<FitSelectionPaint> {
        let selected = p.selection.as_ref()?;
        let source = self.fit_selection_paint(cx)?;
        if source.node != selected.id {
            return None;
        }
        let controls = self.canvas_controls.borrow();
        let bounds = controls
            .get(&format!("node-{}", source.node.as_str()))?
            .bounds
            .get();
        (!bounds.is_empty() && p.viewport.contains(&bounds.center())).then_some(source)
    }

    fn focus_visible_overview_selection(
        &self,
        p: &Paint,
        source: &FitSelectionPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if p.visit.outline_press.get().is_some()
            || !self.overview_paint_is_current(p, window, cx)
            || !self.reveal_transfer_available(window, cx)
            || self.overview_caller(p).is_some()
            || !p.selection.as_ref().is_some_and(|selected| {
                selected.id == source.node
                    && p.visit.selection.borrow().as_ref().is_some_and(|current| {
                        current.id == selected.id && Rc::ptr_eq(&current.epoch, &selected.epoch)
                    })
            })
            || self
                .current_fit_selection_bounds(source, window, cx)
                .is_none_or(|bounds| bounds.is_empty() || !p.viewport.contains(&bounds.center()))
        {
            return;
        }
        self.navigation.overview.close();
        window.focus(&source.focus, cx);
        cx.notify();
    }

    fn overview_click(
        &self,
        p: &Paint,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !p.same_epoch() {
            return;
        }
        // GPUI sends a click after a valid mouse-up. A drag already moved
        // the viewport, so do not recenter that original press on release.
        if let ClickEvent::Mouse(click) = event
            && p.visit.suppress_click_from.take() == Some(click.down.position)
        {
            return;
        }
        if let ClickEvent::Keyboard(key) = event {
            if key.button == gpui::KeyboardButton::Enter && p.visit.focus.is_focused(window) {
                self.reveal_overview_selection(p, window, cx);
            }
            return;
        }
        if event.modifiers() != Default::default() || !self.overview_paint_is_current(p, window, cx)
        {
            return;
        }
        let Some(bounds) = p
            .visit
            .bounds
            .get()
            .filter(|b| b.contains(&event.position()))
        else {
            return;
        };
        let relative = event.position() - bounds.origin - point(px(PAD), px(PAD));
        let area = (
            f32::from(bounds.size.width) - 2. * PAD,
            f32::from(bounds.size.height) - 2. * PAD,
        );
        let Some((x, y)) = overview_world((relative.x.into(), relative.y.into()), p.extent, area)
        else {
            return;
        };
        let Some((cx, cy)) = self.screen_to_world(p.viewport.center()) else {
            return;
        };
        if self.scroll_to(
            self.scroll.offset() + point(px((cx - x) * p.zoom), px((cy - y) * p.zoom)),
            window,
        ) {
            p.visit.revealed_focus.borrow_mut().take();
        }
    }

    fn overview_keys(
        &self,
        p: &Paint,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "enter"
            && event.keystroke.modifiers == gpui::Modifiers::control()
            && !event.prefer_character_input
            && p.visit.focus.is_focused(window)
        {
            if !event.is_held && !self.return_from_overview(p, window, cx) {
                if let Some(handoff) = self.current_revealed_overview_focus(p) {
                    self.focus_revealed_overview_step(p, &handoff, window, cx);
                } else if let Some(source) = self.visible_overview_selection(p, cx) {
                    self.focus_visible_overview_selection(p, &source, window, cx);
                }
            }
            // Do not turn an unavailable Return into the existing
            // unmodified Enter/Reveal action on keyboard-click synthesis.
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if p.visit.outline_press.get().is_some()
            || event.prefer_character_input
            || event.keystroke.modifiers != Default::default()
            || !p.visit.focus.is_focused(window)
            || !self.overview_paint_is_current(p, window, cx)
        {
            return;
        }
        let row = self.row_height();
        let step = px(row);
        let offset = self.scroll.offset();
        let next = match event.keystroke.key.as_str() {
            "left" => offset + point(step, px(0.)),
            "right" => offset + point(-step, px(0.)),
            "up" => offset + point(px(0.), step),
            "down" => offset + point(px(0.), -step),
            key => {
                let max = self.scroll.max_offset();
                let Some((x, y)) = overview_page_target(
                    key,
                    p.visit.draft.orientation == Orientation::Vertical,
                    (offset.x.into(), offset.y.into()),
                    (p.viewport.size.width.into(), p.viewport.size.height.into()),
                    (max.x.into(), max.y.into()),
                    row,
                ) else {
                    return;
                };
                point(px(x), px(y))
            }
        };
        if self.scroll_to(next, window) {
            p.visit.revealed_focus.borrow_mut().take();
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn capture_overview_caller(&self, window: &Window, cx: &App) -> Option<OverviewCaller> {
        let source = self.fit_selection_paint(cx)?;
        let viewport = self.flow_bounds()?;
        let bounds = self.current_fit_selection_bounds(&source, window, cx)?;
        if bounds.is_empty() || !viewport.contains(&bounds.center()) {
            return None;
        }
        let selection = Selection {
            id: source.node.clone(),
            epoch: Rc::new(()),
        };
        Some(OverviewCaller {
            source,
            selection,
            viewport,
            extent: self.navigation.extent.get(),
            pose: self.camera_pose(),
        })
    }

    fn overview_caller<'a>(&self, p: &'a Paint) -> Option<&'a OverviewCaller> {
        let caller = p.visit.caller.as_ref()?;
        let selected = p.selection.as_ref()?;
        // A zoom leaves the map open, but the place it came from is gone, even
        // when a later zoom brings the same size back.
        if !Rc::ptr_eq(&caller.source.visit, &self.navigation.fit_visit)
            || selected.id != caller.selection.id
            || !Rc::ptr_eq(&selected.epoch, &caller.selection.epoch)
            || (p.viewport != caller.viewport && {
                // Only the strip under a narrow canvas takes room from it.
                let strip = if p.visit.placement == OverviewPlacement::Bottom {
                    BOTTOM_STRIP_HEIGHT
                } else {
                    0.
                };
                caller.viewport.origin != p.viewport.origin
                    || caller.viewport.size.width != p.viewport.size.width
                    || caller.viewport.size.height != p.viewport.size.height + px(strip)
            })
            || p.extent != caller.extent
            || self.camera != caller.pose.camera
        {
            return None;
        }
        Some(caller)
    }

    fn return_from_overview(&self, p: &Paint, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(caller) = self.overview_caller(p) else {
            return false;
        };
        if p.visit.outline_press.get().is_some()
            || !self.overview_paint_is_current(p, window, cx)
            || !p.visit.selection.borrow().as_ref().is_some_and(|active| {
                active.id == caller.selection.id
                    && Rc::ptr_eq(&active.epoch, &caller.selection.epoch)
            })
            || self
                .current_fit_selection_bounds(&caller.source, window, cx)
                .is_none_or(|bounds| bounds.is_empty())
        {
            return false;
        }
        // Return exactly to the camera position that already exposed the
        // caller, not a second Fit/Reveal or an unrelated newer selection.
        self.scroll_to(caller.pose.offset, window);
        let closed_viewport = caller.viewport;
        let requested = caller.pose;
        let after_clamp = self.camera_pose();
        let pin = DraftPin::current(self);
        let visit = self.navigation.fit_visit.clone();
        let focus = caller.source.focus.clone();
        self.navigation.overview.close();
        window.focus(&focus, cx);
        if p.viewport != closed_viewport {
            // The strip's explicit dismissal restores the opening aperture.
            // Reapply the same offset only once actual full geometry exists.
            after_designer_layout(window, cx, move |s, w, c| {
                let max = s.scroll.max_offset();
                let expected = point(
                    after_clamp.offset.x.clamp(-max.x, px(0.)),
                    after_clamp.offset.y.clamp(-max.y, px(0.)),
                );
                if pin.as_ref().is_some_and(|pin| pin.matches(s))
                    && Rc::ptr_eq(&visit, &s.navigation.fit_visit)
                    && focus.is_focused(w)
                    && s.reveal_transfer_available(w, c)
                    && s.flow_bounds() == Some(closed_viewport)
                    && s.camera == requested.camera
                    && s.scroll.offset() == expected
                {
                    s.scroll_to(requested.offset, w);
                }
            });
        }
        cx.notify();
        true
    }

    fn dismiss_overview(&self, p: &Paint, window: &mut Window, cx: &mut Context<Self>) {
        let slot = &self.navigation.overview;
        let owns_escape = p.same_epoch()
            && window.is_window_active()
            && p.visit.focus.is_focused(window)
            && slot
                .current
                .borrow()
                .as_ref()
                .is_some_and(|v| Rc::ptr_eq(v, &p.visit));
        if !owns_escape {
            cx.propagate();
            return;
        }
        slot.close();
        if let Some(toggle) = slot.toggle.get().filter(|f| f.is_rendered(window)) {
            window.focus(toggle, cx);
        }
        cx.notify();
    }

    fn reveal_step_after_docking_overview(&self, visit: &Rc<Visit>, window: &mut Window, cx: &App) {
        let Some(caller) = visit.caller.as_ref() else {
            return;
        };
        let mut aperture = caller.viewport;
        aperture.size.height -= px(BOTTOM_STRIP_HEIGHT);
        if self.flow_bounds() != Some(aperture)
            || self.camera_pose() != caller.pose
            || self.navigation.extent.get() != caller.extent
            || !visit.focus.is_focused(window)
            || !self
                .navigation
                .overview
                .current
                .borrow()
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, visit))
        {
            return;
        }
        // The caller was visible before the strip was mounted. Only move
        // up by the newly covered portion, using the measured scroll limit.
        if let Some(bounds) = self.current_fit_selection_bounds(&caller.source, window, cx)
            && !bounds.is_empty()
        {
            let dy = (bounds.bottom() - aperture.bottom()).min(bounds.top() - aperture.top());
            if dy > px(0.) {
                self.scroll_to(self.scroll.offset() - point(px(0.), dy), window);
            }
        }
    }

    pub(super) fn overview_hud(
        &self,
        flow: bool,
        (width, height): (f32, f32),
        (stands, bar_height, cell): (bool, Pixels, f32),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<(Stateful<Div>, Option<Stateful<Div>>)> {
        let slot = &self.navigation.overview;
        let placement = OverviewPlacement::for_width(width, stands);
        slot.room.set(
            width >= MIN_WIDTH
                && height
                    >= if placement == OverviewPlacement::Bottom {
                        BOTTOM_STRIP_HEIGHT + BOTTOM_MIN_GRAPH
                    } else {
                        MIN_HEIGHT
                    },
        );
        if !flow || width < MIN_WIDTH || !self.overview_shows(cx) {
            slot.close();
            return None;
        }
        if slot
            .current
            .borrow()
            .as_ref()
            .is_some_and(|v| !v.draft.matches(self) || v.placement != placement)
        {
            slot.close();
        }
        let toggle = slot
            .toggle
            .get_or_init(|| cx.focus_handle().tab_stop(true))
            .clone();
        let current = slot.current.borrow().clone();
        let draft = DraftPin::current(self)?;
        let camera_visit = self.navigation.fit_visit.clone();
        let rendered_open = current.clone();
        let rendered_epoch = current
            .as_ref()
            .map(|visit| visit.paint_epoch.borrow().clone());
        let label = self
            .locale
            .label(Msg::Source("Flowchart overview", "Tổng quan lưu đồ"));
        let id = overview_element("flowchart-overview-toggle", |digest| {
            Rc::as_ptr(&draft.session).hash(digest);
            draft.revision.hash(digest);
            std::mem::discriminant(&draft.orientation).hash(digest);
            Rc::as_ptr(&camera_visit).hash(digest);
            rendered_open
                .as_ref()
                .map(|entry| ElementId::from(&entry.focus))
                .hash(digest);
            rendered_epoch.as_ref().map(Rc::as_ptr).hash(digest);
        });
        let button = button(theme, id)
            .debug_selector(|| "flowchart-overview-toggle".into())
            .track_focus(&toggle)
            .w(px(cell))
            .h(bar_height)
            .justify_center()
            .aria_label(label)
            .aria_expanded(current.is_some())
            .tooltip(commands::tip(theme, label))
            .child(Icon::Canvas.glyph(theme.ink))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !toggle.is_rendered(window)
                    || !window.is_window_active()
                    || !draft.matches(this)
                    || !Rc::ptr_eq(&camera_visit, &this.navigation.fit_visit)
                    || !this.overview_available(cx)
                {
                    return;
                }
                let slot = &this.navigation.overview;
                let mounted = slot.current.borrow().clone();
                let same = match (&rendered_open, &rendered_epoch, &mounted) {
                    (None, None, None) => true,
                    (Some(a), Some(epoch), Some(b)) => {
                        Rc::ptr_eq(a, b) && Rc::ptr_eq(epoch, &b.paint_epoch.borrow())
                    }
                    _ => false,
                };
                if !same {
                    return;
                }
                if mounted.is_some() {
                    slot.close();
                } else if let Some(draft) = DraftPin::current(this) {
                    let focus = cx.focus_handle().tab_stop(true);
                    let caller = this.capture_overview_caller(window, cx);
                    let selection = caller.as_ref().map(|caller| caller.selection.clone());
                    let visit = Rc::new(Visit {
                        placement,
                        draft,
                        camera_visit: RefCell::new(camera_visit.clone()),
                        paint_epoch: RefCell::new(Rc::new(())),
                        focus: focus.clone(),
                        bounds: Cell::new(None),
                        aperture: Cell::new(None),
                        outline_press: Cell::new(None),
                        suppress_click_from: Cell::new(None),
                        selection: RefCell::new(selection),
                        caller,
                        revealed_focus: RefCell::new(None),
                    });
                    slot.current.replace(Some(visit.clone()));
                    window.focus(&focus, cx);
                    // Also with the whole workflow in view: a long one keeps a
                    // readable size there and goes on below the edge.
                    if placement == OverviewPlacement::Bottom && visit.caller.is_some() {
                        after_designer_layout(window, cx, move |s, w, c| {
                            s.reveal_step_after_docking_overview(&visit, w, c);
                        });
                    }
                }
                if placement == OverviewPlacement::Bottom {
                    cx.on_next_frame(window, |_, _, c| c.notify());
                }
                cx.notify();
            }));
        let (map_width, map_height) = float_size(self.navigation.extent.get(), (width, height));
        let inset = if placement == OverviewPlacement::Bottom {
            None
        } else {
            current.and_then(|v| {
                self.overview_inset(
                    v,
                    label,
                    OverviewGeometry {
                        beside: stands.then_some(cell),
                        bar_height,
                        map_width,
                        map_height,
                        placement: OverviewPlacement::Floating,
                    },
                    theme,
                    cx,
                )
            })
        };
        Some((button, inset))
    }

    fn overview_inset(
        &self,
        visit: Rc<Visit>,
        label: &'static str,
        geometry: OverviewGeometry,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let OverviewGeometry {
            map_width,
            map_height,
            placement,
            ..
        } = geometry;
        let bottom_strip = placement == OverviewPlacement::Bottom;
        let draft = self.document.editable()?;
        let viewport = self.flow_bounds()?;
        let origin = self.world_to_screen((0., 0.))?;
        let extent = self.navigation.extent.get();
        let graph = self.flow_graph(draft);
        if graph.size != extent {
            return None;
        }
        let zoom = self.camera.scale(
            extent,
            (viewport.size.width.into(), viewport.size.height.into()),
        );
        let (scale, (mx, my)) =
            overview_projection(extent, (map_width - 2. * PAD, map_height - 2. * PAD))?;
        let left = PAD + mx;
        let top = PAD + my;
        let world_x = |p| (f32::from(p - origin.x) / zoom).clamp(0., extent.0);
        let world_y = |p| (f32::from(p - origin.y) / zoom).clamp(0., extent.1);
        let x = world_x(viewport.left());
        let y = world_y(viewport.top());
        let visible_w = world_x(viewport.right()) - x;
        let visible_h = world_y(viewport.bottom()) - y;
        let selected_marker = draft.selected.as_ref().and_then(|selected| {
            graph.items.iter().find_map(|item| match &item.kind {
                Kind::Node(node, _) if node.id() == selected => {
                    Some((selected, item.origin, item.size))
                }
                Kind::Block([first, ..], _) if first.id() == selected => {
                    Some((selected, item.origin, item.size))
                }
                _ => None,
            })
        });
        let selected_identity = selected_marker
            .and_then(|(id, _, _)| selected_overview_identity(draft, id, self.locale));
        let selection = {
            let mut previous = visit.selection.borrow_mut();
            match selected_marker {
                Some((id, _, _)) => {
                    if previous
                        .as_ref()
                        .is_none_or(|selection| &selection.id != id)
                    {
                        *previous = Some(Selection {
                            id: id.clone(),
                            epoch: Rc::new(()),
                        });
                    }
                }
                None => {
                    *previous = None;
                }
            }
            previous.clone()
        };
        let paint = Rc::new(Paint {
            visit: visit.clone(),
            epoch: visit.paint_epoch.borrow().clone(),
            viewport,
            extent,
            zoom,
            selection,
        });
        let key = paint.clone();
        let dismiss = paint.clone();
        let measured = visit.clone();
        let outline = visit.clone();
        let down = paint.clone();
        let moving = paint.clone();
        let released = paint.clone();
        let pointer_release = cx.listener(move |s, event, window, cx| {
            s.finish_overview_drag(&released, event, window, cx);
        });
        let pointer_move = cx.listener(move |s, event, window, cx| {
            s.move_overview_drag(&moving, event, window, cx);
        });
        let hint = self.locale.label(Msg::Source(
            "Drag the outline or use arrows to pan, Page Up/Down moves one view, Home/End jumps to an edge, Escape closes.",
            "Kéo khung hoặc dùng phím mũi tên để cuộn, Page Up/Down để cuộn một trang, Home/End đến đầu/cuối, Escape để đóng.",
        ));
        let reveal_label = self
            .locale
            .label(Msg::Source("Reveal selected step", "Hiện bước đã chọn"));
        let shortcut = self.locale.label(Msg::Source(
            "Enter on the overview reveals the selected step without changing zoom.",
            "Enter trong tổng quan sẽ hiện bước đã chọn mà không đổi thu phóng.",
        ));
        let can_return = self.overview_caller(&paint).is_some();
        let revealed = self.current_revealed_overview_focus(&paint);
        let visible = if !can_return && revealed.is_none() {
            self.visible_overview_selection(&paint, cx)
        } else {
            None
        };
        let can_continue = can_return || revealed.is_some() || visible.is_some();
        let reveal = paint.selection.as_ref().map(|selected| {
            let id = overview_element("flowchart-overview-reveal", |digest| {
                Rc::as_ptr(&selected.epoch).hash(digest);
                Rc::as_ptr(&paint.epoch).hash(digest);
                ElementId::from(&visit.focus).hash(digest);
            });
            let paint = paint.clone();
            let (visible_label, full_label) = selected_identity.as_ref().map_or_else(
                || (reveal_label.to_owned(), reveal_label.to_owned()),
                |(short, full)| {
                    let reveal = self.locale.label(Msg::Source("Reveal", "Hiện"));
                    (
                        format!("{reveal} · {short}"),
                        format!("{reveal_label} · {full}"),
                    )
                },
            );
            let tooltip = format!("{full_label} · {shortcut}");
            button(theme, id)
                .debug_selector(|| "flowchart-overview-reveal".into())
                .absolute()
                .when(bottom_strip, |control| {
                    control
                        .left(px(8.))
                        .right(px(BOTTOM_MAP_WIDTH + 12.))
                        .top(px(30.))
                })
                .when(placement == OverviewPlacement::Floating, |control| {
                    control
                        .top(px(1.))
                        .right(px(1.))
                        .left(px(if can_continue { 36. } else { 1. }))
                })
                .h(px(32.))
                .px(px(if placement == OverviewPlacement::Floating {
                    4.
                } else {
                    8.
                }))
                .occlude()
                .tab_stop(false)
                .aria_label(full_label)
                .aria_description(shortcut)
                .tooltip(commands::tip(theme, &tooltip))
                .child(div().min_w_0().truncate().child(visible_label))
                .capture_any_mouse_down(|event, window, _| {
                    if event.button == MouseButton::Left {
                        window.prevent_default();
                    }
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.modifiers() == Default::default() {
                        this.reveal_overview_selection(&paint, window, cx);
                    }
                }))
        });
        let back_label = self
            .locale
            .label(Msg::Source("Back to selected step", "Về bước đã chọn"));
        let back_help = self.locale.label(Msg::Source(
            "Ctrl+Enter returns to the original position and selected step.",
            "Ctrl+Enter trở về vị trí ban đầu và bước đã chọn.",
        ));
        let back = self.overview_caller(&paint).map(|caller| {
            let id = overview_element("flowchart-overview-back", |digest| {
                Rc::as_ptr(&caller.selection.epoch).hash(digest);
                Rc::as_ptr(&paint.epoch).hash(digest);
                ElementId::from(&visit.focus).hash(digest);
            });
            let paint = paint.clone();
            overview_continuation_button(
                theme,
                id,
                "flowchart-overview-back",
                back_label,
                back_help,
                Icon::Undo,
                geometry,
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers() == Default::default() {
                    this.return_from_overview(&paint, window, cx);
                }
            }))
        });
        let focus_help = self.locale.label(Msg::Source(
            "Ctrl+Enter focuses the revealed step without moving the canvas.",
            "Ctrl+Enter đặt tiêu điểm vào bước vừa hiện mà không di chuyển sơ đồ.",
        ));
        let focus_revealed = revealed.map(|handoff| {
            let id = overview_element("flowchart-overview-focus-revealed", |digest| {
                Rc::as_ptr(&handoff).hash(digest);
                ElementId::from(&visit.focus).hash(digest);
            });
            let label = self.locale.label(Msg::Source(
                "Focus revealed step",
                "Đặt tiêu điểm vào bước vừa hiện",
            ));
            let paint = paint.clone();
            overview_continuation_button(
                theme,
                id,
                "flowchart-overview-focus-revealed",
                label,
                focus_help,
                Icon::Canvas,
                geometry,
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers() == Default::default() {
                    this.focus_revealed_overview_step(&paint, &handoff, window, cx);
                }
            }))
        });
        let visible_help = self.locale.label(Msg::Source(
            "Ctrl+Enter focuses the visible selection without moving the canvas.",
            "Ctrl+Enter đặt tiêu điểm vào bước đang hiện mà không di chuyển sơ đồ.",
        ));
        let focus_visible = visible.map(|source| {
            let id = overview_element("flowchart-overview-focus-visible", |digest| {
                source.node.hash(digest);
                Rc::as_ptr(&paint.epoch).hash(digest);
                paint
                    .selection
                    .as_ref()
                    .map(|s| Rc::as_ptr(&s.epoch))
                    .hash(digest);
            });
            let label = self.locale.label(Msg::Source(
                "Focus visible selection",
                "Đặt tiêu điểm vào bước đang hiện",
            ));
            let paint = paint.clone();
            overview_continuation_button(
                theme,
                id,
                "flowchart-overview-focus-visible",
                label,
                visible_help,
                Icon::Canvas,
                geometry,
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers() == Default::default() {
                    this.focus_visible_overview_selection(&paint, &source, window, cx);
                }
            }))
        });
        let has_visible_focus = focus_visible.is_some();
        let mut hint = if reveal.is_some() {
            format!("{hint} {shortcut}")
        } else {
            hint.to_owned()
        };
        if can_continue {
            hint.push(' ');
            hint.push_str(if can_return {
                back_help
            } else if has_visible_focus {
                visible_help
            } else {
                focus_help
            });
        }
        if let Some((_, full)) = &selected_identity {
            hint.push_str(" · ");
            hint.push_str(full);
        }
        let passed = self.passed_arms(&graph.arms);
        let is_passed = |arm: Option<usize>| arm.is_some_and(|arm| passed[arm]);
        let marker_count = graph
            .items
            .iter()
            .filter(|item| matches!(item.kind, Kind::Node(..) | Kind::Block(..)))
            .count();
        let stride = marker_count.div_ceil(MAX_MARKERS).max(1);
        let place = move |at: (f32, f32), size: (f32, f32), least: f32| {
            Bounds::new(
                point(px(left + at.0 * scale), px(top + at.1 * scale)),
                gpui::size(
                    px((size.0 * scale).max(least)),
                    px((size.1 * scale).max(least)),
                ),
            )
        };
        let faded = |color: u32, by: f32| gpui::Hsla::from(rgb(color)).opacity(by);
        let shade = |arm| if is_passed(arm) { 0.35 } else { 1. };
        let lines = graph.segments.iter().take(2 * MAX_MARKERS).map(|line| {
            let ((x1, y1), (x2, y2)) = (line.from, line.to);
            let at = (x1.min(x2), y1.min(y2));
            let size = ((x2 - x1).abs(), (y2 - y1).abs());
            let ink = faded(theme.control_outline, shade(line.arm));
            (place(at, size, 1.), ink, 0.)
        });
        // The colours of the tiles in the cards, so a kind of step is found here too.
        let steps = graph
            .items
            .iter()
            .filter_map(|item| match item.kind {
                Kind::Node(node, _) => Some((item, Some(node))),
                Kind::Block(..) => Some((item, None)),
                _ => None,
            })
            .step_by(stride)
            .map(|(item, node)| {
                let ink = node.map_or(theme.accent, |node| {
                    theme.wire(crate::studio::node_family(node))
                });
                let ink = faded(ink, shade(item.arm));
                (place(item.origin, item.size, 2.), ink, 2.)
            });
        let mut quads: Vec<_> = lines.chain(steps).collect();
        // What the canvas does not show now lies under a veil.
        let (view_x, view_y) = (left + x * scale, top + y * scale);
        let (view_w, view_h) = (visible_w * scale, visible_h * scale);
        let whole = visible_w >= extent.0 - 1. && visible_h >= extent.1 - 1.;
        if !whole {
            let veil = faded(theme.ground, 0.72);
            let mut cover = |x: f32, y: f32, right: f32, bottom: f32| {
                let size = gpui::size(px((right - x).max(0.)), px((bottom - y).max(0.)));
                quads.push((Bounds::new(point(px(x), px(y)), size), veil, 0.));
            };
            let (right, bottom) = (view_x + view_w, view_y + view_h);
            cover(0., 0., map_width, view_y);
            cover(0., bottom, map_width, map_height);
            cover(0., view_y, view_x, bottom);
            cover(right, view_y, map_width, bottom);
        }
        let id = overview_element("flowchart-overview-map", |digest| {
            ElementId::from(&visit.focus).hash(digest);
            Rc::as_ptr(&paint.epoch).hash(digest);
            paint
                .selection
                .as_ref()
                .map(|s| Rc::as_ptr(&s.epoch))
                .hash(digest);
            for value in [
                viewport.origin.x,
                viewport.origin.y,
                viewport.size.width,
                viewport.size.height,
                px(zoom),
            ] {
                f32::from(value).to_bits().hash(digest);
            }
        });
        Some(inset_with_selection(
            div()
                .id(id)
                .debug_selector(|| "flowchart-overview-map".into())
                .relative()
                .w(px(map_width))
                .h(px(map_height))
                .flex_none()
                .occlude()
                .overflow_hidden()
                .bg(rgb(theme.workspace))
                .rounded_b(px(metrics::CONTROL_RADIUS))
                .when(!bottom_strip, |map| {
                    map.border_t_1().border_color(rgb(theme.border))
                })
                .focusable()
                .track_focus(&visit.focus)
                .tab_stop(true)
                .role(Role::Group)
                .aria_label(label)
                .aria_description(hint)
                .when(can_continue, |d| d.aria_keyshortcuts("Control+Enter"))
                .focus_visible(move |style| theme.focus_ring(style))
                .child(
                    canvas(
                        move |bounds, _, _| measured.bounds.set(Some(bounds)),
                        move |_, (), window, _| {
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        pointer_move(event, window, cx);
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        pointer_release(event, window, cx);
                                    }
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            for (at, ink, radius) in quads {
                                let at = Bounds::new(bounds.origin + at.origin, at.size);
                                window.paint_quad(gpui::fill(at, ink).corner_radii(px(radius)));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .when_some(selected_marker, |map, (_, origin, size)| {
                    // Independent of marker stride: always draw the current
                    // selected step, even in a sampled long workflow.
                    map.child(
                        div()
                            .id("flowchart-overview-selected-marker")
                            .debug_selector(|| "flowchart-overview-selected-marker".into())
                            .absolute()
                            .left(px(left + origin.0 * scale))
                            .top(px(top + origin.1 * scale))
                            .w(px((size.0 * scale).max(2.)))
                            .h(px((size.1 * scale).max(2.)))
                            .rounded_sm()
                            .bg(rgb(theme.accent))
                            .when_some(selected_identity.as_ref(), |marker, (_, full)| {
                                marker.role(Role::Label).aria_label(full.clone())
                            }),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .debug_selector(|| "flowchart-overview-aperture".into())
                        .left(px(view_x))
                        .top(px(view_y))
                        .w(px(view_w.max(1.)))
                        .h(px(view_h.max(1.)))
                        .rounded_sm()
                        .border_2()
                        .border_color(rgb(theme.accent))
                        .child(
                            canvas(
                                move |bounds, _, _| outline.aperture.set(Some(bounds)),
                                |_, (), _, _| (),
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                // While the viewport itself has focus, prevent stock step
                // edit keys from acting on an offscreen selection underneath.
                .on_action(|_: &DeleteAction, _, cx| cx.stop_propagation())
                .on_action(|_: &DuplicateAction, _, cx| cx.stop_propagation())
                .on_action(|_: &MoveEarlier, _, cx| cx.stop_propagation())
                .on_action(|_: &MoveLater, _, cx| cx.stop_propagation())
                .on_action(|_: &Undo, _, cx| cx.stop_propagation())
                .on_action(|_: &InsertAfter, _, cx| cx.stop_propagation())
                .on_action(|_: &NodeMenu, _, cx| cx.stop_propagation())
                .on_action(cx.listener(move |this, _: &Dismiss, window, cx| {
                    this.dismiss_overview(&dismiss, window, cx)
                }))
                .capture_key_down(cx.listener(move |this, event, window, cx| {
                    this.overview_keys(&key, event, window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, event, window, cx| {
                        s.begin_overview_drag(&down, event, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, event, window, cx| {
                    this.overview_click(&paint, event, window, cx)
                })),
            reveal,
            back.or(focus_revealed).or(focus_visible),
            geometry,
            label,
            theme,
        ))
    }
}

#[cfg(test)]
mod outline_drag_math_tests {
    use super::overview_drag_offset;

    #[test]
    fn positive_drag_translates_camera_offset_in_canonical_zoom() {
        assert_eq!(
            overview_drag_offset((-150., -400.), (3., 8.), 0.1, 1.5),
            Some((-195., -520.)),
        );
    }

    #[test]
    fn left_and_up_are_inverse_and_one_axis_can_stay_fixed() {
        assert_eq!(
            overview_drag_offset((-195., -520.), (-3., -8.), 0.1, 1.5),
            Some((-150., -400.)),
        );
        assert_eq!(
            overview_drag_offset((-150., -400.), (0., 8.), 0.1, 1.5),
            Some((-150., -520.)),
        );
    }

    #[test]
    fn refuses_unmeasured_or_non_finite_geometry() {
        assert!(overview_drag_offset((0., 0.), (1., 1.), 0., 1.).is_none());
        assert!(overview_drag_offset((0., 0.), (1., 1.), 1., -1.).is_none());
        assert!(overview_drag_offset((0., 0.), (f32::NAN, 1.), 1., 1.).is_none());
        assert!(overview_drag_offset((0., 0.), (2., 1.), f32::MIN_POSITIVE, f32::MAX).is_none());
    }
}

#[cfg(test)]
mod selected_overview_tests {
    use super::*;
    use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    #[gpui::test]
    fn overview_reveal_retains_camera_zoom_selection_and_focus_in_both_orientations(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../../samples/route-request.lwflow")).unwrap();
        let sample = wire["body"][0]["else"][0].clone();
        wire["body"][0]["else"] = Value::Array(
            (0..35)
                .map(|i| {
                    let mut step = sample.clone();
                    step["id"] = json!(format!("overview_reveal_{i:02}"));
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: editable Overview fixture");
        };
        cx.simulate_resize(size(px(1640.), px(900.)));
        studio.update_in(cx, |s, w, c| {
            w.activate_window();
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(cx);
        const SELECTED: &str = "overview_reveal_34";
        for (keys, keyboard) in [("alt-1 end ctrl-0", false), ("alt-4 end ctrl-0", true)] {
            studio.update(cx, |s, c| {
                s.locale = if keyboard { Locale::Vi } else { Locale::En };
                s.apply_theme(keyboard, c);
                c.notify();
            });
            cx.simulate_keystrokes(keys);
            draw(cx);
            let toggle = cx
                .debug_bounds("flowchart-overview-toggle")
                .expect("wide Overview");
            cx.simulate_click(toggle.center(), Default::default());
            draw(cx);
            let map = cx
                .debug_bounds("flowchart-overview-map")
                .expect("mounted Overview map");
            let marker = cx
                .debug_bounds("flowchart-overview-selected-marker")
                .expect("selected step marker");
            let reveal = cx
                .debug_bounds("flowchart-overview-reveal")
                .expect("visible Reveal selection");
            assert!(map.contains(&marker.center()) && reveal.bottom() < map.top());
            cx.simulate_keystrokes("home");
            draw(cx);
            let (paint, wire, history, camera, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let visit = s.navigation.overview.current.borrow().clone().unwrap();
                let viewport = s.flow_bounds().unwrap();
                let extent = s.navigation.extent.get();
                let zoom = s.camera.scale(
                    extent,
                    (viewport.size.width.into(), viewport.size.height.into()),
                );
                let target = &s.canvas_controls.borrow()[&format!("node-{SELECTED}")];
                assert!(visit.focus.is_focused(w));
                assert_eq!(d.selected.as_ref().unwrap().as_str(), SELECTED);
                assert!(!viewport.contains(&target.bounds.get().center()));
                let selection = visit.selection.borrow().clone();
                let epoch = visit.paint_epoch.borrow().clone();
                (
                    Paint {
                        visit,
                        epoch,
                        viewport,
                        extent,
                        zoom,
                        selection,
                    },
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    s.camera,
                    s.scroll.offset(),
                )
            });
            if keyboard {
                let enter = Keystroke::parse("enter").unwrap();
                cx.simulate_event(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), before);
                cx.simulate_event(KeyUpEvent { keystroke: enter });
            } else {
                cx.simulate_click(reveal.center(), Default::default());
            }
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let node = &s.canvas_controls.borrow()[&format!("node-{SELECTED}")];
                assert_ne!(s.scroll.offset(), before);
                assert!(s.scroll.bounds().contains(&node.bounds.get().center()));
                assert!(paint.visit.focus.is_focused(w));
                assert!(s.camera == camera);
                assert_eq!(d.selected.as_ref().unwrap().as_str(), SELECTED);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(cx.debug_bounds("flowchart-overview-map").is_none());
            let toggle = cx.debug_bounds("flowchart-overview-toggle").unwrap();
            cx.simulate_click(toggle.center(), Default::default());
            draw(cx);
            cx.simulate_keystrokes("home");
            draw(cx);
            // Inject the retired receipt after the same selection has a new
            // mounted map; this is not a claim of a native stale event replay.
            let stale_offset = studio.read_with(cx, |s, _| s.scroll.offset());
            studio.update_in(cx, |s, w, c| s.reveal_overview_selection(&paint, w, c));
            assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), stale_offset);
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "overview_return_test.rs"]
mod return_tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "overview_identity_test.rs"]
mod identity_tests;

#[cfg(test)]
mod size_tests {
    use super::*;

    #[std::prelude::v1::test]
    fn a_long_line_gets_a_wide_map_and_a_small_canvas_a_fixed_one() {
        let canvas = (1300., 1000.);
        let long = float_size((4000., 300.), canvas);
        assert!(long.0 > 600. && long.1 < 80., "{long:?}");
        let tall = float_size((400., 3000.), canvas);
        assert_eq!(tall, (FLOAT_LEAST.0, FLOAT_MOST.1));
        assert_eq!(float_size((4000., 300.), (700., 640.)), FLOAT);
    }
}
