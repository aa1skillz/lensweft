use super::*;
use crate::catalog::Msg;
use gpui::{DispatchPhase, PinchEvent, TouchPhase};
use lensweft_editor::BranchStep;
use std::{
    cell::OnceCell,
    collections::{HashSet, hash_map::RandomState},
    hash::{BuildHasher, Hash, Hasher},
    sync::LazyLock,
};

#[path = "camera/branch_caller.rs"]
mod branch_caller;
pub(super) use branch_caller::BranchCaller;
#[path = "camera/branch_entry.rs"]
mod branch_entry;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "camera/focus_selected_test.rs"]
mod focus_selected_tests;
#[path = "camera/footer.rs"]
mod footer;
#[path = "camera/node_navigation.rs"]
mod node_navigation;
#[path = "camera/overview.rs"]
mod overview;
pub(super) use overview::OverviewSearchReturn;
#[path = "camera/parent_reveal.rs"]
mod parent_reveal;
#[path = "camera/resize_focus.rs"]
mod resize_focus;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "camera/resize_focus_test.rs"]
mod resize_focus_tests;
#[path = "camera/reveal_journey.rs"]
mod reveal_journey;
#[path = "camera/sideways.rs"]
mod sideways;
pub(super) use sideways::Layout;

// GPUI delivers the first callback before layout. The following
// frame can consume geometry measured for the new aperture.
pub(super) fn after_designer_layout(
    w: &mut Window,
    cx: &Context<Studio>,
    action: impl FnOnce(&mut Studio, &mut Window, &mut Context<Studio>) + 'static,
) {
    cx.on_next_frame(w, move |_, w, c| c.on_next_frame(w, action));
}

const MIN: f32 = 0.4;
const READABLE_FIT_MIN: f32 = 0.75;
const MAX: f32 = 2.;

pub(super) const ZOOM: Msg = Msg::Source("Zoom", "Thu phóng");

/// The canvas on its way to a step, so the eye can go along.
struct Glide {
    from: Point<Pixels>,
    to: Point<Pixels>,
    /// Where it was left. Anything else means that somebody moved the canvas.
    at: Point<Pixels>,
    began: std::time::Instant,
}

const GLIDE: f32 = 0.2;

fn bounded_zoom(target: f32) -> f32 {
    (target * 100.).round().clamp(MIN * 100., MAX * 100.) / 100.
}

// Fit follows the measured viewport across docking, orientation and resize.
// Manual zoom keeps the scroll handle as the sole pan state.
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Camera {
    #[default]
    Actual,
    Manual(f32),
    Fit,
}

impl Camera {
    pub(super) fn scale(self, graph: (f32, f32), viewport: (f32, f32)) -> f32 {
        match self {
            Self::Actual => 1.,
            Self::Manual(s) => s.clamp(MIN, MAX),
            Self::Fit => (viewport.0 / graph.0)
                .min(viewport.1 / graph.1)
                .clamp(READABLE_FIT_MIN, 1.),
        }
    }
}

impl Shell {
    /// The row of the controls, with the room under it. The workflow keeps
    /// clear of it, also when it lies below Properties: so no panel that opens
    /// or closes makes the steps larger or smaller.
    pub(super) fn canvas_bar(&self) -> f32 {
        metrics::BUTTON.max(self.line + 4.) + footer::VERTICAL_SPACE
    }

    pub(super) fn camera_footer_gap(&self) -> Pixels {
        // At the smallest docked width, tighten the gaps to keep the full
        // Layout and zoom controls within the canvas at their normal sizes.
        if self.layout.panel(Side::Right).mode == Mode::Docked && self.layout.canvas.w < 160 {
            px(0.)
        } else {
            px(footer::GAP)
        }
    }

    pub(super) fn graph_viewport(&self) -> (f32, f32) {
        let rect = self.layout.canvas;
        (
            rect.w.max(0) as f32,
            (rect.h as f32 - self.canvas_bar()).max(0.),
        )
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) layout: RefCell<Option<Rc<sideways::Layout>>>,
    #[cfg(test)]
    pub(super) layouts: Cell<usize>,
    #[cfg(test)]
    pub(super) cards: Cell<usize>,
    /// Fit has a button of its own. The zoom menu leaves it out then.
    pub(super) fit_button: Cell<bool>,
    pub(super) extent: Cell<(f32, f32)>,
    /// Extra canvas at the edges for a turn about the chosen card.
    pub(super) direction_margin: [f32; 4],
    space: bool,
    pan: Option<Pan>,
    pinch: Option<PinchZoom>,
    edge: Option<Point<Pixels>>,
    scheduled: bool,
    fit_visit: Rc<()>,
    pub(super) layout_reveal: Option<Rc<FitSelectionPaint>>,
    reveal_journey: Option<reveal_journey::Journey>,
    glide: Option<Glide>,
    resize_focus: Option<Rc<resize_focus::ResizeFocus>>,
    branch_caller: Option<Rc<BranchCaller>>,
    overview: overview::Slot,
    parent_reveal: parent_reveal::Slot,
    fit_return: RefCell<Option<Rc<FitReturn>>>,
    local_fit_feedback: RefCell<Option<LocalFitFeedback>>,
    focus_camera_return: RefCell<Option<Rc<FocusCameraReturn>>>,
    retired_fit_return: RefCell<Option<FocusHandle>>,
    zoom_out: OnceCell<FocusHandle>,
    zoom_reset: OnceCell<FocusHandle>,
    compact_continuation: OnceCell<FocusHandle>,
    zoom_in: OnceCell<FocusHandle>,
    /// How wide the rows are, as painted last. None: the steps are not in rows.
    pub(super) rows: Cell<Option<f32>>,
    /// Width available to a single vertical lane beside the right dock.
    pub(super) dock_lane: Cell<Option<f32>>,
    /// The part of the canvas behind its controls: at the right, or below.
    pub(super) edges: Cell<(f32, f32)>,
    /// The bounds of those controls, as painted last.
    pub(super) buttons: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// While a run waits at a step, the flowchart lies where that step says.
    pub(super) held: Cell<Option<Pose>>,
    pub(super) rooms: RefCell<Vec<crate::graph::Room>>,
    /// Where the canvas goes back to.
    before_held: Cell<Option<Point<Pixels>>>,
}

/// Where the start of the flowchart is, from the corner of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub(super) start: (f32, f32),
    pub(super) zoom: f32,
}

struct Pan {
    button: MouseButton,
    start: Point<Pixels>,
    original: Point<Pixels>,
}

struct PinchZoom {
    draft: DraftPin,
    original_camera: Camera,
    original_offset: Point<Pixels>,
    initial_zoom: f32,
    relative_scale: f32,
    changed: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct CameraPose {
    camera: Camera,
    offset: Point<Pixels>,
}

struct FocusCameraReturn {
    draft: DraftPin,
    selected: Option<Id>,
    aperture: Bounds<Pixels>,
    extent: (f32, f32),
    before: CameraPose,
}

#[derive(Clone, Copy)]
enum LocalFitKind {
    Selection,
    Block,
}

struct LocalFitFeedback {
    draft: DraftPin,
    visit: Rc<()>,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    pose: CameraPose,
    kind: LocalFitKind,
    partial: bool,
}

impl LocalFitKind {
    fn feedback(self, partial: bool) -> Msg {
        match (self, partial) {
            (Self::Selection, false) => Msg::Source(
                "Selection fits at a readable size",
                "Bước đã chọn vừa khung ở cỡ dễ đọc",
            ),
            (Self::Block, false) => Msg::Source(
                "Current block fits at a readable size",
                "Nhánh hiện tại vừa khung ở cỡ dễ đọc",
            ),
            (Self::Selection, true) => Msg::Source(
                "Selection too large to show whole at a readable size. Open Overview to see all of it.",
                "Bước đã chọn quá lớn để hiện trọn ở cỡ dễ đọc. Mở Tổng quan để xem toàn bộ.",
            ),
            (Self::Block, true) => Msg::Source(
                "Block too large to fit at a readable size. Showing the selected step. Open Overview to see all of it.",
                "Nhánh quá lớn để hiện trọn ở cỡ dễ đọc. Đang hiện bước đã chọn. Mở Tổng quan để xem toàn bộ.",
            ),
        }
    }
}

pub(super) struct FitReturn {
    draft: DraftPin,
    visit: Rc<()>,
    viewport: Bounds<Pixels>,
    extent: (f32, f32),
    before: CameraPose,
    fitted: CameraPose,
    focus: FocusHandle,
}

pub(super) struct FitSelectionPaint {
    draft: DraftPin,
    visit: Rc<()>,
    node: Id,
    focus: FocusHandle,
}

struct FitBlockPaint {
    source: Rc<FitSelectionPaint>,
    scope: Vec<BranchStep>,
}

fn containing_block<'a>(draft: &'a Draft, scope: &[BranchStep]) -> Option<Sequence<'a>> {
    if scope.is_empty() {
        return None;
    }
    let mut sequence = draft.root();
    for step in scope {
        let body = sequence
            .nodes
            .iter()
            .find(|node| node.id() == &step.parent)?
            .branch(step.branch)?;
        sequence = sequence.branch(&step.parent, step.branch, body);
    }
    (sequence.nodes.len() > 1).then_some(sequence)
}

fn block_members<'a>(nodes: &'a [Node], output: &mut HashSet<&'a Id>) {
    for node in nodes {
        output.insert(node.id());
        for (_, nodes) in node.arms() {
            block_members(nodes, output);
        }
    }
}

pub(super) fn edge_speed(distance: Pixels) -> Pixels {
    px((metrics::BUTTON - f32::from(distance)).max(0.) * 0.375)
}

/// Advance one measured page while retaining visible context, or reveal an
/// exact extent endpoint. The other camera axis does not participate.
fn page_camera_axis(key: &str, current: f32, span: f32, maximum: f32, row: f32) -> Option<f32> {
    if ![current, span, maximum, row]
        .into_iter()
        .all(f32::is_finite)
        || span <= 0.
        || maximum < 0.
        || row <= 0.
    {
        return None;
    }
    let page = (span - 2. * row).max(row);
    let next = match key {
        "pageup" => current + page,
        "pagedown" => current - page,
        "home" => 0.,
        "end" => -maximum,
        _ => return None,
    };
    Some(next.clamp(-maximum, 0.))
}

pub(super) struct InsertEditPoint {
    key: String,
    center: Point<Pixels>,
    viewport: Bounds<Pixels>,
    offset: Point<Pixels>,
    camera: Camera,
    /// The place was out of sight, so there is nothing to keep still.
    away: bool,
}

impl Studio {
    pub(super) fn capture_insert_edit_point(
        &self,
        target: &Target,
        window: &Window,
    ) -> Option<InsertEditPoint> {
        let viewport = self.flow_bounds()?;
        let key = target.key();
        let controls = self.canvas_controls.borrow();
        let gap = controls.get(&key)?;
        let bounds = gap.bounds.get();
        let away = !gap.drawn
            || !gap.focus.is_rendered(window)
            || bounds.is_empty()
            || !viewport.contains(&bounds.center());
        Some(InsertEditPoint {
            away,
            key,
            center: bounds.center(),
            viewport,
            offset: self.scroll.offset(),
            camera: self.camera,
        })
    }

    pub(super) fn finish_insert_edit_point(
        &self,
        anchor: InsertEditPoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if anchor.away {
            self.show_chosen_step(window, cx);
            return;
        }
        let Some((pin, id, focus)) = DraftPin::current(self)
            .zip(
                self.document
                    .editable()
                    .and_then(|draft| draft.selected.clone()),
            )
            .zip(window.focused(cx))
            .map(|((pin, id), focus)| (pin, id, focus))
        else {
            return;
        };
        cx.on_next_frame(window, move |studio, window, cx| {
            if !pin.matches(studio)
                || studio.blocked(cx)
                || !window.is_window_active()
                || !focus.is_rendered(window)
                || !focus.is_focused(window)
                || studio.flow_bounds() != Some(anchor.viewport)
                || studio.scroll.offset() != anchor.offset
                || studio.camera != anchor.camera
                || studio
                    .document
                    .editable()
                    .and_then(|draft| draft.selected.as_ref())
                    != Some(&id)
            {
                return;
            }

            let controls = studio.canvas_controls.borrow();
            let (Some(gap), Some(inserted)) = (
                controls.get(&anchor.key),
                controls.get(&format!("node-{}", id.as_str())),
            ) else {
                return;
            };
            let (g, i) = (gap.bounds.get(), inserted.bounds.get());
            if !gap.drawn || !inserted.drawn || g.is_empty() || i.is_empty() {
                return;
            }
            // Preserve the same structural gap at its old position where possible.
            // A near-edge insertion may require a small pan to show both controls.
            let wanted = anchor.center - g.center();
            let nudge =
                |wanted: Pixels, view_lo: Pixels, view_hi: Pixels, lo: Pixels, hi: Pixels| {
                    let (min, max) = (view_lo - lo, view_hi - hi);
                    if min <= max {
                        wanted.clamp(min, max)
                    } else {
                        wanted
                    }
                };
            let delta = point(
                nudge(
                    wanted.x,
                    anchor.viewport.left(),
                    anchor.viewport.right(),
                    g.left().min(i.left()),
                    g.right().max(i.right()),
                ),
                nudge(
                    wanted.y,
                    anchor.viewport.top(),
                    anchor.viewport.bottom(),
                    g.top().min(i.top()),
                    g.bottom().max(i.bottom()),
                ),
            );
            drop(controls);
            studio.scroll_to(anchor.offset + delta, window);
        });
    }
}

pub(super) struct DeleteEditPoint {
    center: Point<Pixels>,
    viewport: Bounds<Pixels>,
    offset: Point<Pixels>,
    camera: Camera,
    scope: Vec<BranchStep>,
}

impl Studio {
    pub(super) fn capture_delete_edit_point(&self, window: &Window) -> Option<DeleteEditPoint> {
        let viewport = self.flow_bounds()?;
        let draft = self.document.editable()?;
        let selected = draft.selected.as_ref()?;
        let controls = self.canvas_controls.borrow();
        let card = controls.get(&format!("node-{}", selected.as_str()))?;
        let bounds = card.bounds.get();
        if !card.drawn
            || !card.focus.is_rendered(window)
            || bounds.is_empty()
            || !viewport.contains(&bounds.center())
        {
            return None;
        }
        Some(DeleteEditPoint {
            center: bounds.center(),
            viewport,
            offset: self.scroll.offset(),
            camera: self.camera,
            scope: draft.sequence_edge(selected, false)?.scope,
        })
    }

    pub(super) fn focus_delete_survivor(
        &self,
        anchor: DeleteEditPoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let draft = self.document.editable()?;
        let survivor = draft.selected.as_ref()?.clone();
        if draft.sequence_edge(&survivor, false)?.scope != anchor.scope {
            return None;
        }
        let pin = DraftPin::current(self)?;
        let focus = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", survivor.as_str()))?
            .focus
            .clone();
        window.focus(&focus, cx);
        cx.on_next_frame(window, move |studio, window, _| {
            if !pin.matches(studio)
                || !window.is_window_active()
                || !focus.is_focused(window)
                || !focus.is_rendered(window)
                || studio.flow_bounds() != Some(anchor.viewport)
                || studio.scroll.offset() != anchor.offset
                || studio.camera != anchor.camera
                || studio
                    .document
                    .editable()
                    .and_then(|draft| draft.selected.as_ref())
                    != Some(&survivor)
            {
                return;
            }
            let center = {
                let controls = studio.canvas_controls.borrow();
                let Some(card) = controls.get(&format!("node-{}", survivor.as_str())) else {
                    return;
                };
                let bounds = card.bounds.get();
                if !card.drawn || card.focus != focus || bounds.is_empty() {
                    return;
                }
                bounds.center()
            };
            studio.scroll_to(anchor.offset + (anchor.center - center), window);
        });
        Some(())
    }
}

impl Studio {
    /// The canvas lies at `pose` until the run goes on without a stop.
    pub(super) fn hold_canvas(&self, pose: Option<Pose>, rooms: Vec<crate::graph::Room>) {
        let nav = &self.navigation;
        if pose.is_some() && nav.held.get().is_none() {
            nav.before_held.set(Some(self.scroll.offset()));
        }
        nav.held.set(pose);
        *nav.rooms.borrow_mut() = rooms;
    }

    /// All around the flowchart there is a whole canvas of ground while it is
    /// held, so that each step can come to the same place.
    pub(super) fn held_ground(&self, (width, height): (f32, f32)) -> Option<(Pose, (f32, f32))> {
        if self.in_memory.is_none() {
            self.hold_canvas(None, Vec::new());
        }
        let Some(pose) = self.navigation.held.get() else {
            if let Some(offset) = self.navigation.before_held.take() {
                self.scroll.set_offset(offset);
            }
            return None;
        };
        let offset = (pose.start.0 - width, pose.start.1 - height);
        self.scroll.set_offset(point(px(offset.0), px(offset.1)));
        Some((pose, (width, height)))
    }

    /// Where a step has to be to be seen, clear of the footer.
    pub(super) fn clear_view(&self) -> Bounds<Pixels> {
        let mut bounds = self.scroll.bounds();
        let (right, under) = self.navigation.edges.get();
        bounds.size.width = (bounds.size.width - px(right)).max(px(0.));
        bounds.size.height = (bounds.size.height - px(under)).max(px(0.));
        bounds
    }

    pub(super) fn over_buttons(&self, position: Point<Pixels>) -> bool {
        self.navigation
            .buttons
            .get()
            .is_some_and(|bounds| bounds.contains(&position))
    }

    pub(crate) fn flow_bounds(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.clear_view();
        (self.document.editable()?.view == View::Flowchart
            && bounds.size.width > px(0.)
            && bounds.size.height > px(0.))
        .then_some(bounds)
    }

    // Window DIP, including the centered margins of the flex child in flowchart().
    pub(super) fn world_to_screen(&self, world: (f32, f32)) -> Option<Point<Pixels>> {
        let b = self.flow_bounds()?;
        if let Some(Pose { start, zoom }) = self.navigation.held.get() {
            let at = (start.0 + world.0 * zoom, start.1 + world.1 * zoom);
            return Some(b.origin + point(px(at.0), px(at.1)));
        }
        let extent = self.navigation.extent.get();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let z = self.camera.scale(extent, (w, h));
        Some(
            b.origin
                + self.scroll.offset()
                + point(
                    px((w - extent.0 * z).max(0.) / 2. + world.0 * z),
                    px((h - extent.1 * z).max(0.) / 2. + world.1 * z),
                ),
        )
    }

    pub(super) fn screen_to_world(&self, screen: Point<Pixels>) -> Option<(f32, f32)> {
        let b = self.flow_bounds()?;
        if !b.contains(&screen) {
            return None;
        }
        let z = self.camera.scale(
            self.navigation.extent.get(),
            (b.size.width.into(), b.size.height.into()),
        );
        let p = screen - self.world_to_screen((0., 0.))?;
        Some((f32::from(p.x) / z, f32::from(p.y) / z))
    }

    fn navigable(&self, cx: &App) -> bool {
        // The pointer listeners sit on the window, above any dialog's occlusion.
        !self.blocked(cx)
            && !self.variables_over_workbench()
            && self.workbench.drawer.is_none()
            && self.workbench.drag.is_none()
            && self.flow_bounds().is_some()
    }

    pub(super) fn retire_focus_camera_return(&self) {
        self.navigation.focus_camera_return.borrow_mut().take();
    }

    pub(super) fn begin_focus_camera_return(&self, w: &Window, cx: &App) {
        self.retire_focus_camera_return();
        if !self.reveal_transfer_available(w, cx)
            || !self.camera_local_fit_available(cx)
            || matches!(self.camera, Camera::Fit)
        {
            return;
        }
        let Some((draft, aperture)) = DraftPin::current(self).zip(self.flow_bounds()) else {
            return;
        };
        if self.solved_focus_camera_aperture(w, cx) != aperture {
            return;
        }
        let selected = self.document.editable().and_then(|d| d.selected.clone());
        self.navigation
            .focus_camera_return
            .replace(Some(Rc::new(FocusCameraReturn {
                draft,
                selected,
                aperture,
                extent: self.navigation.extent.get(),
                before: self.camera_pose(),
            })));
    }

    fn solved_focus_camera_aperture(&self, w: &Window, cx: &App) -> Bounds<Pixels> {
        let shell = self.measure_shell(w, cx.text_scale_factor());
        let (width, height) = self.graph_viewport_with_overview(&shell);
        let canvas = shell.layout.canvas;
        Bounds::new(
            point(px(canvas.x as f32), px(canvas.y as f32)),
            size(px(width), px(height)),
        )
    }

    fn focus_camera_return_matches(&self, paint: &FocusCameraReturn, w: &Window, cx: &App) -> bool {
        self.reveal_transfer_available(w, cx)
            && self.camera_local_fit_available(cx)
            && paint.draft.matches(self)
            && self.document.editable().and_then(|d| d.selected.as_ref()) == paint.selected.as_ref()
            && self.navigation.extent.get() == paint.extent
            && self.camera == paint.before.camera
    }

    pub(super) fn finish_focus_camera_return(&self, w: &mut Window, cx: &App) {
        let Some(paint) = self.navigation.focus_camera_return.borrow_mut().take() else {
            return;
        };
        let expanded = self.flow_bounds().is_some_and(|area| {
            area.size.width > paint.aperture.size.width
                || area.size.height > paint.aperture.size.height
        });
        let max = self.scroll.max_offset();
        let offset = paint.before.offset;
        let clamped = point(
            offset.x.clamp(-max.x, px(0.)),
            offset.y.clamp(-max.y, px(0.)),
        );
        let exit = self.camera_pose();
        // Only undo the genuine viewport clamp. Never roll back a newer
        // camera move, and leave responsive Fit to compute its own scale.
        if !expanded
            || !self.focus_camera_return_matches(&paint, w, cx)
            || clamped == offset
            || (exit.offset.x - clamped.x).abs() > px(0.02)
            || (exit.offset.y - clamped.y).abs() > px(0.02)
        {
            return;
        }
        if self.solved_focus_camera_aperture(w, cx) == paint.aperture {
            // Write to the native scroll handle, not scroll_to: the latter
            // would clamp against the exiting, wider Focus aperture again.
            // Normal layout will measure exactly the same solved aperture
            // that the opening measurement already verified.
            self.scroll.set_offset(offset);
            w.refresh();
        }
    }

    pub(super) fn cancel_navigation(&mut self) -> bool {
        // View switches and other navigation retire the old HUD visit,
        // even if the same draft/selection/orientation are then restored.
        self.navigation.fit_visit = Rc::new(());
        self.navigation.reveal_journey = None;
        self.navigation.resize_focus = None;
        self.retire_branch_caller();
        self.navigation.overview.close();
        self.navigation.parent_reveal.retire();
        self.retire_fit_return();
        self.library_pressed = false;
        self.reorder = None;
        self.navigation.space = false;
        self.navigation.edge = None;
        let canceled_pinch = self.cancel_pinch();
        if let Some(pan) = self.navigation.pan.take() {
            self.scroll.set_offset(pan.original);
            return true;
        }
        canceled_pinch
    }

    fn cancel_pinch(&mut self) -> bool {
        let Some(pinch) = self.navigation.pinch.take() else {
            return false;
        };
        if !pinch.draft.matches(self) || self.flow_bounds().is_none() {
            return false;
        }
        if pinch.changed {
            self.camera = pinch.original_camera;
            self.scroll.set_offset(pinch.original_offset);
        }
        true
    }

    pub(super) fn space_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        // The shared key capture also receives events in Steps view.
        if self.navigate_nodes(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if e.keystroke.key == "space"
            && e.keystroke.modifiers == Default::default()
            && !e.is_held
            && self.navigable(cx)
            && (self.focus.is_focused(w)
                || self.camera_focus.contains_focused(w, cx)
                || self
                    .canvas_controls
                    .borrow()
                    .values()
                    .any(|item| item.focus.is_focused(w)))
        {
            self.navigation.space = true;
        }
    }

    pub(super) fn space_up(&mut self, e: &gpui::KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if e.keystroke.key == "space" {
            self.navigation.space = false;
        }
    }

    pub(super) fn pan_start(
        &mut self,
        e: &gpui::MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.navigation.overview.contains(e.position) || self.over_buttons(e.position))
            && self.navigation.pan.is_none()
        {
            return;
        }
        if self.navigation.pan.is_some() {
            self.cancel_navigation();
            cx.notify();
            return;
        }
        if (e.button == MouseButton::Middle
            || (self.navigation.space && e.button == MouseButton::Left))
            && !cx.has_active_drag()
            && self.navigable(cx)
            && self.scroll.bounds().contains(&e.position)
        {
            self.retire_fit_return();
            w.focus(&self.focus, cx);
            self.navigation.pan = Some(Pan {
                button: e.button,
                start: e.position,
                original: self.scroll.offset(),
            });
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    fn scroll_to(&self, p: Point<Pixels>, w: &mut Window) -> bool {
        let max = self.scroll.max_offset();
        let next = point(p.x.clamp(-max.x, px(0.)), p.y.clamp(-max.y, px(0.)));
        if self.scroll.offset() == next {
            return false;
        }
        self.retire_focus_camera_return();
        self.retire_fit_return();
        self.scroll.set_offset(next);
        w.refresh();
        true
    }

    /// A compact pointer-visible route to the next hidden boundary. This is
    /// camera steering only, and leaves the orthogonal axis, selection and
    /// manual zoom alone. The wide workspace retains normal camera controls.
    pub(super) fn compact_flow_continuation(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let width = shell.layout.canvas.w;
        if !(470..720).contains(&width)
            || self.blocked(cx)
            || self.workbench.drawer.is_some()
            || !self
                .document
                .editable()
                .is_some_and(|d| d.view == View::Flowchart)
            || self.navigation.overview.is_open()
        {
            return None;
        }
        let draft = Rc::new(DraftPin::current(self)?);
        let viewport = self.graph_viewport_with_overview(shell);
        let extent = self.navigation.extent.get();
        let scale = self.camera.scale(extent, viewport);
        let vertical = self.flow_goes_down(draft.orientation);
        let overflow = if vertical {
            extent.1 * scale - viewport.1
        } else {
            extent.0 * scale - viewport.0
        };
        if overflow <= 1. {
            return None;
        }
        let offset = self.scroll.offset();
        let axis = if vertical { offset.y } else { offset.x };
        // Extent is from the current graph layout, not a previous document's
        // ScrollHandle measurements during the first prepaint.
        let maximum = self.scroll.max_offset();
        let maximum = if vertical { maximum.y } else { maximum.x };
        let at_end = maximum > px(1.) && (axis + maximum).abs() <= px(1.);
        let (label, short, symbol) = if at_end {
            (
                self.locale.label(Msg::Source(
                    "Scroll to workflow start",
                    "Cuộn đến đầu quy trình",
                )),
                self.locale.label(Msg::Source("Start", "Đầu")),
                if vertical { "↑" } else { "←" },
            )
        } else {
            (
                self.locale.label(Msg::Source(
                    "Scroll to workflow end",
                    "Cuộn đến cuối quy trình",
                )),
                self.locale.label(Msg::Source("End", "Cuối")),
                if vertical { "↓" } else { "→" },
            )
        };
        let visit = self.navigation.fit_visit.clone();
        let pose = self.camera_pose();
        let focus = self
            .navigation
            .compact_continuation
            .get_or_init(|| cx.focus_handle().tab_stop(true))
            .clone();
        let invoke = move |studio: &mut Self, w: &mut Window, c: &mut Context<Self>| {
            if !w.is_window_active()
                || !draft.matches(studio)
                || !Rc::ptr_eq(&visit, &studio.navigation.fit_visit)
                || studio.camera_pose() != pose
                || !studio.camera_local_fit_available(c)
                || studio.navigation.pinch.is_some()
                || studio.navigation.overview.is_open()
                || studio.navigation.space
                || studio.reorder.is_some()
                || !focus.is_rendered(w)
            {
                return;
            }
            let Some(viewport) = studio.flow_bounds() else {
                return;
            };
            let max = studio.scroll.max_offset();
            let (current, span, maximum) = if vertical {
                (pose.offset.y, viewport.size.height, max.y)
            } else {
                (pose.offset.x, viewport.size.width, max.x)
            };
            if let Some(axis) = page_camera_axis(
                if at_end { "home" } else { "end" },
                current.into(),
                span.into(),
                maximum.into(),
                studio.row_height(),
            ) {
                let next = if vertical {
                    point(pose.offset.x, px(axis))
                } else {
                    point(px(axis), pose.offset.y)
                };
                if studio.scroll_to(next, w) {
                    c.notify();
                }
            }
        };
        Some(
            button(theme, "compact-flow-continuation")
                .debug_selector(|| "compact-flow-continuation".into())
                .track_focus(self.navigation.compact_continuation.get().unwrap())
                .key_context("ActivateChoice")
                .on_action(cx.listener({
                    let invoke = invoke.clone();
                    move |studio, _: &ActivateChoice, w, c| invoke(studio, w, c)
                }))
                .on_click(cx.listener(move |studio, _, w, c| invoke(studio, w, c)))
                .ml_auto()
                .flex_none()
                .min_w(px(64.))
                .h(px(shell.control()))
                .gap_1()
                .px_2()
                .aria_label(label)
                .tooltip(commands::tip(theme, label))
                .capture_any_mouse_down(|event, w, _| {
                    if event.button == MouseButton::Left {
                        w.prevent_default();
                    }
                })
                .child(short)
                .child(symbol),
        )
    }

    // Only the percentage button owns these keys. Leave the root capture
    // route to node navigation and the adjacent Layout trigger to its menu.
    fn pan_from_zoom(
        &self,
        draft: &DraftPin,
        visit: &Rc<()>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !matches!(
            key,
            "left" | "right" | "up" | "down" | "pageup" | "pagedown" | "home" | "end"
        ) {
            return;
        }
        if event.keystroke.modifiers != Default::default()
            || event.prefer_character_input
            || !window.is_window_active()
            || !self
                .navigation
                .zoom_reset
                .get()
                .is_some_and(|focus| focus.is_focused(window) && focus.is_rendered(window))
            || !Rc::ptr_eq(visit, &self.navigation.fit_visit)
            || !draft.matches(self)
            || !self.navigable(cx)
            || self.navigation.space
            || self.navigation.pan.is_some()
            || self.navigation.pinch.is_some()
            || self.reorder.is_some()
            || self.library_pressed
            || cx.has_active_drag()
            || self.debugger.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
        {
            return;
        }
        let previous = self.scroll.offset();
        let step = px(self.row_height());
        let next = match key {
            "left" => previous + point(step, px(0.)),
            "right" => previous + point(-step, px(0.)),
            "up" => previous + point(px(0.), step),
            "down" => previous + point(px(0.), -step),
            _ => {
                let Some(viewport) = self.flow_bounds() else {
                    return;
                };
                let max = self.scroll.max_offset();
                let vertical = self.flow_goes_down(draft.orientation);
                let (current, span, maximum) = if vertical {
                    (previous.y, viewport.size.height, max.y)
                } else {
                    (previous.x, viewport.size.width, max.x)
                };
                let Some(axis) = page_camera_axis(
                    key,
                    current.into(),
                    span.into(),
                    maximum.into(),
                    self.row_height(),
                ) else {
                    return;
                };
                if vertical {
                    point(previous.x, px(axis))
                } else {
                    point(px(axis), previous.y)
                }
            }
        };
        self.scroll_to(next, window);
        window.prevent_default();
        cx.stop_propagation();
    }

    // This is the existing explicit Focus Selected journey. Only the
    // exact live zoom value can hand its keyboard ownership back.
    fn focus_selected_from_zoom(
        &self,
        paint: &FitSelectionPaint,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key != "enter"
            || event.keystroke.modifiers != gpui::Modifiers::control()
            || event.is_held
            || event.prefer_character_input
            || !self
                .navigation
                .zoom_reset
                .get()
                .is_some_and(|focus| focus.is_focused(window) && focus.is_rendered(window))
        {
            return false;
        }
        self.focus_camera_selection(paint, window, cx);
        if !paint.focus.is_focused(window) {
            return false;
        }
        window.prevent_default();
        cx.stop_propagation();
        true
    }

    pub(super) fn pan_move(
        &mut self,
        e: &gpui::MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pan) = &self.navigation.pan {
            if e.pressed_button == Some(pan.button) && self.navigable(cx) {
                self.scroll_to(pan.original + (e.position - pan.start), w);
            } else {
                self.cancel_navigation();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        // GPUI starts a drag in the bubble phase after this capture listener.
        // Confirm the active payload after dispatch, including the very first move.
        self.navigation.edge = (e.pressed_button == Some(MouseButton::Left)
            && self.scroll.bounds().contains(&e.position))
        .then_some(e.position);
        if self.navigation.edge.is_some() && !self.navigation.scheduled {
            self.navigation.scheduled = true;
            cx.defer_in(w, Self::edge_tick);
        }
    }

    fn edge_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.navigation.scheduled = false;
        let Some(p) = self.navigation.edge else {
            return;
        };
        if !cx.has_active_drag() || self.blocked(cx) || self.workbench.drag.is_some() {
            return;
        }
        let scrolled = if self
            .document
            .editable()
            .is_some_and(|draft| draft.view == View::Steps)
        {
            self.scroll_steps_edge(p, w)
        } else {
            self.scroll_flow_edge(p, w, cx)
        };
        if scrolled {
            self.navigation.scheduled = true;
            cx.on_next_frame(w, Self::edge_tick);
        }
    }

    fn scroll_steps_edge(&self, p: Point<Pixels>, w: &mut Window) -> bool {
        // A held Steps reorder scrolls only the exposed measured viewport.
        if !w.is_window_active()
            || self.workbench.drawer.is_some()
            || self.library_pressed
            || self.debugger.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
        {
            return false;
        }
        let bounds = self.scroll.bounds();
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) || !bounds.contains(&p) {
            return false;
        }
        let dy = edge_speed(p.y - bounds.top()) - edge_speed(bounds.bottom() - p.y);
        let Some(dy) = self.steps_reorder_edge(bounds, dy) else {
            return false;
        };
        let offset = self.scroll.offset();
        let y = (offset.y + dy).clamp(-self.scroll.max_offset().y, px(0.));
        if y == offset.y {
            return false;
        }
        self.scroll.set_offset(point(offset.x, y));
        w.refresh();
        true
    }

    fn scroll_flow_edge(&self, p: Point<Pixels>, w: &mut Window, cx: &App) -> bool {
        if self.flow_bounds().is_none() {
            return false;
        }
        // To the edge itself, also behind the buttons.
        let mut b = self.scroll.bounds();
        // The Actions drawer covers the left edge. Use only its exposed canvas.
        if self.workbench.drawer == Some(Side::Left) && self.library_pressed {
            let layout = self.measure_shell(w, cx.text_scale_factor()).layout;
            let covered = px(layout.panel(Side::Left).size as f32 + 8.);
            b.origin.x += covered;
            b.size.width -= covered;
        } else if self.workbench.drawer.is_some() {
            return false;
        }
        if !b.contains(&p) {
            return false;
        }
        let delta = point(
            edge_speed(p.x - b.left()) - edge_speed(b.right() - p.x),
            edge_speed(p.y - b.top()) - edge_speed(b.bottom() - p.y),
        );
        self.scroll_to(self.scroll.offset() + delta, w)
    }

    pub(super) fn pan_end(
        &mut self,
        e: &gpui::MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigation.edge = None;
        if let Some(pan) = self.navigation.pan.take() {
            if pan.button == e.button && self.navigable(cx) {
                self.scroll_to(pan.original + (e.position - pan.start), w);
            } else {
                self.scroll_to(pan.original, w);
            }
            cx.stop_propagation();
        }
    }

    pub(super) fn wheel_zoom(
        &mut self,
        e: &gpui::ScrollEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation.overview.contains(e.position)
            || self.over_buttons(e.position)
            || !self.navigable(cx)
            || !self.scroll.bounds().contains(&e.position)
        {
            return;
        }
        let delta = e.delta.pixel_delta(px(metrics::ROW_COMFORTABLE));
        if !e.modifiers.control {
            if delta != Point::default()
                && let Some(receipt) = self.navigation.focus_camera_return.borrow().clone()
            {
                // GPUI owns the native wheel scroll and clamp. Observe its
                // actual result instead of treating a request at the edge as
                // camera steering. Bubble dispatch can leave a temporary
                // overscroll until prepaint applies the measured bounds.
                let max = self.scroll.max_offset();
                let effective = move |offset: Point<Pixels>| {
                    point(
                        offset.x.clamp(-max.x, px(0.)),
                        offset.y.clamp(-max.y, px(0.)),
                    )
                };
                let before = effective(self.scroll.offset());
                cx.defer_in(w, move |studio, _, _| {
                    let still_current = studio
                        .navigation
                        .focus_camera_return
                        .borrow()
                        .as_ref()
                        .is_some_and(|live| Rc::ptr_eq(live, &receipt));
                    if still_current && effective(studio.scroll.offset()) != before {
                        studio.retire_focus_camera_return();
                    }
                });
            }
            return;
        }
        cx.stop_propagation();
        let dy = f32::from(delta.y);
        if dy != 0. && !cx.has_active_drag() && self.navigation.pan.is_none() {
            // An accepted zoom already retires the receipt. A hard limit
            // leaves both the current camera and its Focus return untouched.
            self.zoom_at(Some(0.1 * dy.signum()), e.position, w, cx);
        }
    }

    fn pinch_events(cx: &Context<Self>) -> impl IntoElement + use<> {
        let pinch = cx.listener(Self::pinch_zoom);
        // The camera bar is a sibling of the viewport rather than its
        // parent. Install a geometry-guarded window listener without adding
        // a hitbox over the canvas or changing the shared Designer hosting.
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        pinch(event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn pinch_zoom(&mut self, event: &PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation.pinch.is_none()
            && (self.navigation.overview.contains(event.position)
                || self.over_buttons(event.position))
        {
            return;
        }
        if event.phase == TouchPhase::Cancelled {
            if self.cancel_pinch() {
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }

        let Some(aperture) = self.flow_bounds() else {
            self.navigation.pinch = None;
            return;
        };
        if !window.is_window_active()
            || !event.delta.is_finite()
            || event.modifiers != Default::default()
            || !self.scroll.bounds().contains(&event.position)
            || !self.navigable(cx)
            || self.navigation.pan.is_some()
            || self.navigation.space
            || self.library_pressed
            || self.reorder.is_some()
            || cx.has_active_drag()
            || self.debugger.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
        {
            if self.cancel_pinch() {
                cx.notify();
            }
            return;
        }

        let graph = self.navigation.extent.get();
        let viewport = (aperture.size.width.into(), aperture.size.height.into());
        if ![graph.0, graph.1, viewport.0, viewport.1]
            .into_iter()
            .all(|extent| extent.is_finite() && extent > 0.)
        {
            if self.cancel_pinch() {
                cx.notify();
            }
            return;
        }
        // The terminal receipt cannot commit a preview after another
        // surface has taken ownership of the window or draft.
        if event.phase == TouchPhase::Ended {
            if self
                .navigation
                .pinch
                .take()
                .is_some_and(|pinch| pinch.draft.matches(self))
            {
                cx.stop_propagation();
            }
            return;
        }
        if event.phase == TouchPhase::Started {
            if self.cancel_pinch() {
                cx.notify();
            }
            let Some(draft) = DraftPin::current(self) else {
                return;
            };
            self.navigation.pinch = Some(PinchZoom {
                draft,
                original_camera: self.camera,
                original_offset: self.scroll.offset(),
                initial_zoom: self.camera.scale(graph, viewport),
                relative_scale: 1.,
                changed: false,
            });
            cx.stop_propagation();
            return;
        }
        let Some(mut pinch) = self.navigation.pinch.take() else {
            return;
        };
        if !pinch.draft.matches(self) {
            return;
        }
        // The platform sends successive differences of gesture scale.
        // Accumulate even sub-percentage changes before using the existing
        // rounded camera control, with no drift from repeatedly rounding.
        pinch.relative_scale = (pinch.relative_scale + event.delta).clamp(0., 10.);
        let target = (pinch.initial_zoom * pinch.relative_scale).clamp(MIN, MAX);
        let old = self.camera.scale(graph, viewport);
        if (target * 100.).round() != (old * 100.).round() {
            // Remove only this gesture while the incumbent camera operation
            // retires other pan/press state. It stays cancellable until End.
            self.zoom_at(Some(target - old), event.position, window, cx);
            pinch.changed = true;
        }
        self.navigation.pinch = Some(pinch);
        cx.stop_propagation();
    }

    fn cancel_navigation_for_zoom(&mut self) {
        // Zoom changes presentation only. Continue the same authored branch
        // visit, while still retiring every camera/gesture paint receipt.
        let caller = self.current_branch_caller();
        let map = self.navigation.overview.take_open();
        self.cancel_navigation();
        self.navigation.branch_caller = caller;
        let visit = &self.navigation.fit_visit;
        self.navigation.overview.keep_open(map, visit);
    }

    pub(super) fn reset_zoom(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.navigable(cx) {
            self.retire_focus_camera_return();
            self.cancel_navigation_for_zoom();
            cx.stop_active_drag(w);
            self.camera = Camera::Actual;
            self.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    pub(super) fn change_zoom(
        &mut self,
        delta: Option<f32>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.zoom_at(delta, w.mouse_position(), w, c);
    }

    fn zoom_at(
        &mut self,
        delta: Option<f32>,
        cursor: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.navigable(c) {
            return;
        }
        if let Some(delta) = delta
            && self.navigation.pinch.is_none()
            && self.navigation.pan.is_none()
            && !self.navigation.space
            && self.reorder.is_none()
            && !self.library_pressed
            && !c.has_active_drag()
        {
            let pane = self.clear_view().size;
            let old = self.camera.scale(
                self.navigation.extent.get(),
                (pane.width.into(), pane.height.into()),
            );
            // A hard zoom limit is not new camera steering. In particular,
            // keep live Fit responsive and keep its Return receipt usable.
            if bounded_zoom(old + delta) == old {
                return;
            }
        }
        let fitted = CameraPose {
            camera: Camera::Fit,
            offset: Point::default(),
        };
        let whole_fit_return = delta
            .is_none()
            .then(|| self.paint_whole_fit_return(fitted, w, c))
            .flatten();
        self.cancel_navigation_for_zoom();
        let graph = self.navigation.extent.get();
        let bounds = self.clear_view();
        let viewport = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let old = self.camera.scale(graph, viewport);
        c.stop_active_drag(w);
        if let Some(delta) = delta {
            self.zoom_at_scale(old + delta, cursor, c);
        } else {
            self.retire_focus_camera_return();
            if let Some((draft, before, viewport)) = whole_fit_return {
                self.remember_fit_return(draft, viewport, before, fitted, c);
            }
            self.camera = fitted.camera;
            self.scroll.set_offset(fitted.offset);
            c.notify();
        }
    }

    fn zoom_at_scale(&mut self, target: f32, cursor: Point<Pixels>, cx: &mut Context<Self>) {
        let new = bounded_zoom(target);
        let graph = self.navigation.extent.get();
        let bounds = self.clear_view();
        let viewport = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        // The graph also shows beside the buttons. A press on them, or a key,
        // points at no place in it.
        let cursor = if self.scroll.bounds().contains(&cursor) && !self.over_buttons(cursor) {
            cursor
        } else {
            bounds.center()
        };
        let Some(origin) = self.world_to_screen((0., 0.)) else {
            return;
        };
        let old = self.camera.scale(graph, viewport);
        let (x, y) = (
            f32::from(cursor.x - origin.x) / old,
            f32::from(cursor.y - origin.y) / old,
        );
        let anchor = cursor - bounds.origin;
        self.retire_focus_camera_return();
        self.retire_fit_return();
        let edge = (viewport.0 - graph.0 * new).min(0.);
        let mut horizontal = (f32::from(anchor.x) - x * new).clamp(edge, 0.);
        // A short zoom from Fit can leave half a terminal under a panel.
        // Retain the edge when there is no selected step to anchor instead.
        if self.document.editable().is_some_and(|d| {
            d.canvas_direction == Some(Orientation::Horizontal) && d.selected.is_none()
        }) {
            if horizontal > -48. {
                horizontal = 0.;
            } else if horizontal - edge < 48. {
                horizontal = edge;
            }
        }
        self.scroll.set_offset(point(
            px(horizontal),
            px((f32::from(anchor.y) - y * new).clamp((viewport.1 - graph.1 * new).min(0.), 0.)),
        ));
        self.camera = Camera::Manual(new);
        cx.notify();
    }

    fn restore_retired_camera_focus(
        &self,
        scale: Option<f32>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let retired = [
            self.navigation.retired_fit_return.borrow_mut().take(),
            self.navigation.overview.take_retired_focus(),
            self.navigation.parent_reveal.take_retired_focus(),
            self.navigation.parent_reveal.take_retired_return_focus(),
            self.navigation
                .zoom_out
                .get()
                .filter(|_| scale.is_some_and(|z| z <= MIN))
                .cloned(),
            self.navigation
                .zoom_in
                .get()
                .filter(|_| scale.is_some_and(|z| z >= MAX))
                .cloned(),
        ];
        let studio = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                let Some(previous) = window.focused(cx).filter(|_| {
                    retired
                        .iter()
                        .flatten()
                        .any(|handle| handle.contains_focused(window, cx))
                }) else {
                    return;
                };
                // The paint still knows the old focus tree. Only hand focus
                // to Reset if that exact former camera control disappears
                // in this frame and nothing else (including a modal) took focus.
                window.defer(cx, move |window, c| {
                    let Some(studio) = studio.upgrade() else {
                        return;
                    };
                    let studio = studio.read(c);
                    if window.is_window_active()
                        && (previous.is_focused(window) || window.focused(c).is_none())
                        && !previous.is_rendered(window)
                        && studio.navigable(c)
                        && let Some(reset) = studio
                            .navigation
                            .zoom_reset
                            .get()
                            .filter(|reset| reset.is_rendered(window))
                            .cloned()
                    {
                        window.focus(&reset, c);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn camera_local_fit_available(&self, cx: &App) -> bool {
        self.navigable(cx)
            && self.navigation.pan.is_none()
            && !cx.has_active_drag()
            && !self.library_pressed
            && self.debugger.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
    }

    fn camera_pose(&self) -> CameraPose {
        CameraPose {
            camera: self.camera,
            offset: self.scroll.offset(),
        }
    }

    fn fit_return_is_current(&self, restore: &FitReturn, cx: &App) -> bool {
        let pose = self.camera_pose();
        // GPUI rounds its canonical maximum scroll offset to 0.01 DIP.
        self.camera_local_fit_available(cx)
            && self.navigation.pinch.is_none()
            && restore.draft.matches(self)
            && Rc::ptr_eq(&self.navigation.fit_visit, &restore.visit)
            && self.flow_bounds() == Some(restore.viewport)
            && self.navigation.extent.get() == restore.extent
            && pose.camera == restore.fitted.camera
            && (pose.offset.x - restore.fitted.offset.x).abs() <= px(0.02)
            && (pose.offset.y - restore.fitted.offset.y).abs() <= px(0.02)
    }

    fn retire_fit_return(&self) {
        self.navigation.local_fit_feedback.borrow_mut().take();
        if let Some(restore) = self.navigation.fit_return.borrow_mut().take() {
            self.navigation
                .retired_fit_return
                .replace(Some(restore.focus.clone()));
        }
    }

    fn presented_fit_return(&self, enabled: bool, cx: &App) -> Option<Rc<FitReturn>> {
        let restore = self.navigation.fit_return.borrow().clone()?;
        // Search and Layout temporarily block camera actions. Hide Return
        // behind either surface without retiring its still-current receipt.
        if self.palette.is_some() || matches!(self.menu, Some(Menu::Layout | Menu::Zoom)) {
            return None;
        }
        if self.fit_return_is_current(&restore, cx) {
            return enabled.then_some(restore);
        }
        self.retire_fit_return();
        None
    }

    pub(super) fn paint_camera_palette_return(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Rc<FitReturn>> {
        if !self.reveal_transfer_available(window, cx) || !self.camera_local_fit_available(cx) {
            return None;
        }
        self.navigation
            .fit_return
            .borrow()
            .clone()
            .filter(|restore| self.fit_return_is_current(restore, cx))
    }

    pub(super) fn run_camera_palette_return(
        &mut self,
        painted: &Rc<FitReturn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reveal_transfer_available(window, cx)
            && self
                .navigation
                .fit_return
                .borrow()
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, painted))
            && self.fit_return_is_current(painted, cx)
        {
            // Search restored its caller. The compact footer did not own this gesture.
            self.apply_fit_return(painted, false, window, cx);
        }
    }

    fn return_from_local_fit(
        &mut self,
        painted: &Rc<FitReturn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .navigation
            .fit_return
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, painted))
        {
            return;
        }
        if !window.is_window_active()
            || !painted.focus.is_rendered(window)
            || !self.fit_return_is_current(painted, cx)
        {
            // Resize/scroll prepaint can update the measured bounds after
            // rendering this button. Retire only this unchanged receipt.
            self.retire_fit_return();
            cx.notify();
            return;
        }
        self.apply_fit_return(painted, painted.focus.is_focused(window), window, cx);
    }

    fn apply_fit_return(
        &mut self,
        painted: &FitReturn,
        owns_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.retire_focus_camera_return();
        self.retire_fit_return();
        self.camera = painted.before.camera;
        self.scroll.set_offset(painted.before.offset);
        if owns_focus
            && let Some(reset) = self
                .navigation
                .zoom_reset
                .get()
                .filter(|focus| focus.is_rendered(window))
        {
            window.focus(reset, cx);
        }
        cx.notify();
    }

    pub(super) fn fit_selection_paint(&self, cx: &App) -> Option<FitSelectionPaint> {
        if self.blocked(cx) || self.workbench.drawer.is_some() || self.workbench.drag.is_some() {
            return None;
        }
        let draft = self.document.editable()?;
        if draft.view != View::Flowchart {
            return None;
        }
        let node = draft.selected.as_ref()?;
        let controls = self.canvas_controls.borrow();
        let control = controls.get(&format!("node-{}", node.as_str()))?;
        if !control.drawn || control.node.as_ref() != Some(node) {
            return None;
        }
        Some(FitSelectionPaint {
            draft: DraftPin::current(self)?,
            visit: self.navigation.fit_visit.clone(),
            node: node.clone(),
            focus: control.focus.clone(),
        })
    }

    fn current_fit_selection_bounds(
        &self,
        paint: &FitSelectionPaint,
        window: &Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        if !window.is_window_active()
            || !self.camera_local_fit_available(cx)
            || !Rc::ptr_eq(&self.navigation.fit_visit, &paint.visit)
            || !paint.draft.matches(self)
            || self
                .document
                .editable()
                .and_then(|draft| draft.selected.as_ref())
                != Some(&paint.node)
        {
            return None;
        }
        self.canvas_controls
            .borrow()
            .get(&format!("node-{}", paint.node.as_str()))
            .filter(|item| {
                item.drawn
                    && item.node.as_ref() == Some(&paint.node)
                    && item.focus == paint.focus
                    && item.focus.is_rendered(window)
            })
            .map(|item| item.bounds.get())
    }

    // A reveal pans at the existing zoom; it must never substitute Fit.
    // Both the compact Layout command and wide Overview use this live aperture.
    /// The canvas has another size after this frame. The chosen step is still in
    /// sight then, moved no further than it has to.
    pub(super) fn keep_chosen_step_in_sight(&self, window: &mut Window, cx: &Context<Self>) {
        after_designer_layout(window, cx, |s, w, c| {
            let Some(draft) = s.document.editable() else {
                return;
            };
            let Some(step) = draft.selected.clone() else {
                return;
            };
            let id = format!("node-{}", step.as_str());
            let cards = s.canvas_controls.borrow();
            let card = cards.get(&id).map(|card| card.bounds.get());
            drop(cards);
            let view = s.clear_view();
            let Some(card) = card.filter(|card| !card.is_empty() && !view.is_empty()) else {
                return;
            };
            let room = px(24.);
            let shift = |start: Pixels, end: Pixels, from: Pixels, to: Pixels| {
                (from + room - start).max(px(0.)) - (end - to + room).max(px(0.))
            };
            let by = point(
                shift(card.left(), card.right(), view.left(), view.right()),
                shift(card.top(), card.bottom(), view.top(), view.bottom()),
            );
            if by != Point::default() {
                s.glide_to(s.scroll.offset() + by, w, c);
            }
        });
    }

    fn glide_to(&mut self, to: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.retire_focus_camera_return();
        if cx.reduce_motion() {
            self.scroll_to(to, window);
            return;
        }
        let from = self.scroll.offset();
        self.navigation.glide = Some(Glide {
            from,
            to,
            at: from,
            began: cx.background_executor().now(),
        });
        self.glide_on(window, cx);
    }

    fn glide_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.scroll.offset();
        let Some(glide) = &mut self.navigation.glide else {
            return;
        };
        let part = cx.background_executor().now().duration_since(glide.began);
        let part = (part.as_secs_f32() / GLIDE).min(1.);
        if now != glide.at {
            self.navigation.glide = None;
            return;
        }
        let eased = 1. - (1. - part).powi(3);
        let next = glide.from + (glide.to - glide.from) * eased;
        glide.at = next;
        self.scroll_to(next, window);
        if let Some(glide) = &mut self.navigation.glide {
            // The ends of the canvas can hold it back.
            glide.at = self.scroll.offset();
        }
        if part < 1. {
            cx.on_next_frame(window, |s, w, c| s.glide_on(w, c));
        } else {
            self.navigation.glide = None;
        }
        cx.notify();
    }

    fn reveal_camera_bounds(
        &self,
        viewport: Bounds<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) -> bool {
        if bounds.is_empty()
            || [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                .into_iter()
                .any(|value| !f32::from(value).is_finite())
        {
            return false;
        }
        self.scroll_to(
            self.scroll.offset() + viewport.center() - bounds.center(),
            window,
        );
        true
    }

    pub(super) fn reveal_camera_selection(
        &mut self,
        paint: &FitSelectionPaint,
        window: &mut Window,
        cx: &Context<Self>,
    ) {
        if self.reorder.is_some() || self.navigation.space || self.navigation.pinch.is_some() {
            return;
        }
        if let Some(viewport) = self.flow_bounds()
            && let Some(bounds) = self.current_fit_selection_bounds(paint, window, cx)
            && self.reveal_camera_bounds(viewport, bounds, window)
        {
            self.remember_revealed_camera(paint, viewport);
        }
    }

    pub(super) fn focus_camera_selection(
        &self,
        paint: &FitSelectionPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reveal_transfer_available(window, cx) {
            return;
        }
        let Some(viewport) = self.flow_bounds() else {
            return;
        };
        let Some(bounds) = self.current_fit_selection_bounds(paint, window, cx) else {
            return;
        };
        // Focus only moves enough to expose the exact target. Each axis
        // is independent: a step below the view must not center X.
        if bounds.is_empty()
            || [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                .into_iter()
                .any(|edge| !f32::from(edge).is_finite())
        {
            return;
        }
        let shift = |start: Pixels, end: Pixels, view_start: Pixels, view_end: Pixels| {
            if end - start <= view_end - view_start {
                return (view_start - start).max(px(0.)) - (end - view_end).max(px(0.));
            }
            // Center an oversized axis only if its center is offscreen.
            let center = start + (end - start) / 2.;
            if center < view_start || center > view_end {
                view_start + (view_end - view_start) / 2. - center
            } else {
                px(0.)
            }
        };
        let delta = point(
            shift(
                bounds.left(),
                bounds.right(),
                viewport.left(),
                viewport.right(),
            ),
            shift(
                bounds.top(),
                bounds.bottom(),
                viewport.top(),
                viewport.bottom(),
            ),
        );
        if delta != Point::default() {
            self.scroll_to(self.scroll.offset() + delta, window);
        }
        window.focus(&paint.focus, cx);
        cx.notify();
    }

    pub(super) fn focus_camera_navigation(
        &self,
        paint: &FitSelectionPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reveal_transfer_available(window, cx)
            || self.navigation.pinch.is_some()
            || self.navigation.space
            || self.reorder.is_some()
            || self.flow_bounds().is_none()
            || self
                .current_fit_selection_bounds(paint, window, cx)
                .is_none_or(|bounds| bounds.is_empty())
        {
            return;
        }

        let Some(readout) = self
            .navigation
            .zoom_reset
            .get()
            .filter(|focus| focus.is_rendered(window))
        else {
            return;
        };
        // Unlike Fit or the readout's plain activation, entering camera
        // navigation changes only keyboard ownership.
        window.focus(readout, cx);
        cx.notify();
    }

    pub(super) fn fit_selection(
        &mut self,
        paint: &FitSelectionPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(bounds) = self.current_fit_selection_bounds(paint, window, cx) {
            self.fit_measured_bounds(bounds, None, LocalFitKind::Selection, cx);
        }
    }

    pub(super) fn fits_a_block(&self, source: &FitSelectionPaint) -> bool {
        self.fit_block_scope(source).is_some()
    }

    pub(super) fn fit_block(
        &mut self,
        source: &Rc<FitSelectionPaint>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(scope) = self.fit_block_scope(source) {
            let paint = FitBlockPaint {
                source: source.clone(),
                scope,
            };
            self.fit_current_block(&paint, window, cx);
        }
    }

    pub(super) fn zoom_trigger(&self, cx: &App) -> &FocusHandle {
        self.navigation
            .zoom_reset
            .get_or_init(|| cx.focus_handle().tab_stop(true))
    }

    /// The zoom the canvas shows now.
    pub(super) fn flow_zoom(&self) -> f32 {
        if let Some(pose) = self.navigation.held.get() {
            return pose.zoom;
        }
        self.flow_bounds().map_or(1., |view| {
            self.camera.scale(
                self.navigation.extent.get(),
                (view.size.width.into(), view.size.height.into()),
            )
        })
    }

    pub(super) fn shows_actual_size(&self) -> bool {
        self.camera != Camera::Fit
            && self.flow_bounds().is_some_and(|view| {
                self.camera.scale(
                    self.navigation.extent.get(),
                    (view.size.width.into(), view.size.height.into()),
                ) == 1.
            })
    }

    fn fit_block_scope(&self, source: &FitSelectionPaint) -> Option<Vec<BranchStep>> {
        let draft = self.document.editable()?;
        let scope = draft.sequence_edge(&source.node, false)?.scope;
        containing_block(draft, &scope)?;
        Some(scope)
    }

    fn current_fit_block_bounds(
        &self,
        paint: &FitBlockPaint,
        window: &Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        self.current_fit_selection_bounds(&paint.source, window, cx)?;
        let draft = self.document.editable()?;
        if draft.sequence_edge(&paint.source.node, false)?.scope != paint.scope {
            return None;
        }
        let block = containing_block(draft, &paint.scope)?;
        let mut remaining = HashSet::new();
        // Include nested descendants of in-scope If nodes. Do not include
        // the opposite arm of the enclosing If, its card, or any outer lane.
        block_members(block.nodes, &mut remaining);

        let graph = self.flow_graph(draft);
        if self.navigation.extent.get() != graph.size {
            return None;
        }
        let viewport = self.flow_bounds()?;
        let origin = self.world_to_screen((0., 0.))?;
        let zoom = self.camera.scale(
            graph.size,
            (viewport.size.width.into(), viewport.size.height.into()),
        );
        let controls = self.canvas_controls.borrow();
        let mut union: Option<Bounds<Pixels>> = None;
        for item in graph.items {
            // One card can stand for the steps that are folded into it.
            let (node, away) = match item.kind {
                Kind::Node(node, _) if graph.folds.holds(node) => {
                    (node, std::slice::from_ref(node))
                }
                Kind::Node(node, _) => (node, [].as_slice()),
                Kind::Block(steps @ [first, ..], _) => (first, steps),
                _ => continue,
            };
            if !remaining.remove(&node.id()) {
                continue;
            }
            let mut inside = HashSet::new();
            block_members(away, &mut inside);
            remaining.retain(|id| !inside.contains(id));
            let control = controls.get(&format!("node-{}", node.id().as_str()))?;
            if !control.drawn
                || control.node.as_ref() != Some(node.id())
                || !control.focus.is_rendered(window)
            {
                return None;
            }
            let bounds = control.bounds.get();
            // A pressed control must not use old map entries during an
            // orientation, resize or scroll repaint. Check the actual GPUI
            // measurement against the current canonical card transform.
            let expected = origin + point(px(item.origin.0 * zoom), px(item.origin.1 * zoom));
            if ![
                bounds.origin.x,
                bounds.origin.y,
                bounds.size.width,
                bounds.size.height,
                expected.x,
                expected.y,
                px(item.size.0 * zoom),
                px(item.size.1 * zoom),
            ]
            .into_iter()
            .all(|value| f32::from(value).is_finite())
                || bounds.size.width <= px(0.)
                || bounds.size.height <= px(0.)
                || (bounds.origin.x - expected.x).abs() > px(2.)
                || (bounds.origin.y - expected.y).abs() > px(2.)
                || (bounds.size.width - px(item.size.0 * zoom)).abs() > px(2.)
                || (bounds.size.height - px(item.size.1 * zoom)).abs() > px(2.)
            {
                return None;
            }
            union = Some(match union {
                Some(other) => {
                    let upper_left = point(
                        other.left().min(bounds.left()),
                        other.top().min(bounds.top()),
                    );
                    let lower_right = point(
                        other.right().max(bounds.right()),
                        other.bottom().max(bounds.bottom()),
                    );
                    Bounds::new(
                        upper_left,
                        size(lower_right.x - upper_left.x, lower_right.y - upper_left.y),
                    )
                }
                None => bounds,
            });
        }
        remaining.is_empty().then_some(union).flatten()
    }

    fn fit_current_block(
        &mut self,
        paint: &FitBlockPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(bounds) = self.current_fit_block_bounds(paint, window, cx) {
            let Some(selected) = self.current_fit_selection_bounds(&paint.source, window, cx)
            else {
                return;
            };
            self.fit_measured_bounds(bounds, Some(selected), LocalFitKind::Block, cx);
        }
    }

    fn fit_measured_bounds(
        &mut self,
        bounds: Bounds<Pixels>,
        selected_fallback: Option<Bounds<Pixels>>,
        kind: LocalFitKind,
        cx: &mut Context<Self>,
    ) {
        let Some(viewport) = self.flow_bounds() else {
            return;
        };
        let graph = self.navigation.extent.get();
        let (w, h) = (
            f32::from(viewport.size.width),
            f32::from(viewport.size.height),
        );
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if ![graph.0, graph.1, w, h, width, height]
            .into_iter()
            .all(|value| value.is_finite() && value > 0.)
            || w <= 16.
            || h <= 16.
        {
            return;
        }
        let old = self.camera.scale(graph, (w, h));
        // R4 automatic framing never shrinks text below the readable
        // floor. Explicit user steering may still use the 40% manual limit.
        // Preserve a larger deliberate zoom when the actual target fits it.
        let requested = old * ((w - 16.) / width).min((h - 16.) / height);
        let partial = requested < READABLE_FIT_MIN;
        let zoom = requested
            .min(old.max(READABLE_FIT_MIN))
            .max(READABLE_FIT_MIN);
        let target = if partial {
            selected_fallback.unwrap_or(bounds)
        } else {
            bounds
        };
        let Some(origin) = self.world_to_screen((0., 0.)) else {
            return;
        };
        let center = target.center() - origin;
        let offset_for_axis = |size: f32, extent: f32, center: Pixels| {
            let content = extent * zoom;
            let margin = (size - content).max(0.) / 2.;
            px((size / 2. - margin - f32::from(center) / old * zoom)
                .clamp((size - content).min(0.), 0.))
        };
        let offset = point(
            offset_for_axis(w, graph.0, center.x),
            offset_for_axis(h, graph.1, center.y),
        );
        let before = self.camera_pose();
        let fitted = CameraPose {
            camera: if zoom != old {
                Camera::Manual(zoom)
            } else {
                self.camera
            },
            offset,
        };
        if before == fitted {
            self.remember_local_fit_feedback(kind, partial, viewport, fitted);
            cx.notify();
            return;
        }
        let Some(draft) = DraftPin::current(self) else {
            return;
        };
        let current = self.navigation.fit_return.borrow().clone();
        let before = current
            .as_ref()
            .filter(|restore| self.fit_return_is_current(restore, cx))
            .map_or(before, |restore| restore.before);
        self.retire_focus_camera_return();
        self.retire_fit_return();
        self.remember_fit_return(draft, viewport, before, fitted, cx);
        self.camera = fitted.camera;
        self.scroll.set_offset(fitted.offset);
        self.remember_local_fit_feedback(kind, partial, viewport, fitted);
        cx.notify();
    }

    fn remember_local_fit_feedback(
        &self,
        kind: LocalFitKind,
        partial: bool,
        viewport: Bounds<Pixels>,
        pose: CameraPose,
    ) {
        if let Some(draft) = DraftPin::current(self) {
            self.navigation
                .local_fit_feedback
                .replace(Some(LocalFitFeedback {
                    draft,
                    visit: self.navigation.fit_visit.clone(),
                    viewport,
                    extent: self.navigation.extent.get(),
                    pose,
                    kind,
                    partial,
                }));
        }
    }

    fn current_local_fit_feedback(&self, cx: &App) -> Option<(&'static str, bool)> {
        let pending = self.navigation.local_fit_feedback.borrow();
        let feedback = pending.as_ref()?;
        let pose = self.camera_pose();
        if !self.camera_local_fit_available(cx)
            || !feedback.draft.matches(self)
            || !Rc::ptr_eq(&feedback.visit, &self.navigation.fit_visit)
            || self.flow_bounds() != Some(feedback.viewport)
            || self.navigation.extent.get() != feedback.extent
            || pose.camera != feedback.pose.camera
            || (pose.offset.x - feedback.pose.offset.x).abs() > px(0.02)
            || (pose.offset.y - feedback.pose.offset.y).abs() > px(0.02)
        {
            return None;
        }
        Some((
            self.locale.label(feedback.kind.feedback(feedback.partial)),
            feedback.partial,
        ))
    }

    fn paint_whole_fit_return(
        &self,
        fitted: CameraPose,
        w: &Window,
        cx: &App,
    ) -> Option<(DraftPin, CameraPose, Bounds<Pixels>)> {
        if !self.reveal_transfer_available(w, cx) || !self.camera_local_fit_available(cx) {
            return None;
        }
        let viewport = self.flow_bounds()?;
        let (width, height) = self.navigation.extent.get();
        if ![
            width,
            height,
            viewport.size.width.into(),
            viewport.size.height.into(),
        ]
        .into_iter()
        .all(|dimension| dimension.is_finite() && dimension > 0.)
        {
            return None;
        }
        let draft = DraftPin::current(self)?;
        let mut before = self.camera_pose();
        if before == fitted
            && let Some(current) = self
                .navigation
                .fit_return
                .borrow()
                .as_ref()
                .filter(|receipt| self.fit_return_is_current(receipt, cx))
        {
            // Repeating Fit without moving retains the previous pose,
            // without giving the old painted Return target authority.
            before = current.before;
        }
        Some((draft, before, viewport))
    }

    fn remember_fit_return(
        &self,
        draft: DraftPin,
        viewport: Bounds<Pixels>,
        before: CameraPose,
        fitted: CameraPose,
        cx: &mut Context<Self>,
    ) {
        if before != fitted && self.navigation.pinch.is_none() {
            self.navigation.fit_return.replace(Some(Rc::new(FitReturn {
                draft,
                visit: self.navigation.fit_visit.clone(),
                viewport,
                extent: self.navigation.extent.get(),
                before,
                fitted,
                focus: cx.focus_handle().tab_stop(true),
            })));
        }
    }

    /// Two groups in the lower right corner of the canvas: where in the
    /// workflow you are, and how large it is drawn.
    pub(super) fn canvas_layout(
        &self,
        scale: Option<f32>,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        // Leave a small gap for the focus ring.
        let height = px(shell.canvas_bar() - footer::VERTICAL_SPACE - 2.);
        let room = shell.layout.canvas.w as f32;
        let fit_feedback = self.current_fit_feedback(scale, shell, cx);
        let partial = fit_feedback.filter(|(_, partial)| *partial);
        let fit_return = self.presented_fit_return(scale.is_some() && room >= 224., cx);
        let return_label = self
            .locale
            .label(Msg::Source("Return to previous view", "Về góc nhìn trước"));
        let footer = footer::Footer::measure(room, shell.percent);
        let overview = self.overview_hud(
            scale.is_some(),
            shell.graph_viewport(),
            (height, footer.cell),
            theme,
            cx,
        );
        let (mut toggle, map) = overview.unzip();
        let grouped = self
            .document
            .editable()
            .is_some_and(|d| d.canvas_direction.is_some());
        let menu_toggle = if grouped { toggle.take() } else { None };
        let extra = usize::from(partial.is_some())
            + usize::from(fit_return.is_some())
            + usize::from(toggle.is_some());
        // The way to the If around the step, and back.
        let has_room = footer.width(extra + 2) <= room;
        let parent =
            self.flow_parent_button(scale.is_some() && has_room, footer.cell, height, theme, cx);
        // The zoom menu has it where the row has no room for a button.
        let fits = !grouped && footer.width(extra + 1 + 2 * usize::from(parent.is_some())) <= room;
        self.navigation.fit_button.set(fits);
        let layout = self.locale.label(Msg::Layout);
        div()
            .id("camera-footer")
            .debug_selector(|| "camera-footer".into())
            .relative()
            .track_focus(&self.camera_focus)
            .child(Self::pinch_events(cx))
            .child(self.restore_retired_camera_focus(scale, cx))
            .flex()
            .flex_nowrap()
            .items_center()
            .gap(shell.camera_footer_gap())
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            // Under an open menu the map lies under its backdrop, so that a press
            // on it closes the menu.
            .children(map.flatten().map(|map| match self.menu.is_some() {
                true => map.into_any_element(),
                false => gpui::deferred(map).into_any_element(),
            }))
            .when_some(scale, |bar, z| {
                bar.child(
                    footer::group()
                        .children(parent)
                        .when_some(partial, |bar, (message, _)| {
                            bar.child(
                                div()
                                    .id("readable-fit-feedback")
                                    .debug_selector(|| "readable-fit-feedback".into())
                                    .role(Role::Status)
                                    .aria_label(message)
                                    .tooltip(commands::tip(theme, message))
                                    .size(height)
                                    .w(px(footer.cell))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::Warning.glyph(theme.muted)),
                            )
                        })
                        .when_some(fit_return, |bar, restore| {
                            bar.child(
                                button(theme, ElementId::from(&restore.focus))
                                    .debug_selector(|| "view.return-from-local-fit".into())
                                    .track_focus(&restore.focus)
                                    .h(height)
                                    .w(px(footer.cell))
                                    .justify_center()
                                    .aria_label(return_label)
                                    .tooltip(commands::tip(theme, return_label))
                                    .child(Icon::Undo.glyph(theme.ink))
                                    .capture_any_mouse_down(|event, window, _| {
                                        if event.button == MouseButton::Left {
                                            window.prevent_default();
                                        }
                                    })
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.return_from_local_fit(&restore, window, cx);
                                    })),
                            )
                        })
                        .when(footer.width(extra + 3) + 156. <= room, |group| {
                            group.child(
                                ui::parts::Parts::new(theme, ui::parts::Density::Compact)
                                    .segments(
                                        "canvas-direction",
                                        self.locale.label(Msg::Source("Direction", "Hướng")),
                                    )
                                    .p(px(2.))
                                    .gap(px(2.))
                                    .children(self.direction_buttons(height - px(4.), theme, cx)),
                            )
                        })
                        .children(toggle)
                        .child(
                            button(theme, "canvas-layout")
                                .debug_selector(|| "canvas-layout".into())
                                .h(height)
                                .key_context("LayoutTrigger")
                                .track_focus(&self.layout_trigger)
                                .aria_label(layout)
                                .when(self.menu.is_none(), |d| {
                                    d.tooltip(commands::tip(theme, layout))
                                })
                                .aria_expanded(self.menu == Some(Menu::Layout))
                                .w(px(footer.cell))
                                .justify_center()
                                .child(Icon::More.glyph(theme.ink))
                                .on_click(
                                    cx.listener(|this, _, w, c| this.open_menu(Menu::Layout, w, c)),
                                ),
                        )
                        .when(fits, |group| {
                            let fit = self
                                .locale
                                .label(Msg::Source("Fit workflow", "Vừa quy trình"));
                            group.child(
                                button(theme, "canvas-fit")
                                    .debug_selector(|| "canvas-fit".into())
                                    .h(height)
                                    .w(px(footer.cell))
                                    .justify_center()
                                    .aria_label(fit)
                                    .aria_keyshortcuts("F")
                                    .tooltip(move |w, c| {
                                        let text =
                                            footer::tooltip_with_keys(fit, &super::Fit, w, c);
                                        commands::tip(theme, &text)(w, c)
                                    })
                                    .child(Icon::FitWorkflow.glyph(theme.ink))
                                    .on_click(cx.listener(|this, _, w, c| {
                                        this.execute(palette::Command::Fit, w, c);
                                    })),
                            )
                        })
                        .when(self.menu == Some(Menu::Layout), |d| {
                            d.child(self.choice_menu_with_overview(
                                Menu::Layout,
                                shell,
                                theme,
                                cx,
                                menu_toggle,
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(metrics::GLYPH))
                        .bg(rgb(theme.border)),
                )
                .child(self.zoom_group(
                    z,
                    fit_feedback,
                    height,
                    &footer,
                    shell,
                    theme,
                    cx,
                ))
            })
    }

    fn current_fit_feedback(
        &self,
        scale: Option<f32>,
        shell: &Shell,
        cx: &App,
    ) -> Option<(&'static str, bool)> {
        scale?;
        self.current_local_fit_feedback(cx).or_else(|| {
            matches!(self.camera, Camera::Fit).then(|| {
                let extent = self.navigation.extent.get();
                let viewport = self.graph_viewport_with_overview(shell);
                let partial = extent.0 * READABLE_FIT_MIN > viewport.0
                    || extent.1 * READABLE_FIT_MIN > viewport.1;
                let message = if partial {
                    Msg::Source(
                        "Workflow too large to show whole at a readable size. Open Overview to see all of it.",
                        "Quy trình quá lớn để hiện trọn ở cỡ dễ đọc. Mở Tổng quan để xem toàn bộ.",
                    )
                } else {
                    Msg::Source(
                        "Workflow fits at a readable size",
                        "Quy trình vừa khung ở cỡ dễ đọc",
                    )
                };
                (self.locale.label(message), partial)
            })
        })
    }

    fn zoom_step(
        &self,
        inward: bool,
        z: f32,
        height: Pixels,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = if inward { "zoom-in" } else { "zoom-out" };
        let at_limit = if inward { z >= MAX } else { z <= MIN };
        let cell = if !at_limit {
            let (focus, label, action): (_, _, Box<dyn gpui::Action>) = if inward {
                (&self.navigation.zoom_in, Msg::ZoomIn, Box::new(ZoomIn))
            } else {
                (&self.navigation.zoom_out, Msg::ZoomOut, Box::new(ZoomOut))
            };
            let label = self.locale.label(label);
            let keys = action.boxed_clone();
            button(theme, id)
                .track_focus(focus.get_or_init(|| cx.focus_handle().tab_stop(true)))
                .aria_label(label)
                .tooltip(move |w, c| {
                    let text = footer::tooltip_with_keys(label, keys.as_ref(), w, c);
                    commands::tip(theme, &text)(w, c)
                })
                .on_click(move |_, w, c| w.dispatch_action(action.boxed_clone(), c))
        } else {
            let reason = self.locale.label(if inward {
                Msg::Source("Maximum zoom reached", "Đã đạt mức thu phóng tối đa")
            } else {
                Msg::Source("Minimum zoom reached", "Đã đạt mức thu phóng tối thiểu")
            });
            // Div has no disabled-button state in this GPUI pin. Render an
            // honest nonfocusable limit status in the same cell.
            div()
                .id(id)
                .role(Role::Status)
                .aria_label(reason)
                .tooltip(commands::tip(theme, reason))
                .flex()
                .items_center()
                .flex_none()
                .text_color(rgb(theme.muted))
        };
        cell.debug_selector(move || id.into())
            .h(height)
            .w(px(width))
            .justify_center()
            .child(footer::sign(
                inward,
                if at_limit { theme.muted } else { theme.ink },
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn zoom_group(
        &self,
        z: f32,
        fit_feedback: Option<(&'static str, bool)>,
        height: Pixels,
        footer: &footer::Footer,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let visit = self.navigation.fit_visit.clone();
        let selection = (self.camera_local_fit_available(cx)
            && self.navigation.pinch.is_none()
            && !self.navigation.space
            && self.reorder.is_none())
        .then(|| self.fit_selection_paint(cx))
        .flatten();
        let shortcut_available = selection.is_some();
        let mut help = self
            .locale
            .label(Msg::Source(
                "Arrow keys pan · Page Up/Down pans a page · Home/End goes to an edge",
                "Phím mũi tên để cuộn · Page Up/Down cuộn theo trang · Home/End đến đầu hoặc cuối",
            ))
            .to_owned();
        if shortcut_available {
            help.push_str(" · ");
            help.push_str(self.locale.label(Msg::Source(
                "Ctrl+Enter focuses the selected step without changing zoom",
                "Ctrl+Enter đưa tiêu điểm về bước đã chọn, không đổi thu phóng",
            )));
        }
        let mut description = format!("{:.0}% · {help}", z * 100.);
        if let Some((message, _)) = fit_feedback {
            description.push_str(" · ");
            description.push_str(message);
        }
        let label = self.locale.label(ZOOM);
        let open = self.menu == Some(Menu::Zoom);
        let step = |inward| self.zoom_step(inward, z, height, footer.cell, theme, cx);
        footer::group()
            .child(step(false))
            .child(
                button(theme, "zoom-reset")
                    .debug_selector(|| "zoom-reset".into())
                    .track_focus(self.zoom_trigger(cx))
                    .when_some(DraftPin::current(self), |button, draft| {
                        button.on_key_down(cx.listener(move |this, event, w, c| {
                            if selection.as_ref().is_some_and(|paint| {
                                this.focus_selected_from_zoom(paint, event, w, c)
                            }) {
                                return;
                            }
                            this.pan_from_zoom(&draft, &visit, event, w, c);
                        }))
                    })
                    .w(px(footer.percent))
                    .h(height)
                    .justify_center()
                    .aria_label(label)
                    .aria_description(description)
                    .aria_expanded(open)
                    .gap_1()
                    .when(open, |button| button.bg(rgb(theme.selection)))
                    .when(shortcut_available, |button| {
                        button.aria_keyshortcuts("Control+Enter")
                    })
                    .when(self.menu.is_none(), |button| {
                        button.tooltip(commands::tip(theme, label))
                    })
                    .on_click(cx.listener(|this, _, w, c| this.open_menu(Menu::Zoom, w, c)))
                    .child(
                        div()
                            .text_size(px(shell.font * footer.text))
                            .whitespace_nowrap()
                            .child(format!("{:.0}%", z * 100.)),
                    )
                    .when(footer.chevron, |button| {
                        button.child(Icon::Expanded.glyph(theme.muted))
                    }),
            )
            .child(step(true))
            .when(open, |pill| {
                pill.child(self.choice_menu(Menu::Zoom, shell, theme, cx))
            })
    }
}

/// Opens the zoom menu by its percentage and says where one of its choices is.
#[cfg(test)]
pub(super) fn zoom_choice(
    test: &mut gpui::VisualTestContext,
    id: &'static str,
) -> Option<Bounds<Pixels>> {
    let readout = test.debug_bounds("zoom-reset")?;
    test.simulate_click(readout.center(), Default::default());
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
    test.debug_bounds(id)
}

#[cfg(test)]
pub(super) fn choose_zoom(test: &mut gpui::VisualTestContext, id: &'static str) {
    // Where Fit has a button, the menu does not repeat it.
    let button = (id == "view.fit")
        .then(|| test.debug_bounds("canvas-fit"))
        .flatten();
    let row = button
        .or_else(|| zoom_choice(test, id))
        .expect("the zoom menu holds this choice");
    test.simulate_click(row.center(), Default::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn camera_gestures_and_cancellation(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        let offset =
            |cx: &mut gpui::VisualTestContext| studio.read_with(cx, |s, _| s.scroll.offset());
        let bounds = studio.read_with(cx, |s, _| s.scroll.bounds());
        let p = bounds.center() - point(px(14.), px(10.));
        let wheel = gpui::ScrollEvent {
            position: p,
            modifiers: gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            delta: gpui::ScrollDelta::Lines(point(0., 1.)),
            ..Default::default()
        };
        for _ in 0..7 {
            cx.simulate_event(wheel.clone());
        }
        let before = studio.read_with(cx, |s, _| s.screen_to_world(p).unwrap());
        cx.simulate_event(wheel);
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Manual(1.8)));
            let after = s.world_to_screen(before).unwrap();
            assert!(
                (after.x - p.x).abs() < px(1.) && (after.y - p.y).abs() < px(1.),
                "{after:?} {p:?}"
            );
            assert!(s.screen_to_world(Point::default()).is_none());
        });
        let start = offset(cx);
        let end = p - point(px(15.), px(19.));
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        for cancel in 0..3 {
            cx.simulate_mouse_down(p, MouseButton::Middle, Default::default());
            cx.simulate_mouse_move(end, MouseButton::Middle, Default::default());
            assert_ne!(offset(cx), start);
            if cancel == 2 {
                cx.deactivate_window();
            } else if cancel == 0 {
                cx.simulate_keystrokes("escape");
            } else {
                cx.simulate_mouse_move(end, None, Default::default());
            }
            cx.simulate_mouse_up(end, MouseButton::Middle, Default::default());
            assert_eq!(offset(cx), start);
        }
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, MouseButton::Middle, Default::default());
        assert_eq!(offset(cx), start);
        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_mouse_down(p, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        assert_ne!(offset(cx), start);
        cx.simulate_keystrokes("ctrl-0");
        assert_eq!(offset(cx), Point::default());
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Actual));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), Draft::sample().document());
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
        cx.simulate_keystrokes("alt-3");
        assert!(studio.read_with(cx, |s, _| s.screen_to_world(p).is_none()));
    }

    #[gpui::test]
    fn camera_matches_rendered_node_centers(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        for keys in ["alt-1 f", "alt-2 f"] {
            cx.simulate_keystrokes(keys);
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                let graph = s.flow_graph(draft);
                for item in graph.items {
                    if let Kind::Node(node, _) = item.kind {
                        let actual = s.canvas_controls.borrow()
                            [&format!("node-{}", node.id().as_str())]
                            .bounds
                            .get()
                            .center();
                        let expected = s
                            .world_to_screen((
                                item.origin.0 + item.size.0 / 2.,
                                item.origin.1 + item.size.1 / 2.,
                            ))
                            .unwrap();
                        assert!(
                            (actual.x - expected.x).abs() <= px(1.)
                                && (actual.y - expected.y).abs() <= px(1.),
                            "{actual:?} {expected:?}"
                        );
                    }
                }
            });
        }
    }

    #[gpui::test]
    fn camera_edge_drag(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(1366.), px(768.)));
        for _ in 0..10 {
            cx.dispatch_action(ZoomIn);
        }
        for library in [true, false] {
            cx.update(|w, c| {
                studio.update(c, |s, _| {
                    s.scroll.set_offset(Point::default());
                    w.refresh();
                })
            });
            cx.run_until_parked();
            let start = studio.read_with(cx, |s, _| {
                if library {
                    s.library_scroll.bounds_for_item(1).unwrap().center()
                } else {
                    s.canvas_controls.borrow()["node-intake"]
                        .bounds
                        .get()
                        .center()
                }
            });
            let b = studio.read_with(cx, |s, _| s.scroll.bounds());
            if !library {
                assert!(b.contains(&start), "{b:?} {start:?}");
                // A pan starting on an action must never arm its reorder source.
                cx.simulate_click(start, Default::default());
                let space = gpui::Keystroke::parse("space").unwrap();
                cx.simulate_event(KeyDownEvent {
                    keystroke: space.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
                let moved = start - point(px(0.), px(16.));
                cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
                studio.read_with(cx, |s, c| {
                    assert!(s.navigation.pan.is_some() && s.reorder.is_none());
                    assert!(!c.has_active_drag() && s.scroll.offset().y < px(0.));
                });
                cx.simulate_keystrokes("escape");
                cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
                cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
                assert_eq!(
                    studio.read_with(cx, |s, _| s.scroll.offset()),
                    Point::default()
                );
            }
            let p = point(b.center().x, b.bottom() - px(4.));
            let y = studio.read_with(cx, |s, _| s.scroll.offset().y);
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            cx.simulate_mouse_move(p, MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |_, cx| cx.has_active_drag()));
            cx.simulate_mouse_move(p, MouseButton::Left, Default::default());
            cx.simulate_event(gpui::ScrollEvent {
                position: p,
                modifiers: gpui::Modifiers {
                    control: true,
                    ..Default::default()
                },
                delta: gpui::ScrollDelta::Lines(point(0., -1.)),
                ..Default::default()
            });
            assert!(
                studio.read_with(cx, |s, c| matches!(s.camera, Camera::Manual(MAX))
                    && c.has_active_drag())
            );
            cx.run_until_parked();
            let next = studio.read_with(cx, |s, _| s.scroll.offset().y);
            assert!(next < y, "{next:?} vs {y:?}");
            // Test platform does not tick the display clock automatically.
            cx.update(|w, c| studio.update(c, |s, c| s.edge_tick(w, c)));
            let more = studio.read_with(cx, |s, _| s.scroll.offset().y);
            assert!(more < next);
            cx.simulate_keystrokes("escape");
            cx.update(|w, c| studio.update(c, |s, c| s.edge_tick(w, c)));
            assert_eq!(more, studio.read_with(cx, |s, _| s.scroll.offset().y));
            assert!(!studio.read_with(cx, |_, cx| cx.has_active_drag()));
            cx.simulate_mouse_up(p, MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
        }
    }

    #[test]
    fn camera_empty_sequence_fits_both_orientations() {
        let draft = Draft::sample();
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let mut root = draft.root();
            root.nodes = &[];
            let graph = Graph::new(root, orientation);
            assert_eq!(graph.items.len(), 3);
            assert_eq!(Camera::Fit.scale(graph.size, (360., 240.)), 1.);
        }
    }

    #[test]
    fn camera_fit_floor_and_edge_speed() {
        assert_eq!(edge_speed(px(0.)), px(12.));
        assert_eq!(edge_speed(px(16.)), px(6.));
        assert_eq!(edge_speed(px(50.)), px(0.));
        assert_eq!(
            Camera::Fit.scale((8000., 200.), (600., 300.)),
            READABLE_FIT_MIN
        );
        assert_eq!(Camera::Manual(MIN).scale((8000., 200.), (600., 300.)), MIN);
    }

    #[gpui::test]
    fn camera_dispatch_geometry_and_document_boundaries(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        for key in ["alt-1", "alt-2"] {
            cx.simulate_keystrokes(key);
            for (w, h) in [(911., 512.), (1366., 768.), (640., 430.)] {
                cx.simulate_resize(size(px(w), px(h)));
                cx.run_until_parked();
                cx.simulate_keystrokes("f");
                cx.update(|window, c| {
                    let s = studio.read(c);
                    let shell = s.measure_shell(window, 1.);
                    let (width, height) = shell.graph_viewport();
                    let bounds = s.flow_bounds().unwrap();
                    assert_eq!(bounds.size, size(px(width), px(height)));
                    assert_eq!(
                        bounds.origin,
                        point(
                            px(shell.layout.canvas.x as f32),
                            px(shell.layout.canvas.y as f32)
                        )
                    );
                    assert!(matches!(s.camera, Camera::Fit));
                    assert_eq!(s.scroll.offset(), Point::default());
                    let extent = s.navigation.extent.get();
                    let partial =
                        extent.0 * READABLE_FIT_MIN > width || extent.1 * READABLE_FIT_MIN > height;
                    if partial {
                        assert!(s.scroll.max_offset() != Point::default());
                        assert_eq!(s.camera.scale(extent, (width, height)), READABLE_FIT_MIN);
                    } else {
                        assert_eq!(s.scroll.max_offset(), Point::default());
                        for item in s.canvas_controls.borrow().values() {
                            let b = item.bounds.get();
                            assert!(
                                b.left() >= bounds.left()
                                    && b.right() <= bounds.right()
                                    && b.top() >= bounds.top()
                                    && b.bottom() <= bounds.bottom()
                            );
                        }
                    }
                });
            }
        }
        cx.simulate_keystrokes("alt-1");
        for _ in 0..18 {
            cx.dispatch_action(ZoomIn);
        }
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(MAX))));
        for _ in 0..18 {
            cx.dispatch_action(ZoomOut);
        }
        cx.simulate_keystrokes("alt-3 f");
        cx.dispatch_action(ZoomIn);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(MIN))));
        cx.dispatch_action(Flowchart);
        cx.simulate_keystrokes("ctrl-k f i t enter");
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Fit));
            let d = s.document.editable().unwrap();
            assert!(!d.is_dirty() && !d.editor().can_undo());
            assert_eq!(d.document(), Draft::sample().document());
            assert_eq!(d.selected, Draft::sample().selected);
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod steps_reorder_edge_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{HistoryStateId, Id, WorkflowDocument};

    struct Scene {
        source: Point<Pixels>,
        edge: Point<Pixels>,
        gap: String,
        document: WorkflowDocument,
        selection: Option<Id>,
        history: HistoryStateId,
        wire: Vec<u8>,
        offset: Point<Pixels>,
    }

    fn paint(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
        });
    }

    fn prepare(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext, Scene) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.update(|w, _| w.activate_window());
        cx.simulate_keystrokes("alt-3 home");
        paint(cx);
        let scene = cx.update(|w, app| {
            let s = studio.read(app);
            let d = s.document.editable().unwrap();
            assert!(w.is_window_active() && d.view == View::Steps);
            assert!(s.workbench.drawer.is_none() && s.scroll.max_offset().y > px(0.));
            assert_eq!(d.document().body()[0].id().as_str(), "intake");
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
            assert!(!d.is_dirty() && d.editor().undo_depth() == 0);
            let viewport = s.scroll.bounds();
            let root = d.root();
            let slot = root.target(root.nodes.len());
            assert!(d.action_target().unwrap().accepts_gap(&slot.slot));
            let gap = slot.key();
            let controls = s.canvas_controls.borrow();
            let source = controls["node-intake"].bounds.get().center();
            assert!(
                viewport.contains(&source),
                "real drag source must be visible"
            );
            assert!(
                controls[&gap].bounds.get().top() >= viewport.bottom(),
                "setup: the later root gap must begin offscreen"
            );
            // Keep the pointer on exposed Steps padding, not on a foreign
            // branch action/gap at a different x in the same clipped list.
            let edge = point(viewport.right() - px(6.), viewport.bottom() - px(4.));
            Scene {
                source,
                edge,
                gap,
                document: d.document().clone(),
                selection: d.selected.clone(),
                history: d.editor().history_state(),
                wire: d.portable_test_wire().unwrap(),
                offset: s.scroll.offset(),
            }
        });
        (studio, cx, scene)
    }

    fn assert_unchanged(studio: &Entity<Studio>, cx: &mut VisualTestContext, scene: &Scene) {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document(), &scene.document);
            assert_eq!(d.selected, scene.selection);
            assert_eq!(d.editor().history_state(), scene.history);
            assert_eq!(d.portable_test_wire().unwrap(), scene.wire);
            assert!(!d.is_dirty() && d.editor().undo_depth() == 0);
        });
    }

    fn begin(studio: &Entity<Studio>, cx: &mut VisualTestContext, scene: &Scene) {
        cx.simulate_mouse_move(scene.source, None, Default::default());
        cx.simulate_mouse_down(scene.source, MouseButton::Left, Default::default());
        assert!(studio.read_with(cx, |s, app| s.reorder.is_some() && !app.has_active_drag()));
        assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), scene.offset);
        cx.simulate_mouse_move(scene.edge, MouseButton::Left, Default::default());
        paint(cx);
        assert!(studio.read_with(cx, |s, app| {
            s.reorder.is_some() && app.has_active_drag() && s.navigation.edge == Some(scene.edge)
        }));
        let after = studio.read_with(cx, |s, _| s.scroll.offset());
        assert_eq!(after.x, scene.offset.x);
        assert!(
            after.y < scene.offset.y,
            "the live drag did not scroll vertically"
        );
        assert_unchanged(studio, cx, scene);
    }

    fn next_testapp_tick(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
        // TestApp's display clock does not tick automatically. Drive only the
        // same existing continuation used by the real mounted drag above.
        cx.update(|w, app| studio.update(app, |s, app| s.edge_tick(w, app)));
        paint(cx);
    }

    #[gpui::test]
    fn steps_reorder_near_edge_reveals_offscreen_same_sequence_and_undoes_once(
        cx: &mut TestAppContext,
    ) {
        let (studio, cx, scene) = prepare(cx);
        begin(&studio, cx, &scene);
        let mut target = None;
        for _ in 0..96 {
            target = studio.read_with(cx, |s, _| {
                let center = s.canvas_controls.borrow()[&scene.gap].bounds.get().center();
                s.scroll.bounds().contains(&center).then_some(center)
            });
            if target.is_some() {
                break;
            }
            next_testapp_tick(&studio, cx);
        }
        let target = target.expect("real held edge scroll must reveal the permitted root gap");
        assert_unchanged(&studio, cx, &scene);
        assert_eq!(
            studio.read_with(cx, |s, _| s.scroll.offset().x),
            scene.offset.x
        );
        cx.simulate_mouse_move(target, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(target, MouseButton::Left, Default::default());
        paint(cx);
        let mut expected = scene.document.body().to_vec();
        let moved = expected.remove(0);
        expected.push(moved);
        cx.update(|w, app| {
            let s = studio.read(app);
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body(), expected.as_slice());
            assert_eq!(d.document().variables(), scene.document.variables());
            assert_eq!(d.document().revision(), scene.document.revision() + 1);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
            assert!(
                s.canvas_controls.borrow()["node-intake"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(d.editor().undo_depth(), 1);
            assert!(s.navigation.edge.is_none() && !app.has_active_drag());
        });
        cx.simulate_keystrokes("ctrl-z");
        paint(cx);
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body(), scene.document.body());
            assert_eq!(d.document().variables(), scene.document.variables());
            assert_eq!(d.editor().history_state(), scene.history);
            assert!(!d.is_dirty() && d.editor().undo_depth() == 0);
        });
    }

    #[gpui::test]
    fn steps_reorder_edge_stops_on_escape_without_mutation(cx: &mut TestAppContext) {
        let (studio, cx, scene) = prepare(cx);
        begin(&studio, cx, &scene);
        let offset = studio.read_with(cx, |s, _| s.scroll.offset());
        cx.simulate_keystrokes("escape");
        next_testapp_tick(&studio, cx);
        cx.simulate_mouse_up(scene.edge, MouseButton::Left, Default::default());
        paint(cx);
        assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), offset);
        assert!(studio.read_with(cx, |s, app| {
            s.reorder.is_none() && s.navigation.edge.is_none() && !app.has_active_drag()
        }));
        assert_unchanged(&studio, cx, &scene);
    }

    #[gpui::test]
    fn steps_reorder_edge_stops_on_lost_left_button_without_mutation(cx: &mut TestAppContext) {
        let (studio, cx, scene) = prepare(cx);
        begin(&studio, cx, &scene);
        let offset = studio.read_with(cx, |s, _| s.scroll.offset());
        cx.simulate_mouse_move(scene.edge, None, Default::default());
        next_testapp_tick(&studio, cx);
        cx.simulate_mouse_up(scene.edge, MouseButton::Left, Default::default());
        paint(cx);
        assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), offset);
        assert!(studio.read_with(cx, |s, app| {
            s.reorder.is_none() && s.navigation.edge.is_none() && !app.has_active_drag()
        }));
        assert_unchanged(&studio, cx, &scene);
    }
}

#[cfg(all(test, debug_assertions))]
mod selection_fit_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    const TAIL: &str = "fit_tail_47";
    const BLOCK_FIRST: &str = "fit_block_first";
    const BLOCK_TAIL: &str = "fit_block_tail";

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    fn mount(cx: &mut TestAppContext, compact: bool) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let example = wire["body"][0]["else"][0].clone();
        wire["body"][0]["else"] = Value::Array(
            (0..48)
                .map(|i| {
                    let mut node = example.clone();
                    node["id"] = json!(format!("fit_tail_{i:02}"));
                    node
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: actual valid synthetic If/Log workflow");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update_in(cx, |s, w, c| {
            w.activate_window();
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            w.focus(&s.focus, c);
            c.notify();
        });
        cx.run_until_parked();
        draw(cx);
        cx.update(|w, _| assert!(w.is_window_active()));
        cx.simulate_keystrokes("end ctrl-0");
        draw(cx);
        (studio, cx)
    }

    #[gpui::test]
    fn zoom_arrows_pan_only_the_focused_camera(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, true);
        let (wire, history, selected, reset, step) = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.scroll.max_offset().y > px(s.row_height()));
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.navigation.zoom_reset.get().unwrap().clone(),
                px(s.row_height()),
            )
        });
        cx.update(|w, c| w.focus(&reset, c));
        draw(cx);
        let offset = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.scroll.offset());
        cx.simulate_keystrokes("up left shift-down");
        assert_eq!(offset(cx), Point::default());
        cx.simulate_keystrokes("down");
        assert_eq!(offset(cx), point(px(0.), -step));
        cx.simulate_keystrokes("up up");
        assert_eq!(offset(cx), Point::default());
        let horizontal = studio.read_with(cx, |s, _| s.scroll.max_offset().x.min(step));
        cx.simulate_keystrokes("right");
        assert_eq!(offset(cx), point(-horizontal, px(0.)));
        cx.simulate_keystrokes("left down");
        assert_eq!(offset(cx), point(px(0.), -step));
        // GPUI activates a focused button on release.
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Zoom)));
        // The last choice is 100%, from the start of the workflow.
        cx.simulate_keystrokes("end enter");
        draw(cx);
        assert_eq!(offset(cx), Point::default());
        cx.simulate_keystrokes("down");
        assert_eq!(offset(cx), point(px(0.), -step));
        cx.simulate_keystrokes("ctrl-0");
        draw(cx);
        assert_eq!(offset(cx), Point::default());
        cx.update(|w, c| {
            assert!(reset.is_focused(w));
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.selected, selected);
        });
        studio.update_in(cx, |s, w, c| w.focus(&s.layout_trigger, c));
        draw(cx);
        cx.simulate_keystrokes("down");
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Layout)));
        assert_eq!(offset(cx), Point::default());
    }

    #[gpui::test]
    fn zoom_arrows_refuse_retired_visit_and_character_input(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, false);
        studio.update_in(cx, |s, w, c| {
            w.focus(s.navigation.zoom_reset.get().unwrap(), c)
        });
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            let draft = DraftPin::current(s).unwrap();
            let retired = s.navigation.fit_visit.clone();
            s.cancel_navigation();
            let mut event = KeyDownEvent {
                keystroke: gpui::Keystroke::parse("down").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            s.pan_from_zoom(&draft, &retired, &event, w, c);
            event.prefer_character_input = true;
            s.pan_from_zoom(&draft, &s.navigation.fit_visit, &event, w, c);
            assert_eq!(s.scroll.offset(), Point::default());
        });
        draw(cx);
        cx.simulate_keystrokes("down");
        assert!(studio.read_with(cx, |s, _| s.scroll.offset().y < px(0.)));
    }

    fn actual_fit_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = mount(cx, compact);
        if compact {
            // Real existing zoom action; create a node too wide for the
            // compact aperture before invoking the visible Fit Selection.
            for _ in 0..8 {
                cx.dispatch_action(ZoomIn);
                draw(cx);
            }
        }
        let (wire, history, width_before, height_before) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let aperture = s.scroll.bounds();
            let controls = s.canvas_controls.borrow();
            let node = &controls[&format!("node-{TAIL}")];
            let bounds = node.bounds.get();
            assert!(d.view == View::Flowchart);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TAIL);
            assert!(node.drawn && node.focus.is_focused(w) && node.focus.is_rendered(w));
            assert!(
                !aperture.intersects(&bounds),
                "SETUP: selected step is outside the actual Flowchart viewport"
            );
            if compact {
                assert!(
                    bounds.size.width > aperture.size.width - px(16.)
                        || bounds.size.height > aperture.size.height - px(16.),
                    "SETUP: compact selection needs a smaller zoom"
                );
            }
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                bounds.size.width,
                bounds.size.height,
            )
        });
        let button = zoom_choice(cx, "view.fit-selection")
            .expect("SETUP: actual mounted Camera Fit Selection");
        cx.update(|w, _| {
            assert!(
                button.size.width > px(0.)
                    && button.left() >= px(0.)
                    && button.top() >= px(0.)
                    && button.right() <= w.viewport_size().width
                    && button.bottom() <= w.viewport_size().height
            );
        });
        cx.simulate_click(button.center(), Default::default());
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let bounds = controls[&format!("node-{TAIL}")].bounds.get();
            let area = s.flow_bounds().unwrap();
            assert!(
                area.contains(&bounds.center())
                    && bounds.left() >= area.left() - px(1.)
                    && bounds.right() <= area.right() + px(1.)
                    && bounds.top() >= area.top() - px(1.)
                    && bounds.bottom() <= area.bottom() + px(1.),
                "selected node should fully fit the real Designer aperture: {bounds:?} / {area:?}"
            );
            if compact {
                assert!(bounds.size.width < width_before || bounds.size.height < height_before);
            }
            assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
            assert!(d.view == View::Flowchart);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TAIL);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
        cx.simulate_keystrokes("f");
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(matches!(s.camera, Camera::Fit));
            assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
            assert_eq!(s.scroll.offset(), Point::default());
        });
    }

    #[gpui::test]
    fn fit_selection_reaches_real_offscreen_node_en_wide(cx: &mut TestAppContext) {
        actual_fit_journey(cx, false);
    }

    #[gpui::test]
    fn fit_selection_reaches_real_offscreen_node_vi_compact(cx: &mut TestAppContext) {
        actual_fit_journey(cx, true);
    }

    #[gpui::test]
    fn fit_selection_refuses_retired_paint_and_steps(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, false);
        let old = studio.read_with(cx, |s, c| s.fit_selection_paint(c).unwrap());
        cx.simulate_keystrokes("home");
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            let before = s.scroll.offset();
            let selected = s.document.editable().unwrap().selected.clone();
            assert_ne!(selected.as_ref(), Some(&old.node));
            // Deliberately inject the retired painted action at its guarded
            // endpoint. The UI view changes below use the public commands.
            s.fit_selection(&old, w, c);
            assert_eq!(s.scroll.offset(), before);
            assert!(matches!(s.camera, Camera::Actual));
            assert_eq!(s.document.editable().unwrap().selected, selected);
        });
        cx.simulate_keystrokes("alt-3");
        draw(cx);
        assert!(cx.debug_bounds("zoom-reset").is_none());
        studio.update_in(cx, |s, w, c| {
            let before = s.scroll.offset();
            s.fit_selection(&old, w, c);
            assert_eq!(s.scroll.offset(), before);
            assert!(matches!(s.camera, Camera::Actual));
        });
        cx.simulate_keystrokes("alt-1 end ctrl-0");
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            let fresh = s.fit_selection_paint(c).unwrap();
            let offset = s.scroll.offset();
            assert!(old.draft.matches(s));
            assert_eq!(fresh.node, old.node);
            assert_eq!(fresh.focus, old.focus);
            assert!(!Rc::ptr_eq(&fresh.visit, &old.visit));
            s.fit_selection(&old, w, c);
            assert_eq!(s.scroll.offset(), offset, "retired same-view visit");
            // A direct stale-receipt negative, with a real fresh click below.
        });
        choose_zoom(cx, "view.fit-selection");
        draw(cx);
        studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            let node = &controls[&format!("node-{TAIL}")];
            assert!(s.scroll.bounds().contains(&node.bounds.get().center()));
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
    }

    fn mount_block(
        cx: &mut TestAppContext,
        compact: bool,
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        mount_block_with_len(cx, compact, 2)
    }

    fn mount_block_with_len(
        cx: &mut TestAppContext,
        compact: bool,
        members: usize,
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        studio.update(cx, |s, _| s.choices.one_line = true);
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let mut nested = wire["body"][0].clone();
        let action = wire["body"][0]["else"][0].clone();
        let log = |id: &str| {
            let mut log = action.clone();
            log["id"] = json!(id);
            log
        };
        nested["id"] = json!("fit_block_if");
        nested["then"] = json!([log("fit_opposite_one"), log("fit_opposite_two")]);
        let mut branch = vec![log(BLOCK_FIRST)];
        branch.extend((1..members - 1).map(|i| log(&format!("fit_block_middle_{i}"))));
        branch.push(log(BLOCK_TAIL));
        nested["else"] = Value::Array(branch);
        let mut outer = (0..14)
            .map(|index| log(&format!("fit_outer_{index}")))
            .collect::<Vec<_>>();
        outer.push(nested);
        wire["body"][0]["else"] = Value::Array(outer);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: actual portable nested If/Log document");
        };
        cx.simulate_resize(if compact {
            // Smallest qualified size whose R4 footer still mounts block framing.
            size(px(640.), px(480.))
        } else {
            size(px(1320.), px(820.))
        });
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            w.activate_window();
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            w.focus(&s.focus, c);
            c.notify();
        });
        cx.run_until_parked();
        draw(cx);
        cx.update(|w, _| assert!(w.is_window_active(), "SETUP: active mounted window"));
        cx.simulate_keystrokes(if compact {
            "alt-4 end ctrl-0"
        } else {
            "alt-1 end ctrl-0"
        });
        draw(cx);
        (studio, cx)
    }

    /// Overview opens over or under the graph, by the width there is.
    #[gpui::test]
    fn canvas_buttons_stand_still_and_the_map_stays_open(cx: &mut TestAppContext) {
        for (width, height, place) in [
            (1600., 820., "flowchart-overview-inset"),
            (800., 620., "flowchart-overview-map"),
            (420., 560., "flowchart-overview-bottom-strip"),
            (420., 400., "flowchart-overview-bottom-strip"),
        ] {
            let (studio, cx) = mount_block(cx, false);
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            draw(cx);
            let buttons = |cx: &mut VisualTestContext| {
                [
                    "flowchart-overview-toggle",
                    "canvas-layout",
                    "zoom-out",
                    "zoom-reset",
                    "zoom-in",
                ]
                .map(|id| {
                    cx.debug_bounds(id)
                        .unwrap_or_else(|| panic!("{width}: {id}"))
                })
            };
            let settle = |cx: &mut VisualTestContext| {
                for _ in 0..3 {
                    cx.update(|w, c| {
                        w.simulate_next_frame(c);
                        w.draw(c).clear(c);
                    });
                }
            };
            let zoom = |cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    let pane = s.flow_bounds().unwrap().size;
                    s.camera.scale(
                        s.navigation.extent.get(),
                        (pane.width.into(), pane.height.into()),
                    )
                })
            };
            let before = buttons(cx);
            let press = |cx: &mut VisualTestContext, index: usize| {
                cx.simulate_click(before[index].center(), Default::default());
                settle(cx);
            };
            press(cx, 0);
            let map = cx.debug_bounds("flowchart-overview-map").unwrap();
            assert!(cx.debug_bounds(place).is_some(), "{width}: {place}");
            assert_eq!(buttons(cx), before, "{width}: open");
            for button in before {
                assert!(!button.intersects(&map), "{width}: {button:?} over {map:?}");
            }
            choose_zoom(cx, "view.actual-size");
            settle(cx);
            assert_eq!((zoom(cx), buttons(cx)), (1., before), "{width}: 100%");
            // Two presses at one place are two steps.
            press(cx, 4);
            press(cx, 4);
            assert_eq!((zoom(cx), buttons(cx)), (1.2, before), "{width}: +");
            assert!(
                cx.debug_bounds(place).is_some(),
                "{width}: zoom keeps the map"
            );
            for menu in [1, 3] {
                press(cx, menu);
                assert!(studio.read_with(cx, |s, _| s.menu.is_some()), "{width}");
                assert_eq!(buttons(cx), before, "{width}: menu {menu}");
                assert_eq!(cx.debug_bounds("flowchart-overview-map"), Some(map));
                cx.simulate_keystrokes("escape");
                settle(cx);
                assert_eq!(buttons(cx), before, "{width}: menu {menu} closed");
                assert!(cx.debug_bounds(place).is_some());
            }
            // The map works on at the new zoom.
            let offset = studio.read_with(cx, |s, _| s.scroll.offset());
            let edge = cx.debug_bounds("flowchart-overview-map").unwrap();
            cx.simulate_click(
                edge.origin + point(edge.size.width / 2., px(8.)),
                Default::default(),
            );
            cx.simulate_click(
                edge.origin + point(edge.size.width / 2., edge.size.height - px(8.)),
                Default::default(),
            );
            settle(cx);
            assert_ne!(
                studio.read_with(cx, |s, _| s.scroll.offset()),
                offset,
                "{width}"
            );
            press(cx, 0);
            assert!(
                cx.debug_bounds(place).is_none(),
                "{width}: the same button closes it"
            );
            assert_eq!(buttons(cx), before, "{width}: closed");
        }
    }

    #[gpui::test]
    fn ctrl_wheel_above_the_footer_zooms_around_the_pointer(cx: &mut TestAppContext) {
        let (studio, cx) = mount_block(cx, false);
        cx.simulate_resize(size(px(1024.), px(620.)));
        draw(cx);
        choose_zoom(cx, "view.actual-size");
        draw(cx);
        let bar = cx.debug_bounds("camera-footer").unwrap();
        let world = |cx: &mut VisualTestContext, at: Point<Pixels>| {
            studio.read_with(cx, |s, _| {
                let pane = s.flow_bounds().unwrap().size;
                let zoom = s.camera.scale(
                    s.navigation.extent.get(),
                    (pane.width.into(), pane.height.into()),
                );
                let origin = s.world_to_screen((0., 0.)).unwrap();
                (
                    f32::from(at.x - origin.x) / zoom,
                    f32::from(at.y - origin.y) / zoom,
                    zoom,
                )
            })
        };
        // In the middle of a long graph, so that no edge holds the view back.
        studio.update_in(cx, |s, w, _| {
            let max = s.scroll.max_offset();
            s.scroll_to(point(-max.x / 2., -max.y / 2.), w);
        });
        draw(cx);
        let turn = |cx: &mut VisualTestContext, at: Point<Pixels>| {
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Lines(point(0., 1.)),
                modifiers: gpui::Modifiers::control(),
                ..Default::default()
            });
            draw(cx);
        };
        let beside = point(bar.left() - px(60.), bar.top() - px(20.));
        let before = world(cx, beside);
        turn(cx, beside);
        let after = world(cx, beside);
        assert!(after.2 > before.2, "{before:?} {after:?}");
        assert!(
            (after.0 - before.0).abs() < 1. && (after.1 - before.1).abs() < 1.,
            "{before:?} {after:?}"
        );
        // Over the buttons the wheel does nothing, as before.
        turn(cx, bar.center());
        assert_eq!(world(cx, beside), after);
    }

    #[gpui::test]
    fn canvas_buttons_stay_in_the_corner_with_every_zoom_choice_in_en_and_vi(
        cx: &mut TestAppContext,
    ) {
        for compact in [true, false] {
            let (studio, cx) = mount_block(cx, compact);
            let before = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            let locale = if compact { Locale::Vi } else { Locale::En };
            for (width, height) in [
                (352., 430.),
                (480., 430.),
                (480., 390.),
                (800., 390.),
                (640., 820.),
                (800., 820.),
                (1024., 820.),
                (1280., 820.),
                (1600., 820.),
            ] {
                cx.simulate_resize(size(px(width), px(height)));
                draw(cx);
                // One row at the end of the canvas, beside the right panel.
                let (pane, canvas) =
                    studio.read_with(cx, |s, _| (s.flow_bounds().unwrap(), s.scroll.bounds()));
                let bar = cx.debug_bounds("camera-footer").unwrap();
                // Camera controls occupy a small region at the end of the aperture.
                assert!(cx.debug_bounds("lower-bar").is_none());
                let footer = cx.debug_bounds("designer-camera-strip").unwrap();
                assert!(!footer.intersects(&pane), "{width}: {bar:?}");
                assert!(footer.contains(&bar.center()));
                assert!(bar.right() <= canvas.right() - px(6.));
                assert!(bar.bottom() <= footer.bottom() && footer.bottom() <= canvas.bottom());
                assert!(bar.left() >= pane.left(), "{width}: {bar:?} / {pane:?}");
                let mut order = vec![
                    "flowchart-overview-toggle",
                    "canvas-layout",
                    "zoom-out",
                    "zoom-reset",
                    "zoom-in",
                ];
                let fit = cx.debug_bounds("canvas-fit").is_some();
                if fit {
                    order.insert(2, "canvas-fit");
                }
                let mut last = bar.origin;
                for selector in order {
                    let Some(target) = cx.debug_bounds(selector) else {
                        assert_eq!(selector, "flowchart-overview-toggle");
                        continue;
                    };
                    assert!(
                        target.size.width >= px(28.) && target.size.height >= px(28.),
                        "{selector} at {width}: {target:?}"
                    );
                    assert!(target.right() <= bar.right() && target.bottom() <= bar.bottom());
                    assert!(target.left() >= last.x, "{selector} at {width}");
                    last = target.bottom_right();
                }
                // The small band has room for a strip of its own only when a
                // usable canvas remains.
                let available = if pane.size.width <= px(460.) {
                    pane.size.width >= px(224.) && pane.size.height >= px(192.)
                } else {
                    pane.size.height >= px(230.)
                };
                assert_eq!(
                    cx.debug_bounds("flowchart-overview-toggle").is_some(),
                    available,
                    "{width}"
                );
                // Fit stands in one place: its button, or the menu where a
                // row has no room for that.
                assert!(fit || width < 640., "{width}");
                assert_eq!(zoom_choice(cx, "view.fit").is_none(), fit);
                // Every choice of the menu is in the window and works.
                for id in [
                    "view.fit-selection",
                    "view.fit-current-block",
                    "view.actual-size",
                ] {
                    let row = match cx.debug_bounds(id) {
                        Some(row) => row,
                        None => zoom_choice(cx, id).unwrap(),
                    };
                    cx.update(|w, _| {
                        assert!(row.left() >= px(0.) && row.top() >= px(0.));
                        assert!(row.right() <= w.viewport_size().width);
                        assert!(row.bottom() <= bar.top() || row.right() <= bar.left());
                    });
                }
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert_eq!(s.locale, locale);
                    for cmd in [
                        crate::studio::palette::Command::Fit,
                        crate::studio::palette::Command::FitSelection,
                        crate::studio::palette::Command::FitBlock,
                        crate::studio::palette::Command::ActualSize,
                    ] {
                        assert_eq!(s.reason(cmd), None);
                    }
                    let all: Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let nodes = all["nodes"].as_object().unwrap();
                    let name = crate::studio::palette::Command::Fit.label(locale);
                    assert!(
                        nodes
                            .values()
                            .any(|n| n["aria"]["role"] == "MenuItem" && n["aria"]["label"] == name)
                            != fit
                    );
                    let zoom = locale.label(ZOOM);
                    assert!(
                        nodes
                            .values()
                            .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == zoom)
                    );
                });
                cx.simulate_keystrokes("escape");
                draw(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.menu.is_none());
                    assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
                });
            }
            choose_zoom(cx, "view.fit");
            draw(cx);
            studio.read_with(cx, |s, _| assert!(matches!(s.camera, Camera::Fit)));
            choose_zoom(cx, "view.actual-size");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert!(matches!(s.camera, Camera::Actual));
                assert_eq!(
                    (
                        d.portable_test_wire().unwrap(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    before
                );
            });
        }
    }

    #[gpui::test]
    fn the_end_of_the_canvas_scrolls_clear_of_its_buttons(cx: &mut TestAppContext) {
        for compact in [true, false] {
            let (studio, cx) = mount_block(cx, compact);
            for _ in 0..6 {
                cx.dispatch_action(ZoomIn);
                draw(cx);
            }
            studio.update_in(cx, |s, w, _| {
                let max = s.scroll.max_offset();
                s.scroll_to(point(-max.x, -max.y), w);
            });
            draw(cx);
            assert!(cx.debug_bounds("lower-bar").is_none());
            let bar = cx.debug_bounds("designer-camera-strip").unwrap();
            studio.read_with(cx, |s, _| {
                let end = s.world_to_screen(s.navigation.extent.get()).unwrap();
                let pane = s.flow_bounds().unwrap();
                assert!(!bar.intersects(&pane), "{bar:?} / {pane:?}");
                let left = [end.x - pane.right(), end.y - pane.bottom()];
                assert!(
                    left.map(|gap| gap.abs() <= px(1.)) == [true; 2],
                    "{end:?} / {pane:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn tab_reaches_the_canvas_between_actions_and_properties(cx: &mut TestAppContext) {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum At {
            Action,
            Button,
            Data,
            Step,
            Else,
        }
        let (studio, cx) = mount_block(cx, false);
        cx.simulate_resize(size(px(1440.), px(900.)));
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            assert!(s.show_panel(Panel::Actions, w) && s.show_panel(Panel::Properties, w));
            w.focus(s.zoom_trigger(c), c);
        });
        let mut walk = vec![];
        for _ in 0..400 {
            let (at, home) = studio.update_in(cx, |s, w, c| {
                let step =
                    s.canvas_controls.borrow().iter().any(|(id, control)| {
                        id.starts_with("node-") && control.focus.is_focused(w)
                    });
                let action = s
                    .library_key_stops(w, c)
                    .iter()
                    .any(|(.., focus)| focus.is_focused(w));
                let home = s.zoom_trigger(c).is_focused(w);
                let button = home || s.layout_trigger.is_focused(w);
                let at = match (action, button, step) {
                    (true, ..) => At::Action,
                    (_, true, _) => At::Button,
                    (.., true) => At::Step,
                    _ if s.sheet.data_tab.is_focused(w) => At::Data,
                    _ => At::Else,
                };
                (at, home)
            });
            if home && !walk.is_empty() {
                break;
            }
            walk.push(at);
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        let first = |at| walk.iter().position(|a| *a == at).unwrap();
        let last = |at| walk.iter().rposition(|a| *a == at).unwrap();
        // From percentage, visit plus and the insertion point before the
        // first step, then Properties. The left panel begins with its tabs.
        assert!(first(At::Step) <= 4, "{walk:?}");
        assert!(last(At::Step) + 3 < first(At::Data), "{walk:?}");
        assert!(first(At::Data) < first(At::Action), "{walk:?}");
        assert!(walk.len() - last(At::Action) <= 10, "{walk:?}");
    }

    fn block_paint(s: &Studio, c: &App) -> FitBlockPaint {
        let source = Rc::new(
            s.fit_selection_paint(c)
                .expect("SETUP: selected painted card"),
        );
        let scope = s
            .fit_block_scope(&source)
            .expect("SETUP: selected nested block");
        FitBlockPaint { source, scope }
    }

    fn actual_fit_block_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = mount_block(cx, compact);
        let (wire, history, fits_at_readable_floor) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let paint = block_paint(s, c);
            assert_eq!(paint.source.node.as_str(), BLOCK_TAIL);
            assert_eq!(paint.scope.len(), 2);
            assert_eq!(paint.scope[0].parent.as_str(), "has_attachment");
            assert_eq!(paint.scope[1].parent.as_str(), "fit_block_if");
            assert!(paint.scope.iter().all(|step| step.branch == Branch::Else));
            assert!(paint.source.focus.is_focused(w));
            let bounds = s
                .current_fit_block_bounds(&paint, w, c)
                .expect("SETUP: all mounted measurements");
            let controls = s.canvas_controls.borrow();
            let first = controls[&format!("node-{BLOCK_FIRST}")].bounds.get();
            let last = controls[&format!("node-{BLOCK_TAIL}")].bounds.get();
            let opposite = controls["node-fit_opposite_one"].bounds.get();
            assert!(bounds.contains(&first.center()) && bounds.contains(&last.center()));
            assert!(!bounds.contains(&opposite.center()));
            let viewport = s.flow_bounds().unwrap();
            assert!(
                !viewport.contains(&last.center()),
                "SETUP: target block is offscreen"
            );
            if compact {
                // The target is offscreen above; a block wider than the readable
                // floor allows belongs to the too-large test.
                assert_eq!(d.editor().orientation(), Orientation::Horizontal);
            } else {
                assert_eq!(d.editor().orientation(), Orientation::Vertical);
            }
            let zoom = s.camera.scale(
                s.navigation.extent.get(),
                (viewport.size.width.into(), viewport.size.height.into()),
            );
            let fits_at_readable_floor = bounds.size.width * READABLE_FIT_MIN / zoom
                <= viewport.size.width - px(16.)
                && bounds.size.height * READABLE_FIT_MIN / zoom <= viewport.size.height - px(16.);
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                fits_at_readable_floor,
            )
        });
        let button =
            zoom_choice(cx, "view.fit-current-block").expect("actual mounted Camera control");
        let selection = cx
            .debug_bounds("view.fit-selection")
            .expect("existing Fit Selection");
        assert!(selection.bottom() <= button.top());
        cx.update(|w, _| {
            assert!(button.left() >= px(0.) && button.top() >= px(0.));
            assert!(
                button.right() <= w.viewport_size().width
                    && button.bottom() <= w.viewport_size().height
            );
        });
        let label = if compact {
            "Vừa nhánh hiện tại"
        } else {
            "Fit current block"
        };
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "MenuItem" && node["aria"]["label"] == label
            }));
        });
        cx.simulate_click(button.center(), Default::default());
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let area = s.flow_bounds().unwrap();
            let controls = s.canvas_controls.borrow();
            if fits_at_readable_floor {
                for id in [BLOCK_FIRST, BLOCK_TAIL] {
                    let bounds = controls[&format!("node-{id}")].bounds.get();
                    assert!(
                        bounds.left() >= area.left() - px(1.)
                            && bounds.right() <= area.right() + px(1.)
                            && bounds.top() >= area.top() - px(1.)
                            && bounds.bottom() <= area.bottom() + px(1.),
                        "whole readable current block must fit: {id} {bounds:?} / {area:?}"
                    );
                }
            } else {
                let bounds = controls[&format!("node-{BLOCK_TAIL}")].bounds.get();
                assert!(area.contains(&bounds.center()));
            }
            assert_eq!(
                s.current_local_fit_feedback(c).unwrap().1,
                !fits_at_readable_floor
            );
            assert!(
                s.camera.scale(
                    s.navigation.extent.get(),
                    (area.size.width.into(), area.size.height.into())
                ) >= READABLE_FIT_MIN
            );
            assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_TAIL);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });

        // Both incumbent actions remain independently reachable.
        choose_zoom(cx, "view.fit-selection");
        draw(cx);
        cx.simulate_keystrokes("f");
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(matches!(s.camera, Camera::Fit));
            assert_eq!(s.scroll.offset(), Point::default());
            assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
        });
    }

    #[gpui::test]
    fn flowchart_overview_pans_the_real_viewport_without_editing(cx: &mut TestAppContext) {
        let (studio, cx) = mount_block(cx, false);
        // Both stock side docks can be open; require a wide actual canvas,
        // not just a wide-ish outer application window.
        cx.simulate_resize(size(px(1600.), px(900.)));
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.flow_bounds().unwrap().size.width >= px(720.)));
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                s.camera_pose(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        });
        assert!(cx.debug_bounds("flowchart-overview-map").is_none());
        let toggle = cx
            .debug_bounds("flowchart-overview-toggle")
            .unwrap()
            .center();
        cx.simulate_mouse_move(toggle, None, Default::default());
        cx.simulate_mouse_down(toggle, MouseButton::Left, Default::default());
        draw(cx);
        let opener = cx.update(|w, c| w.focused(c).unwrap());
        cx.simulate_mouse_up(toggle, MouseButton::Left, Default::default());
        draw(cx);
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
        let map = cx.debug_bounds("flowchart-overview-map").unwrap();
        let aperture = cx.debug_bounds("flowchart-overview-aperture").unwrap();
        assert!(map.contains(&aperture.center()));
        assert!(studio.read_with(cx, |s, _| s.camera_pose()) == before.0);
        cx.simulate_keystrokes("delete ctrl-d alt-down ctrl-z");
        draw(cx);
        assert!(
            studio.read_with(cx, |s, _| s
                .document
                .editable()
                .unwrap()
                .portable_test_wire()
                .unwrap())
                == before.1
        );
        cx.simulate_click(
            point(map.center().x, map.bottom() - px(12.)),
            Default::default(),
        );
        draw(cx);
        let after = studio.read_with(cx, |s, _| s.camera_pose());
        assert!(after.camera == before.0.camera && after.offset.y < before.0.offset.y);
        assert!(
            cx.debug_bounds("flowchart-overview-aperture")
                .unwrap()
                .top()
                > aperture.top()
        );
        // Actual mounted overview focus receives arrows, not the workflow node.
        cx.simulate_keystrokes("up");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.scroll.offset().y) > after.offset.y);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("flowchart-overview-map").is_none());
        cx.update(|w, _| assert!(opener.is_focused(w)));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.camera == before.0.camera);
            assert_eq!(draft.portable_test_wire().unwrap(), before.1);
            assert_eq!(draft.editor().history_state(), before.2);
            assert_eq!(draft.selected, before.3);
        });
        cx.simulate_resize(size(px(352.), px(320.)));
        draw(cx);
        let pane = studio.read_with(cx, |s, _| s.flow_bounds().unwrap());
        assert_eq!(
            cx.debug_bounds("flowchart-overview-toggle").is_some(),
            pane.size.width >= px(224.) && pane.size.height >= px(192.)
        );
    }

    #[gpui::test]
    fn flowchart_overview_outline_drag_pans_once_and_retires_after_lost_button(
        cx: &mut TestAppContext,
    ) {
        let (studio, cx) = mount_block(cx, false);
        cx.simulate_resize(size(px(1600.), px(900.)));
        draw(cx);
        let toggle = cx
            .debug_bounds("flowchart-overview-toggle")
            .expect("wide Overview")
            .center();
        cx.simulate_click(toggle, Default::default());
        draw(cx);
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
        let (before, selected, wire, history) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                s.camera_pose(),
                d.selected.clone(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });
        let start_at_outline = |cx: &mut VisualTestContext| {
            let outline = cx
                .debug_bounds("flowchart-overview-aperture")
                .expect("real viewport outline");
            // Do not grab its center: a leaked mouse-up click would recenter
            // this off-center position and change the pose again.
            point(
                outline.center().x,
                outline.top() + outline.size.height * 0.25,
            )
        };
        for lose_button in [false, true] {
            let start = start_at_outline(cx);
            let moved = start + point(px(0.), px(14.));
            let offset = studio.read_with(cx, |s, _| s.scroll.offset());
            cx.simulate_mouse_move(start, None, Default::default());
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
            draw(cx);
            let after = studio.read_with(cx, |s, _| s.scroll.offset());
            assert!(after.y < offset.y && after.x == offset.x);
            let end = if lose_button {
                let point = moved + point(px(0.), px(12.));
                cx.simulate_mouse_move(point, None, Default::default());
                draw(cx);
                assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), after);
                point
            } else {
                moved
            };
            cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
            draw(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(s.scroll.offset(), after, "release must not recenter");
                assert!(s.camera == before.camera);
                assert_eq!(d.selected, selected);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
        }
    }

    #[gpui::test]
    fn flowchart_overview_applies_coalesced_release_without_recentering(cx: &mut TestAppContext) {
        let (studio, cx) = mount_block(cx, false);
        cx.simulate_resize(size(px(1600.), px(900.)));
        draw(cx);
        let toggle = cx
            .debug_bounds("flowchart-overview-toggle")
            .unwrap()
            .center();
        cx.simulate_click(toggle, Default::default());
        draw(cx);
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });

        let (before, selected, wire, history) = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                s.camera_pose(),
                draft.selected.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        let mut offsets = Vec::new();
        for send_move in [true, false] {
            let outline = cx.debug_bounds("flowchart-overview-aperture").unwrap();
            let start = point(
                outline.center().x,
                outline.top() + outline.size.height * 0.25,
            );
            let end = start + point(px(0.), px(14.));
            cx.simulate_mouse_move(start, None, Default::default());
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            if send_move {
                cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
                draw(cx);
            }
            cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
            draw(cx);
            let after = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.camera == before.camera);
                assert_eq!(draft.selected, selected);
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
                s.scroll.offset()
            });
            assert!(after.y < before.offset.y && after.x == before.offset.x);
            offsets.push(after);
            if send_move {
                studio.update_in(cx, |s, w, c| {
                    assert!(s.scroll_to(before.offset, w));
                    c.notify();
                });
                draw(cx);
            }
        }
        assert_eq!(offsets[0], offsets[1], "coalescing must not jump the map");
    }

    #[gpui::test]
    fn flowchart_overview_keyboard_pages_the_viewport_in_both_orientations(
        cx: &mut TestAppContext,
    ) {
        for horizontal in [false, true] {
            let (studio, cx) = mount_block(cx, false);
            cx.simulate_resize(size(px(1600.), px(900.)));
            if horizontal {
                cx.simulate_keystrokes("alt-4 end ctrl-0");
            }
            draw(cx);
            let (reset, before, selected, wire, history) = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    draft.editor().orientation(),
                    if horizontal {
                        Orientation::Horizontal
                    } else {
                        Orientation::Vertical
                    }
                );
                let viewport = s.flow_bounds().unwrap();
                assert!(viewport.size.width >= px(720.));
                (
                    s.navigation.zoom_reset.get().unwrap().clone(),
                    s.camera_pose(),
                    draft.selected.clone(),
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                )
            });

            cx.update(|window, app| window.focus(&reset, app));
            draw(cx);
            // The overview trigger is in the framing group, before the zoom
            // group and its readout. Deliberately enter the map by keyboard, not click.
            for _ in 0..8 {
                cx.simulate_keystrokes("shift-tab");
                draw(cx);
                if studio.update_in(cx, |s, w, _| s.navigation.overview.toggle_is_focused(w)) {
                    break;
                }
            }
            studio.update_in(cx, |s, w, _| {
                assert!(s.navigation.overview.toggle_is_focused(w));
            });
            let enter = gpui::Keystroke::parse("enter").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            draw(cx);
            assert!(cx.debug_bounds("flowchart-overview-map").is_none());
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
            draw(cx);
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.draw(c).clear(c);
            });
            assert!(cx.debug_bounds("flowchart-overview-map").is_some());
            let (page, last) = studio.read_with(cx, |s, _| {
                let viewport = s.flow_bounds().unwrap();
                let extent = s.scroll.max_offset();
                let row = px(s.row_height());
                let (span, maximum) = if horizontal {
                    (viewport.size.width, extent.x)
                } else {
                    (viewport.size.height, extent.y)
                };
                assert!(maximum > span);
                (-(span - 2. * row).max(row), -maximum)
            });
            let map_focus = cx.update(|w, c| w.focused(c).unwrap());
            let at = |axis| {
                if horizontal {
                    point(axis, before.offset.y)
                } else {
                    point(before.offset.x, axis)
                }
            };

            for (key, expected) in [
                ("shift-pagedown", before.offset),
                ("pagedown", at(page)),
                ("pageup", before.offset),
                ("end", at(last)),
                ("home", before.offset),
            ] {
                cx.simulate_keystrokes(key);
                draw(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let draft = s.document.editable().unwrap();
                    assert_eq!(s.scroll.offset(), expected, "{key}");
                    assert!(s.camera == before.camera && map_focus.is_focused(w));
                    assert_eq!(draft.selected, selected);
                    assert_eq!(draft.portable_test_wire().unwrap(), wire);
                    assert_eq!(draft.editor().history_state(), history);
                });
            }
        }
    }

    #[gpui::test]
    fn camera_readout_pages_and_reaches_edges_without_moving_the_workflow_selection(
        cx: &mut TestAppContext,
    ) {
        for compact in [false, true] {
            let (studio, cx) = mount_block(cx, compact);
            let (control, orientation, start, camera, wire, history) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let limit = s.scroll.max_offset();
                let viewport = s.flow_bounds().unwrap();
                let orientation = d.editor().orientation();
                assert_eq!(
                    orientation,
                    if compact {
                        Orientation::Horizontal
                    } else {
                        Orientation::Vertical
                    }
                );
                let start = if compact {
                    assert!(limit.x > viewport.size.width);
                    point(px(0.), -limit.y.min(px(20.)))
                } else {
                    assert!(limit.y > viewport.size.height);
                    point(-limit.x.min(px(20.)), px(0.))
                };
                s.scroll.set_offset(start);
                let control = s.navigation.zoom_reset.get().unwrap().clone();
                assert!(control.is_rendered(w));
                (
                    control,
                    orientation,
                    start,
                    s.camera,
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                )
            });
            cx.update(|w, c| w.focus(&control, c));
            draw(cx);
            let expected_page = studio.read_with(cx, |s, _| {
                let viewport = s.flow_bounds().unwrap();
                let row = px(s.row_height());
                let span = if compact {
                    viewport.size.width
                } else {
                    viewport.size.height
                };
                let offset = -(span - row * 2.).max(row);
                if compact {
                    point(offset, start.y)
                } else {
                    point(start.x, offset)
                }
            });
            cx.simulate_keystrokes("pagedown");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(control.is_focused(w) && expected_page != start);
                assert_eq!(s.scroll.offset(), expected_page);
            });
            cx.simulate_keystrokes("pageup");
            draw(cx);
            assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), start);
            cx.simulate_keystrokes("end");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let max = s.scroll.max_offset();
                assert_eq!(
                    s.scroll.offset(),
                    if compact {
                        point(-max.x, start.y)
                    } else {
                        point(start.x, -max.y)
                    }
                );
            });
            cx.simulate_keystrokes("home");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(s.scroll.offset(), start);
                assert!(s.camera == camera && control.is_focused(w));
                assert_eq!(d.editor().orientation(), orientation);
                assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_TAIL);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
        }
    }

    #[gpui::test]
    fn camera_returns_to_prior_pose_after_local_fit_en_and_vi(cx: &mut TestAppContext) {
        for compact in [false, true] {
            let (studio, cx) = mount_block(cx, compact);
            let (before, wire, history) = cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                (
                    s.camera_pose(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                )
            });
            assert!(cx.debug_bounds("view.return-from-local-fit").is_none());
            choose_zoom(cx, "view.fit-current-block");
            draw(cx);
            // The menu gave the keyboard back to the percentage it hangs on.
            let owner = cx.update(|w, c| {
                let owner = w.focused(c).unwrap();
                assert!(studio.read(c).navigation.zoom_reset.get() == Some(&owner));
                owner
            });
            let return_button = cx.debug_bounds("view.return-from-local-fit").unwrap();
            let restore = cx.update(|w, c| {
                let s = studio.read(c);
                let restore = s.navigation.fit_return.borrow().clone().unwrap();
                assert!(s.camera_pose() != before && restore.before == before);
                assert!(s.fit_return_is_current(&restore, c));
                assert!(owner.is_focused(w) && restore.focus.is_rendered(w));
                assert!(
                    return_button.left() >= px(0.)
                        && return_button.right() <= w.viewport_size().width
                );
                let label = if compact {
                    "Về góc nhìn trước"
                } else {
                    "Return to previous view"
                };
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                }));
                restore
            });
            if compact {
                // Exercise the same real focus/Enter route as keyboard activation.
                cx.update(|w, c| w.focus(&restore.focus, c));
                draw(cx);
                let key = gpui::Keystroke::parse("enter").unwrap();
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: key.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                draw(cx);
                assert!(studio.read_with(cx, |s, _| s.navigation.fit_return.borrow().is_some()));
                cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
            } else {
                cx.simulate_click(return_button.center(), Default::default());
            }
            draw(cx);
            assert!(cx.debug_bounds("view.return-from-local-fit").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.camera_pose() == before);
                assert!(s.navigation.fit_return.borrow().is_none());
                if compact {
                    assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
                } else {
                    assert!(owner.is_focused(w));
                }
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_TAIL);
            });
        }
    }

    #[gpui::test]
    fn too_large_branch_fit_reveals_selected_step_truthfully_and_returns(cx: &mut TestAppContext) {
        for compact in [false, true] {
            let (studio, cx) = mount_block_with_len(cx, compact, 76);
            let (before, wire, history, dirty_before, undo_before) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let p = block_paint(s, c);
                let viewport = s.flow_bounds().unwrap();
                let block = s
                    .current_fit_block_bounds(&p, w, c)
                    .expect("native branch measurements");
                assert!(
                    block.size.height * READABLE_FIT_MIN > viewport.size.height - px(16.)
                        || block.size.width * READABLE_FIT_MIN > viewport.size.width - px(16.)
                );
                let selection = s
                    .current_fit_selection_bounds(&p.source, w, c)
                    .expect("native selected card");
                assert!(!viewport.contains(&selection.center()));
                assert!(p.source.focus.is_focused(w));
                assert_eq!(p.source.node.as_str(), BLOCK_TAIL);
                (
                    s.camera_pose(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    d.is_dirty(),
                    d.editor().undo_depth(),
                )
            });
            choose_zoom(cx, "view.fit-current-block");
            draw(cx);
            let focus = studio.read_with(cx, |s, _| s.navigation.zoom_reset.get().unwrap().clone());
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.camera == Camera::Manual(READABLE_FIT_MIN),
                    "OVERSIZED_NATIVE_FIT_BLOCK_SILENT_NOOP"
                );
                let card = s.canvas_controls.borrow()[&format!("node-{BLOCK_TAIL}")]
                    .bounds
                    .get();
                assert!(s.flow_bounds().unwrap().contains(&card.center()));
                assert!(focus.is_focused(w));
                let feedback = if compact {
                    "Nhánh quá lớn"
                } else {
                    "Block too large to fit"
                };
                let (message, partial) = s
                    .current_local_fit_feedback(c)
                    .expect("R4 local fit feedback");
                assert!(partial && message.contains(feedback));
            });
            let reset = cx
                .debug_bounds("view.return-from-local-fit")
                .expect("native return to pre-fit camera");
            cx.simulate_click(reset.center(), Default::default());
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.camera_pose() == before && focus.is_focused(w));
                assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_TAIL);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
                // A new unsaved fixture already has no saved point. Assert
                // camera operations preserve its actual dirty and Undo state.
                assert_eq!(d.is_dirty(), dirty_before);
                assert_eq!(d.editor().undo_depth(), undo_before);
            });
        }
    }

    #[gpui::test]
    fn r4_local_readable_fit_raises_manual_floor_and_returns_exact_camera(cx: &mut TestAppContext) {
        for compact in [false, true] {
            let (studio, test) = mount_block_with_len(cx, compact, 76);
            if compact {
                test.simulate_resize(size(px(640.), px(480.)));
                draw(test);
            }
            for _ in 0..6 {
                test.dispatch_action(ZoomOut);
                draw(test);
            }
            let (before, wire, history, selected) = test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.camera == Camera::Manual(MIN));
                (
                    s.camera_pose(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            choose_zoom(test, "view.fit-selection");
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                assert!(s.camera == Camera::Manual(READABLE_FIT_MIN));
                let card = s.canvas_controls.borrow()[&format!("node-{BLOCK_TAIL}")]
                    .bounds
                    .get();
                assert!(s.flow_bounds().unwrap().contains(&card.center()));
                assert!(
                    s.current_local_fit_feedback(c)
                        .is_some_and(|(_, partial)| !partial)
                );
            });
            // A fit that shows everything speaks for itself.
            assert!(test.debug_bounds("readable-fit-feedback").is_none());
            choose_zoom(test, "view.fit-current-block");
            draw(test);
            assert!(test.debug_bounds("readable-fit-feedback").is_some());
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let card = s.canvas_controls.borrow()[&format!("node-{BLOCK_TAIL}")]
                    .bounds
                    .get();
                assert!(s.camera == Camera::Manual(READABLE_FIT_MIN));
                assert!(s.flow_bounds().unwrap().contains(&card.center()));
                assert!(
                    s.current_local_fit_feedback(c)
                        .is_some_and(|(_, partial)| partial)
                );
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.selected, selected);
            });
            let ret = test
                .debug_bounds("view.return-from-local-fit")
                .expect("real exact prior manual pose");
            test.simulate_click(ret.center(), Default::default());
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                assert!(s.camera_pose() == before);
                assert!(s.current_local_fit_feedback(c).is_none());
            });
            assert!(test.debug_bounds("readable-fit-feedback").is_none());
            test.simulate_keystrokes("alt-3");
            draw(test);
            assert!(test.debug_bounds("readable-fit-feedback").is_none());
        }
    }

    #[gpui::test]
    fn a_refused_zoom_keeps_the_live_fit_return(cx: &mut TestAppContext) {
        for compact in [false, true] {
            let (studio, test) = mount_block(cx, compact);
            for _ in 0..20 {
                test.dispatch_action(ZoomIn);
                draw(test);
            }
            let before = studio.read_with(test, |s, _| {
                assert!(s.camera == Camera::Manual(MAX));
                s.camera_pose()
            });
            // One card still fits at the ceiling, so Fit keeps this zoom and
            // only centers the card. That leaves a live Return at a hard limit.
            choose_zoom(test, "view.fit-selection");
            draw(test);
            let (framed, receipt, pane) = studio.read_with(test, |s, _| {
                (
                    s.camera_pose(),
                    s.navigation
                        .fit_return
                        .borrow()
                        .clone()
                        .expect("live Return"),
                    s.flow_bounds().unwrap(),
                )
            });
            assert!(framed.camera == Camera::Manual(MAX) && framed != before);
            test.simulate_event(gpui::ScrollEvent {
                position: pane.center(),
                modifiers: gpui::Modifiers::control(),
                delta: gpui::ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            });
            draw(test);
            studio.read_with(test, |s, _| {
                assert!(s.camera_pose() == framed);
                assert!(
                    s.navigation
                        .fit_return
                        .borrow()
                        .as_ref()
                        .is_some_and(|live| Rc::ptr_eq(live, &receipt))
                );
            });
            let back = test.debug_bounds("view.return-from-local-fit").unwrap();
            test.simulate_click(back.center(), Default::default());
            draw(test);
            assert!(studio.read_with(test, |s, _| s.camera_pose() == before));
        }
    }

    #[gpui::test]
    fn camera_return_refuses_retired_fit_even_after_reentering_flowchart(cx: &mut TestAppContext) {
        let (studio, cx) = mount_block(cx, false);
        choose_zoom(cx, "view.fit-current-block");
        draw(cx);
        let old_restore =
            studio.read_with(cx, |s, _| s.navigation.fit_return.borrow().clone().unwrap());
        cx.simulate_keystrokes("alt-3");
        draw(cx);
        cx.simulate_keystrokes("alt-1");
        draw(cx);
        assert!(cx.debug_bounds("view.return-from-local-fit").is_none());
        let before = studio.read_with(cx, |s, _| s.camera_pose());
        cx.update(|w, c| studio.update(c, |s, c| s.return_from_local_fit(&old_restore, w, c)));
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.camera_pose()) == before);
        cx.simulate_keystrokes("ctrl-0");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.camera == Camera::Actual
            && s.scroll.offset() == Point::default()));
    }

    #[gpui::test]
    fn fit_current_block_reaches_nested_arm_vertical_en_wide(cx: &mut TestAppContext) {
        actual_fit_block_journey(cx, false);
    }

    #[gpui::test]
    fn fit_current_block_reaches_nested_arm_horizontal_vi_compact(cx: &mut TestAppContext) {
        actual_fit_block_journey(cx, true);
    }

    #[gpui::test]
    fn fit_current_block_refuses_incomplete_measurement_and_retired_visit(cx: &mut TestAppContext) {
        let (studio, cx) = mount_block(cx, false);
        let old = studio.read_with(cx, block_paint);
        studio.update_in(cx, |s, w, c| {
            assert!(s.current_fit_block_bounds(&old, w, c).is_some());
            // Fault-inject one missing in-scope measurement into the real
            // mounted control. Do not mistake this for a native lost frame.
            let slot = s.canvas_controls.borrow()[&format!("node-{BLOCK_FIRST}")]
                .bounds
                .clone();
            let previous = slot.replace(Bounds::new(Point::default(), size(px(0.), px(0.))));
            let offset = s.scroll.offset();
            s.fit_current_block(&old, w, c);
            assert_eq!(s.scroll.offset(), offset);
            assert!(matches!(s.camera, Camera::Actual));
            slot.set(previous);
        });
        cx.simulate_keystrokes("alt-3");
        draw(cx);
        assert!(cx.debug_bounds("zoom-reset").is_none());
        cx.simulate_keystrokes("alt-1 end ctrl-0");
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            let fresh = block_paint(s, c);
            assert_eq!(fresh.source.node, old.source.node);
            assert_eq!(fresh.scope, old.scope);
            assert!(old.source.draft.matches(s));
            assert!(!Rc::ptr_eq(&fresh.source.visit, &old.source.visit));
            let offset = s.scroll.offset();
            s.fit_current_block(&old, w, c);
            assert_eq!(s.scroll.offset(), offset);
            assert!(matches!(s.camera, Camera::Actual));
            assert!(s.current_fit_block_bounds(&fresh, w, c).is_some());
        });
        cx.simulate_keystrokes("home");
        draw(cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "has_attachment",
                "SETUP: Home selected the root If card"
            );
        });
        assert!(zoom_choice(cx, "view.fit-current-block").is_some());
        studio.read_with(cx, |s, _| {
            assert!(
                s.reason(crate::studio::palette::Command::FitBlock)
                    .is_some(),
                "root selection is not a nested block"
            );
        });
    }

    fn pinch_event(
        cx: &mut VisualTestContext,
        position: Point<Pixels>,
        phase: TouchPhase,
        delta: f32,
    ) {
        // Through GPUI's public platform input dispatcher, not a call to
        // Studio's imperatively guarded camera handler.
        cx.simulate_event(PinchEvent {
            position,
            phase,
            delta,
            modifiers: Default::default(),
        });
        draw(cx);
    }

    fn actual_pinch_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = mount(cx, compact);
        let (position, scene, wire, history, selected, focus) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let p = s.flow_bounds().unwrap().center();
            assert!(
                s.scroll.max_offset().y > px(100.),
                "SETUP: real tall Flowchart"
            );
            (
                p,
                s.screen_to_world(p).unwrap(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.selected.clone(),
                w.focused(c).unwrap(),
            )
        });

        pinch_event(cx, position, TouchPhase::Moved, 0.25);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Actual)));
        pinch_event(cx, position, TouchPhase::Started, 0.);
        for delta in [0.003, 0.003, 0.234] {
            pinch_event(cx, position, TouchPhase::Moved, delta);
        }
        pinch_event(cx, position, TouchPhase::Ended, 0.);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(matches!(s.camera, Camera::Manual(z) if (z - 1.24).abs() < 0.001));
            assert!(s.scroll.offset().y < px(0.));
            let target_y = s.world_to_screen(scene).unwrap().y;
            assert!(
                (target_y - position.y).abs() <= px(2.),
                "zoom keeps the graph at the pinch center"
            );
            assert!(s.navigation.pinch.is_none() && focus.is_focused(w));
            assert_eq!(d.selected, selected);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
        });
        pinch_event(cx, position, TouchPhase::Moved, -0.33);
        assert!(studio.read_with(
            cx,
            |s, _| matches!(s.camera, Camera::Manual(z) if (z - 1.24).abs() < 0.001)
        ));
    }

    #[gpui::test]
    fn pinch_zoom_anchors_to_real_flowchart_en_wide(cx: &mut TestAppContext) {
        actual_pinch_journey(cx, false);
    }

    #[gpui::test]
    fn pinch_zoom_anchors_to_real_flowchart_vi_compact(cx: &mut TestAppContext) {
        actual_pinch_journey(cx, true);
    }

    #[gpui::test]
    fn pinch_owns_the_flowchart_viewport_and_selection_until_its_terminal_event(
        cx: &mut TestAppContext,
    ) {
        for compact in [false, true] {
            let (studio, cx) = mount_block(cx, compact);
            let (readout, position, wire, history) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let area = s.flow_bounds().unwrap();
                let max = s.scroll.max_offset();
                assert!(if compact {
                    max.x > area.size.width
                } else {
                    max.y > area.size.height
                });
                let focus = s.navigation.zoom_reset.get().unwrap().clone();
                assert!(focus.is_rendered(w));
                assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_TAIL);
                (
                    focus,
                    area.center(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                )
            });
            cx.update(|w, c| w.focus(&readout, c));
            draw(cx);
            pinch_event(cx, position, TouchPhase::Started, 0.);
            pinch_event(cx, position, TouchPhase::Moved, 0.2);
            let pinched = cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.navigation.pinch.is_some() && matches!(s.camera, Camera::Manual(_)));
                assert!(readout.is_focused(w));
                s.camera_pose()
            });
            cx.simulate_keystrokes("pagedown");
            draw(cx);
            assert!(
                studio.read_with(cx, |s, _| s.camera_pose()) == pinched,
                "PINCH_LOST_VIEWPORT_TO_KEYBOARD_PAGING"
            );
            pinch_event(cx, position, TouchPhase::Ended, 0.);
            cx.simulate_keystrokes("pagedown");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.navigation.pinch.is_none() && readout.is_focused(w));
                assert!(s.camera == pinched.camera && s.scroll.offset() != pinched.offset);
            });

            // The existing readout command hands focus back to the selected
            // authored card. Its arrows also wait for the active gesture.
            cx.simulate_keystrokes("ctrl-enter");
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("ctrl-enter").unwrap(),
            });
            draw(cx);
            let (card, before_cancel) = cx.update(|w, c| {
                let s = studio.read(c);
                let focus = s.canvas_controls.borrow()[&format!("node-{BLOCK_TAIL}")]
                    .focus
                    .clone();
                assert!(focus.is_focused(w));
                (focus, s.camera_pose())
            });
            pinch_event(cx, position, TouchPhase::Started, 0.);
            cx.simulate_keystrokes("up");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    d.selected.as_ref().unwrap().as_str(),
                    BLOCK_TAIL,
                    "PINCH_LOST_CARD_SELECTION_TO_KEYBOARD_NAVIGATION"
                );
                assert!(s.navigation.pinch.is_some() && card.is_focused(w));
                assert!(s.camera_pose() == before_cancel);
            });
            pinch_event(cx, position, TouchPhase::Cancelled, 0.);
            cx.simulate_keystrokes("up");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), BLOCK_FIRST);
                assert!(
                    s.canvas_controls.borrow()[&format!("node-{BLOCK_FIRST}")]
                        .focus
                        .is_focused(w)
                );
                assert!(s.navigation.pinch.is_none() && s.camera == pinched.camera);
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn pinch_zoom_rolls_back_on_cancel_and_refuses_nonflowchart(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, false);
        let p = studio.read_with(cx, |s, _| s.flow_bounds().unwrap().center());
        for (terminal, via_escape) in [
            (TouchPhase::Cancelled, false),
            (TouchPhase::Cancelled, true),
        ] {
            pinch_event(cx, p, TouchPhase::Started, 0.);
            pinch_event(cx, p, TouchPhase::Moved, 0.25);
            assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(_))));
            if via_escape {
                cx.simulate_keystrokes("escape");
                draw(cx);
            } else {
                pinch_event(cx, p, terminal, 0.);
            }
            studio.read_with(cx, |s, _| {
                assert!(matches!(s.camera, Camera::Actual));
                assert_eq!(s.scroll.offset(), Point::default());
                assert!(s.navigation.pinch.is_none());
            });
        }
        let outside = studio.read_with(cx, |s, _| {
            s.flow_bounds().unwrap().origin - point(px(1.), px(1.))
        });
        pinch_event(cx, outside, TouchPhase::Started, 0.);
        pinch_event(cx, p, TouchPhase::Moved, 0.25);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Actual)));
        cx.simulate_keystrokes("alt-3");
        draw(cx);
        pinch_event(cx, p, TouchPhase::Started, 0.);
        pinch_event(cx, p, TouchPhase::Moved, 0.25);
        cx.simulate_keystrokes("alt-1");
        draw(cx);
        pinch_event(cx, p, TouchPhase::Moved, 0.25);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Actual)));
        pinch_event(cx, p, TouchPhase::Started, 0.);
        pinch_event(cx, p, TouchPhase::Moved, 0.25);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(_))));
        cx.simulate_keystrokes("ctrl-k");
        draw(cx);
        assert!(
            studio.read_with(cx, |s, _| s.palette.is_some()),
            "SETUP: actual command palette, not injected modal state"
        );
        pinch_event(cx, p, TouchPhase::Ended, 0.);
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Actual)));
        pinch_event(cx, p, TouchPhase::Started, 0.);
        pinch_event(cx, p, TouchPhase::Moved, 0.25);
        studio.read_with(cx, |s, _| {
            assert!(matches!(s.camera, Camera::Actual));
            assert!(s.navigation.pinch.is_none() && s.palette.is_some());
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod r3_aperture_producer_witness {
    use super::*;
    use gpui::{ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
    use lensweft_editor::{
        Action, EditorSession, Id, Node, WorkflowDocument, workflow::WorkflowDraft,
    };

    fn draw(test: &mut VisualTestContext) {
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
    }

    struct FloorScene {
        before: CameraPose,
        floor: CameraPose,
        wheel_target: Point<Pixels>,
        selected: Id,
        wire: Vec<u8>,
        history: lensweft_editor::HistoryStateId,
        receipt: Rc<FitReturn>,
        floor_focus: Option<FocusHandle>,
    }

    fn open_real_fit_floor(
        app: &mut TestAppContext,
        locale: Locale,
        compact: bool,
    ) -> (Entity<Studio>, &mut VisualTestContext, FloorScene) {
        let selected = Id::new("wheel-floor-54").unwrap();
        let workflow = WorkflowDocument::new(
            Id::new("wheel-floor-workflow").unwrap(),
            0,
            vec![Node::If {
                id: Id::new("wheel-floor-if").unwrap(),
                condition: false,
                then_body: vec![],
                else_body: (0..55)
                    .map(|i| Node::Action {
                        id: Id::new(&format!("wheel-floor-{i:02}")).unwrap(),
                        action: Action::Log {
                            message: "One authored step".into(),
                        },
                    })
                    .collect(),
            }],
        )
        .unwrap();
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let (width, height) = if compact { (352., 320.) } else { (1640., 900.) };
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Whole Fit floor",
                    EditorSession::new(workflow),
                )))),
                "Fixture",
                w,
                c,
            );
            w.activate_window();
        });
        draw(test);
        test.simulate_keystrokes(if compact {
            "alt-4 ctrl-0 end"
        } else {
            "alt-1 ctrl-0 end"
        });
        draw(test);
        let (before, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()["node-wheel-floor-54"];
            let pane = s.flow_bounds().unwrap();
            assert_eq!(w.viewport_size(), size(px(width), px(height)));
            assert_eq!(d.selected.as_ref(), Some(&selected));
            assert!(pane.contains(&card.bounds.get().center()) && card.focus.is_focused(w));
            assert!(s.camera == Camera::Actual && s.scroll.offset() != Point::default());
            (
                s.camera_pose(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });
        choose_zoom(test, "view.fit");
        draw(test);
        let (floor, wheel_target, receipt, floor_focus) = test.update(|w, c| {
            let s = studio.read(c);
            let pane = s.flow_bounds().unwrap();
            let remaining = s.scroll.max_offset();
            assert!(s.camera == Camera::Fit);
            assert_eq!(
                s.camera.scale(
                    s.navigation.extent.get(),
                    (pane.size.width.into(), pane.size.height.into())
                ),
                READABLE_FIT_MIN
            );
            assert!(remaining.x > px(32.) || remaining.y > px(32.));
            let receipt = s.navigation.fit_return.borrow().clone().unwrap();
            assert!(
                s.fit_return_is_current(&receipt, c),
                "Fit Return receipt must still match the exact draft, viewport and pose"
            );
            assert!(
                receipt.focus.is_rendered(w),
                "R4 compact Return must be mounted; camera aperture {:?}",
                pane.size
            );
            assert!(receipt.before == before);
            (s.camera_pose(), pane.center(), receipt, w.focused(c))
        });
        assert!(test.debug_bounds("view.return-from-local-fit").is_some());
        (
            studio,
            test,
            FloorScene {
                before,
                floor,
                wheel_target,
                selected,
                wire,
                history,
                receipt,
                floor_focus,
            },
        )
    }

    fn control_scroll_delta(position: Point<Pixels>, amount: f32) -> ScrollEvent {
        ScrollEvent {
            position,
            modifiers: gpui::Modifiers::control(),
            delta: ScrollDelta::Lines(point(0., amount)),
            ..Default::default()
        }
    }

    #[gpui::test]
    fn zoom_limits_skip_inactive_controls_and_keep_the_keyboard_route(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, test, scene) = open_real_fit_floor(cx, locale, compact);
            let minus = test.debug_bounds("zoom-out").unwrap();
            let plus = test.debug_bounds("zoom-in").unwrap();
            let readout =
                studio.read_with(test, |s, _| s.navigation.zoom_reset.get().unwrap().clone());
            let low = locale.label(Msg::Source(
                "Minimum zoom reached",
                "Đã đạt mức thu phóng tối thiểu",
            ));
            let high = locale.label(Msg::Source(
                "Maximum zoom reached",
                "Đã đạt mức thu phóng tối đa",
            ));
            let has_status = |w: &Window, label: &str, action: &str| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                nodes
                    .values()
                    .any(|node| node["aria"]["role"] == "Status" && node["aria"]["label"] == label)
                    && !nodes.values().any(|node| {
                        node["aria"]["role"] == "Button" && node["aria"]["label"] == action
                    })
            };
            // R4 automatic Fit remains 75%; four explicit manual wheel
            // steps still reach the established 40% hard zoom floor.
            for _ in 0..4 {
                test.simulate_event(control_scroll_delta(scene.wheel_target, -1.));
                draw(test);
            }
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.camera == Camera::Manual(MIN));
                assert!(s.navigation.fit_return.borrow().is_none());
                assert!(
                    has_status(w, low, locale.label(Msg::ZoomOut)),
                    "AT_MINIMUM_ZOOM_INACTIVE_CONTROL_IS_STILL_A_BUTTON"
                );
                w.focus(&readout, c);
            });
            draw(test);
            test.simulate_keystrokes("shift-tab");
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.navigation.zoom_out.get().is_none_or(|f| !f.is_focused(w)));
                assert!(!scene.receipt.focus.is_focused(w));
            });

            // Real wheel operations bring the viewport to exactly 190%.
            for _ in 0..15 {
                test.simulate_event(control_scroll_delta(scene.wheel_target, 1.));
                draw(test);
            }
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.camera == Camera::Manual(MAX - 0.1));
                w.focus(&readout, c);
            });
            draw(test);
            test.simulate_keystrokes("tab");
            draw(test);
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let focused = tree["gpui_focus"].as_str().unwrap();
                assert_eq!(
                    tree["nodes"][focused]["aria"]["label"],
                    locale.label(Msg::ZoomIn)
                );
            });
            test.simulate_keystrokes("enter");
            test.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.camera == Camera::Manual(MAX));
                assert!(
                    readout.is_focused(w),
                    "retain live keyboard camera navigation"
                );
                assert!(has_status(w, high, locale.label(Msg::ZoomIn)));
                assert_eq!(d.selected.as_ref(), Some(&scene.selected));
                assert_eq!(d.portable_test_wire().unwrap(), scene.wire);
                assert_eq!(d.editor().history_state(), scene.history);
                assert_eq!(d.editor().undo_depth(), 0);
            });
            assert_eq!(minus.size, test.debug_bounds("zoom-out").unwrap().size);
            assert_eq!(plus.size, test.debug_bounds("zoom-in").unwrap().size);
        }
    }

    #[gpui::test]
    fn readable_fit_preserves_exact_return_until_explicit_manual_steering(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, test, scene) = open_real_fit_floor(cx, locale, compact);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.camera_pose() == scene.floor
                        && s.navigation
                            .fit_return
                            .borrow()
                            .as_ref()
                            .is_some_and(|r| Rc::ptr_eq(r, &scene.receipt))
                );
                assert_eq!(w.focused(c), scene.floor_focus);
            });
            assert!(test.debug_bounds("readable-fit-feedback").is_some());
            assert!(test.debug_bounds("flowchart-overview-map").is_none());
            let ret = test.debug_bounds("view.return-from-local-fit").unwrap();
            assert!(ret.size.width >= px(28.) && ret.size.height >= px(28.));
            let bar = test.debug_bounds("camera-footer").unwrap();
            // At the edge of the canvas and beside what can be seen of it.
            let (pane, canvas) =
                studio.read_with(test, |s, _| (s.flow_bounds().unwrap(), s.scroll.bounds()));
            assert!(!bar.intersects(&pane));
            assert!(bar.right() <= canvas.right());
            test.simulate_click(ret.center(), Default::default());
            draw(test);
            assert!(test.debug_bounds("view.return-from-local-fit").is_none());
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let card = &s.canvas_controls.borrow()["node-wheel-floor-54"];
                assert!(s.camera_pose() == scene.before);
                assert!(
                    s.flow_bounds()
                        .unwrap()
                        .contains(&card.bounds.get().center())
                );
                assert_eq!(d.selected.as_ref(), Some(&scene.selected));
                assert_eq!(d.portable_test_wire().unwrap(), scene.wire);
                assert_eq!(d.editor().history_state(), scene.history);
                assert_eq!(d.editor().undo_depth(), 0);
            });
            choose_zoom(test, "view.fit");
            draw(test);
            test.simulate_event(control_scroll_delta(scene.wheel_target, -1.));
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                assert!(s.camera == Camera::Manual(0.65));
                assert!(s.navigation.fit_return.borrow().is_none());
            });
            assert!(test.debug_bounds("readable-fit-feedback").is_none());
        }
    }

    #[gpui::test]
    fn accepted_control_wheel_in_still_changes_camera_and_retires_fit_return(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, test, scene) = open_real_fit_floor(cx, Locale::En, false);
        test.simulate_event(control_scroll_delta(scene.wheel_target, 1.));
        draw(test);
        assert!(test.debug_bounds("view.return-from-local-fit").is_none());
        test.update(|_, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Manual(0.85));
            assert!(s.navigation.fit_return.borrow().is_none());
            assert_eq!(d.selected.as_ref(), Some(&scene.selected));
            assert_eq!(d.portable_test_wire().unwrap(), scene.wire);
            assert_eq!(d.editor().history_state(), scene.history);
        });
    }

    /// What lies behind the buttons is out of reach there, even in the gap
    /// between the two groups.
    #[gpui::test]
    fn a_step_behind_the_canvas_buttons_takes_no_press_wheel_or_drop(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx, _) = open_real_fit_floor(cx, Locale::En, false);
        cx.simulate_resize(size(px(380.), px(620.)));
        cx.simulate_keystrokes("alt-1 ctrl-0");
        draw(cx);
        let bar = cx.debug_bounds("camera-footer").unwrap();
        let minus = cx.debug_bounds("zoom-out").unwrap();
        let gap = point(minus.left() - px(3.), bar.center().y);
        // Bring what has this key behind the point.
        let behind = |cx: &mut VisualTestContext, key: &str, at: Point<Pixels>| {
            studio.update_in(cx, |s, w, _| {
                let place = s.canvas_controls.borrow()[key].bounds.get();
                s.scroll_to(s.scroll.offset() + (at - place.center()), w);
            });
            draw(cx);
            let place = studio.read_with(cx, |s, _| s.canvas_controls.borrow()[key].bounds.get());
            assert!(place.contains(&at), "{key}: {place:?} / {at:?}");
        };
        let state = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, c| {
                let d = s.document.editable().unwrap();
                assert!(s.no_open_form() && s.reorder.is_none() && !c.has_active_drag());
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                    s.scroll.offset(),
                    s.camera_pose().camera == Camera::Actual,
                )
            })
        };
        behind(cx, "node-wheel-floor-28", gap);
        let before = state(cx);
        assert!(before.4);
        cx.simulate_click(gap, Default::default());
        cx.simulate_mouse_down(gap, MouseButton::Middle, Default::default());
        cx.simulate_mouse_move(
            gap - point(px(0.), px(80.)),
            MouseButton::Middle,
            Default::default(),
        );
        cx.simulate_mouse_up(gap, MouseButton::Middle, Default::default());
        for modifiers in [Default::default(), gpui::Modifiers::control()] {
            cx.simulate_event(gpui::ScrollEvent {
                position: gap,
                delta: gpui::ScrollDelta::Lines(point(0., -2.)),
                modifiers,
                ..Default::default()
            });
        }
        draw(cx);
        assert_eq!(state(cx), before, "press, pan and wheel");

        // The same step can be moved, only not to a place behind the buttons.
        let key = "insert/wheel-floor-if/else/wheel-floor-31";
        behind(cx, key, gap);
        let before = state(cx);
        let card = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-wheel-floor-28"]
                .bounds
                .get()
                .center()
        });
        let move_to = |cx: &mut VisualTestContext, end: Point<Pixels>| {
            cx.simulate_mouse_down(card, MouseButton::Left, Default::default());
            for at in [card + point(px(12.), px(0.)), end] {
                cx.simulate_mouse_move(at, MouseButton::Left, Default::default());
            }
            assert!(studio.read_with(cx, |_, c| c.has_active_drag()));
            cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
            draw(cx);
        };
        move_to(cx, gap);
        let after = state(cx);
        assert_eq!((&after.0, &after.1), (&before.0, &before.1), "drop");
        let open = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["insert/wheel-floor-if/else/wheel-floor-30"]
                .bounds
                .get()
                .center()
        });
        move_to(cx, open);
        assert_ne!(state(cx).0, before.0, "beside them the drop counts");
    }

    #[gpui::test]
    fn r4_readable_fit_keeps_midsize_overview_explicit_and_floating(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test, scene) = open_real_fit_floor(cx, locale, true);
            test.simulate_resize(size(px(700.), px(480.)));
            draw(test);
            draw(test);
            let aperture = studio.read_with(test, |s, _| s.flow_bounds().unwrap());
            assert!(aperture.size.width >= px(461.) && aperture.size.width <= px(820.));
            assert!(test.debug_bounds("readable-fit-feedback").is_some());
            assert!(test.debug_bounds("flowchart-overview-map").is_none());
            let toggle = test
                .debug_bounds("flowchart-overview-toggle")
                .expect("R4 middle width Overview");
            test.simulate_click(toggle.center(), Default::default());
            draw(test);
            let map = test
                .debug_bounds("flowchart-overview-map")
                .expect("actual floating map");
            assert_eq!(map.size.width, px(188.));
            assert!(aperture.contains(&map.center()) && map.right() <= aperture.right());
            test.update(|w,c| {
                let s=studio.read(c);
                assert!(s.camera==Camera::Fit);
                assert_eq!(s.flow_bounds(),Some(aperture),"floating map may not narrow the graph");
                assert!(s.camera_pose()==scene.floor);
                let tree:serde_json::Value=serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label=locale.label(Msg::Source(
                    "Workflow too large to show whole at a readable size. Open Overview to see all of it.",
                    "Quy trình quá lớn để hiện trọn ở cỡ dễ đọc. Mở Tổng quan để xem toàn bộ.",
                ));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node|
                    node["aria"]["role"]=="Status" && node["aria"]["label"]==label));
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("flowchart-overview-map").is_none());
            test.simulate_keystrokes("alt-3");
            draw(test);
            assert!(test.debug_bounds("readable-fit-feedback").is_none());
            assert!(test.debug_bounds("flowchart-overview-toggle").is_none());
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.portable_test_wire().unwrap(), scene.wire);
                assert_eq!(d.editor().history_state(), scene.history);
                assert_eq!(d.selected.as_ref(), Some(&scene.selected));
            });
        }
    }

    #[gpui::test]
    fn r4_small_overview_is_non_occluding_bottom_strip_with_exact_search_return(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test, _) = open_real_fit_floor(cx, locale, true);
            // Too low for the column, so the controls lie in a row.
            test.simulate_resize(size(px(420.), px(400.)));
            draw(test);
            draw(test);
            test.update(|w, c| {
                let focus = studio.read(c).focus.clone();
                w.focus(&focus, c);
            });
            test.simulate_keystrokes("home");
            draw(test);
            let (original, wire, history, selected, pose) = test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let aperture = s.flow_bounds().unwrap();
                assert!(aperture.size.width <= px(460.) && aperture.size.height >= px(192.));
                let card = &s.canvas_controls.borrow()["node-wheel-floor-if"];
                assert!(card.focus.is_focused(w) && aperture.contains(&card.bounds.get().center()));
                (
                    aperture,
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                    s.camera_pose(),
                )
            });
            let toggle = test
                .debug_bounds("flowchart-overview-toggle")
                .expect("small Overview explicit");
            assert!(
                test.debug_bounds("flowchart-overview-bottom-strip")
                    .is_none()
            );
            test.simulate_click(toggle.center(), Default::default());
            for _ in 0..3 {
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.draw(c).clear(c);
                });
            }
            let strip = test
                .debug_bounds("flowchart-overview-bottom-strip")
                .expect("actual small docked strip");
            let map = test
                .debug_bounds("flowchart-overview-map")
                .expect("small map");
            let graph = studio.read_with(test, |s, _| s.flow_bounds().unwrap());
            // The map above, and the row in which the buttons stay.
            let row = px(footer::VERTICAL_SPACE) + px(32.);
            assert_eq!(strip.size.height, px(128.) + row);
            assert_eq!(map.size, size(px(155.), px(116.)));
            assert_eq!(graph.size.width, original.size.width);
            assert_eq!(
                graph.size.height + strip.size.height,
                original.size.height + row
            );
            assert!(strip.top() >= graph.bottom() && strip.contains(&map.center()));
            test.simulate_keystrokes("right");
            draw(test);
            let explored = studio.read_with(test, |s, _| s.camera_pose());
            assert!(explored.offset != pose.offset && explored.camera == pose.camera);
            test.simulate_keystrokes("ctrl-k");
            draw(test);
            assert!(test.debug_bounds("command-palette").is_some());
            assert!(test.debug_bounds("flowchart-overview-map").is_none());
            assert_eq!(studio.read_with(test, |s, _| s.flow_bounds()), Some(graph));
            test.simulate_keystrokes("escape");
            draw(test);
            draw(test);
            assert!(
                test.debug_bounds("flowchart-overview-bottom-strip")
                    .is_some()
            );
            assert!(studio.read_with(test, |s, _| s.camera_pose()) == explored);
            test.simulate_keystrokes("ctrl-enter");
            for _ in 0..3 {
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.draw(c).clear(c);
                });
            }
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(s.flow_bounds(), Some(original));
                assert!(s.camera_pose() == pose);
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.selected, selected);
                assert!(
                    s.canvas_controls.borrow()["node-wheel-floor-if"]
                        .focus
                        .is_focused(w)
                );
            });
            assert!(
                test.debug_bounds("flowchart-overview-bottom-strip")
                    .is_none()
            );
        }
    }

    /// The way to go on with the workflow stays in sight while the map is open,
    /// at every width, and the buttons beside it stay under the pointer.
    #[gpui::test]
    fn the_map_never_lies_over_add_a_step(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, test, _) = open_real_fit_floor(cx, Locale::Vi, false);
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.draw(c).clear(c);
                });
            }
        };
        let mut seen = [false; 2];
        for width in (0..17).map(|at| 440. + 40. * at as f32) {
            test.simulate_resize(size(px(width), px(720.)));
            settle(test);
            test.simulate_keystrokes("alt-1 ctrl-0");
            settle(test);
            let before = ["flowchart-overview-toggle", "zoom-reset"]
                .map(|name| test.debug_bounds(name).expect(name));
            test.simulate_click(before[0].center(), Default::default());
            settle(test);
            studio.update_in(test, |s, w, _| {
                let max = s.scroll.max_offset();
                s.scroll_to(point(px(0.), -max.y), w);
            });
            settle(test);
            let after = ["flowchart-overview-toggle", "zoom-reset"]
                .map(|name| test.debug_bounds(name).expect(name));
            let strip = test.debug_bounds("flowchart-overview-bottom-strip");
            let map = strip
                .or_else(|| test.debug_bounds("flowchart-overview-inset"))
                .expect("the map is open");
            seen[usize::from(strip.is_none())] = true;
            let add = studio.read_with(test, |s, _| {
                let all = s.canvas_controls.borrow();
                let adds = all.iter().filter(|(key, _)| key.starts_with("insert/"));
                adds.map(|(_, control)| control.bounds.get())
                    .filter(|place| place.size.width > px(40.))
                    .max_by_key(|place| f32::from(place.top()) as i32)
                    .expect("Add a step at the end")
            });
            let pane = studio.read_with(test, |s, _| s.flow_bounds().unwrap());
            assert!(pane.contains(&add.center()), "{width}: {add:?} {pane:?}");
            assert!(!map.intersects(&add), "{width}: {map:?} over {add:?}");
            assert_eq!(before, after, "{width}");
            // The strip has the buttons at its foot, below the map, where they
            // do not lie below Properties.
            let buttons = test.debug_bounds("designer-camera-strip").unwrap();
            match strip.filter(|strip| strip.intersects(&buttons)) {
                Some(strip) => assert_eq!(strip.intersect(&buttons), buttons, "{width}"),
                None => assert!(!map.intersects(&buttons), "{width}: {map:?} {buttons:?}"),
            }
            test.simulate_click(after[0].center(), Default::default());
            settle(test);
        }
        assert_eq!(seen, [true; 2], "both places of the map");
    }

    #[gpui::test]
    fn r4_wide_overview_lies_over_the_canvas_preserving_selection_search_and_return(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test, _) = open_real_fit_floor(cx, locale, false);
            test.update(|w, c| {
                let focus = studio.read(c).focus.clone();
                w.focus(&focus, c);
            });
            test.simulate_keystrokes("home");
            draw(test);
            let (before, pose, wire, history, selected) = test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let area = s.flow_bounds().unwrap();
                assert!(area.size.width >= px(821.));
                let card = &s.canvas_controls.borrow()["node-wheel-floor-if"];
                assert!(card.focus.is_focused(w) && area.contains(&card.bounds.get().center()));
                (
                    area,
                    s.camera_pose(),
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            assert!(test.debug_bounds("flowchart-overview-inset").is_none());
            let opener = test
                .debug_bounds("flowchart-overview-toggle")
                .unwrap()
                .center();
            test.simulate_click(opener, Default::default());
            let settle = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.update(|w, c| {
                        w.simulate_next_frame(c);
                        w.draw(c).clear(c);
                    });
                }
            };
            settle(test);
            let column = test
                .debug_bounds("flowchart-overview-inset")
                .expect("the map in its frame");
            let map = test
                .debug_bounds("flowchart-overview-map")
                .expect("the map");
            let graph = studio.read_with(test, |s, _| s.flow_bounds().unwrap());
            // It lies over the canvas and takes no room from the steps.
            assert_eq!(graph, before);
            assert!(graph.contains(&column.origin) && column.contains(&map.center()));
            test.simulate_keystrokes("pagedown");
            settle(test);
            let explored = studio.read_with(test, |s, _| s.camera_pose());
            assert!(explored.offset.y < pose.offset.y && explored.camera == pose.camera);
            test.simulate_keystrokes("ctrl-k");
            settle(test);
            assert!(test.debug_bounds("command-palette").is_some());
            assert!(test.debug_bounds("flowchart-overview-map").is_none());
            assert_eq!(studio.read_with(test, |s, _| s.flow_bounds()), Some(graph));
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("flowchart-overview-inset").is_some());
            assert!(studio.read_with(test, |s, _| s.camera_pose()) == explored);
            test.simulate_keystrokes("ctrl-enter");
            settle(test);
            assert!(test.debug_bounds("flowchart-overview-inset").is_none());
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(s.flow_bounds(), Some(before));
                assert!(s.camera_pose() == pose);
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.selected, selected);
                assert!(
                    s.canvas_controls.borrow()["node-wheel-floor-if"]
                        .focus
                        .is_focused(w)
                );
            });
        }
    }

    #[gpui::test]
    fn r4_compact_continuation_reveals_real_terminal_without_changing_selection_or_zoom(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        for (locale, keys) in [(Locale::En, "alt-1 ctrl-0"), (Locale::Vi, "alt-4 ctrl-0")] {
            let fixture = WorkflowDocument::new(
                Id::new("compact-continuation").unwrap(),
                0,
                (0..12)
                    .map(|i| Node::Action {
                        id: Id::new(&format!("continuation-{i:02}")).unwrap(),
                        action: Action::Log {
                            message: "Authored step".into(),
                        },
                    })
                    .collect(),
            )
            .unwrap();
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(640.), px(430.)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                let mut d = Draft::new(WorkflowDraft::new(
                    "Compact continuation",
                    EditorSession::new(fixture),
                ));
                d.selected = Some(Id::new("continuation-00").unwrap());
                s.choices.one_line = true;
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
                w.activate_window();
            });
            test.simulate_keystrokes(keys);
            draw(test);
            let (pose, selected, wire, history, vertical) = studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert!(s.camera == Camera::Actual && d.view == View::Flowchart);
                (
                    s.camera_pose(),
                    d.selected.clone(),
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.editor().orientation() == Orientation::Vertical,
                )
            });
            let header = test.debug_bounds("designer-canvas-header").unwrap();
            let control = test
                .debug_bounds("compact-flow-continuation")
                .expect("actual compact boundary affordance");
            assert!(header.contains(&control.center()));
            test.simulate_click(control.center(), Default::default());
            draw(test);
            let terminal = test.debug_bounds("flowchart-end").unwrap();
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let aperture = s.flow_bounds().unwrap();
                let after = s.camera_pose();
                let max = s.scroll.max_offset();
                assert!(after.camera == pose.camera);
                if vertical {
                    assert_eq!(after.offset.x, pose.offset.x);
                    assert!((after.offset.y + max.y).abs() <= px(0.1));
                    assert!(
                        terminal.center().y <= aperture.bottom()
                            && terminal.center().y >= aperture.top()
                    );
                } else {
                    assert_eq!(after.offset.y, pose.offset.y);
                    assert!((after.offset.x + max.x).abs() <= px(0.1));
                    assert!(
                        terminal.center().x <= aperture.right()
                            && terminal.center().x >= aperture.left()
                    );
                }
                assert_eq!(d.selected, selected);
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
            let return_control = test.debug_bounds("compact-flow-continuation").unwrap();
            test.simulate_click(return_control.center(), Default::default());
            draw(test);
            studio.read_with(test, |s, _| {
                let p = s.camera_pose();
                assert!(p.camera == pose.camera);
                assert_eq!(if vertical { p.offset.y } else { p.offset.x }, px(0.));
            });
        }
    }

    #[gpui::test]
    fn flowchart_end_can_scroll_fully_clear_of_camera_chrome_at_native_sizes(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        let step = |key: &str| Node::Action {
            id: Id::new(key).unwrap(),
            action: Action::Log {
                message: "Synthetic authoring step".into(),
            },
        };
        let doc = WorkflowDocument::new(
            Id::new("camera-chrome-terminal").unwrap(),
            0,
            vec![
                step("intake"),
                step("check-source"),
                Node::If {
                    id: Id::new("validate").unwrap(),
                    condition: true,
                    then_body: (0..12).map(|i| step(&format!("accepted-{i}"))).collect(),
                    else_body: vec![step("review")],
                },
            ],
        )
        .unwrap();
        for (locale, width, height) in [
            (Locale::En, 1024., 768.),
            (Locale::En, 1440., 900.),
            (Locale::Vi, 640., 430.),
        ] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            let selected = Id::new("check-source").unwrap();
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(WorkflowDraft::new(
                    "Synthetic intake",
                    EditorSession::new(doc.clone()),
                ));
                draft.selected = Some(selected.clone());
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
                w.activate_window();
            });
            // Public Flowchart and Actual commands. At the two capture sizes
            // keep Properties mounted, as in the original intake capture.
            test.simulate_keystrokes("alt-1 ctrl-0");
            if width >= 1024. {
                studio.update_in(test, |s, w, c| {
                    if !s.show_panel(Panel::Properties, w) {
                        s.toggle_panel(Panel::Properties, w, c);
                    }
                });
            }
            draw(test);
            let (aperture, original) = test.update(|w, c| {
                let s = studio.read(c);
                let aperture = s.flow_bounds().unwrap();
                let solved = s.measure_shell(w, c.text_scale_factor()).graph_viewport();
                let draft = s.document.editable().unwrap();
                assert_eq!(aperture.size, size(px(solved.0), px(solved.1)));
                assert!(matches!(s.camera, Camera::Actual));
                assert!(s.scroll.max_offset().y > px(0.));
                if width >= 1024. {
                    assert!(s.show_panel(Panel::Properties, w));
                }
                (
                    aperture,
                    (
                        draft.portable_test_wire().unwrap(),
                        draft.editor().history_state(),
                    ),
                )
            });
            let strip = test
                .debug_bounds("designer-camera-strip")
                .expect("dedicated camera chrome");
            let toolbar = test
                .debug_bounds("camera-footer")
                .expect("mounted camera toolbar");
            let initial_end = test
                .debug_bounds("flowchart-end")
                .expect("painted End bounds");
            assert!(initial_end.bottom() > aperture.bottom());
            assert!(!strip.intersects(&aperture));
            assert!(toolbar.top() >= strip.top() && toolbar.bottom() <= strip.bottom());
            test.simulate_event(ScrollEvent {
                position: aperture.center(),
                modifiers: Default::default(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-4096.))),
                ..Default::default()
            });
            draw(test);
            let end = test
                .debug_bounds("flowchart-end")
                .expect("reachable End bounds");
            assert!(
                end.top() >= aperture.top()
                    && end.bottom() <= aperture.bottom()
                    && end.left() >= aperture.left()
                    && end.right() <= aperture.right(),
                "{width}×{height}: End {end:?}, aperture {aperture:?}, camera toolbar {toolbar:?}"
            );
            assert!(!end.intersects(&toolbar));
            test.update(|_, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert_eq!(s.flow_bounds(), Some(aperture));
                assert_eq!(s.scroll.offset().y, -s.scroll.max_offset().y);
                assert!(matches!(s.camera, Camera::Actual));
                assert_eq!(draft.selected.as_ref(), Some(&selected));
                assert_eq!(
                    (
                        draft.portable_test_wire().unwrap(),
                        draft.editor().history_state()
                    ),
                    original,
                );
            });
            eprintln!("{width}×{height}: End {end:?}, aperture {aperture:?}, toolbar {toolbar:?}");
        }
    }

    #[gpui::test]
    fn long_workflow_scrolls_then_pans_and_fits_inside_the_actual_shell(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        let step = |name: &str| Node::Action {
            id: Id::new(name).unwrap(),
            action: Action::Log {
                message: "One repeated authoring label".into(),
            },
        };
        let tail = Id::new("aperture-tail").unwrap();
        let doc = WorkflowDocument::new(
            Id::new("long-aperture").unwrap(),
            0,
            vec![
                Node::If {
                    id: Id::new("aperture-if").unwrap(),
                    condition: true,
                    then_body: (0..28).map(|i| step(&format!("aperture-{i}"))).collect(),
                    else_body: vec![],
                },
                step(tail.as_str()),
            ],
        )
        .unwrap();

        for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 768.)] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(WorkflowDraft::new(
                    "Long authored workflow",
                    EditorSession::new(doc.clone()),
                ));
                draft.selected = Some(tail.clone());
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
                w.activate_window();
            });
            test.simulate_keystrokes("alt-1 alt-3");
            draw(test);

            let snapshot = |s: &Studio| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                    draft.is_dirty(),
                )
            };
            let (baseline, steps, first_before) = test.update(|w, c| {
                let s = studio.read(c);
                assert!(w.is_window_active());
                assert!(s.document.editable().unwrap().view == View::Steps);
                let shell = s.measure_shell(w, c.text_scale_factor());
                let b = s.scroll.bounds();
                let head = match crate::studio::adaptive::has_closed_panel(&shell.layout) {
                    true => crate::studio::adaptive::PANEL_HEAD,
                    false => 0.,
                };
                assert_eq!(b.size.height, px(shell.layout.canvas.h as f32 - head));
                assert!(b.bottom() <= w.viewport_size().height);
                assert!(s.scroll.max_offset().y > px(100.));
                let rows = s.canvas_controls.borrow();
                let tail = rows["node-aperture-tail"].bounds.get();
                assert!(
                    tail.top() > b.bottom(),
                    "{locale:?} Steps {b:?} / tail {tail:?}"
                );
                assert_eq!(s.scroll.offset(), Point::default());
                (snapshot(s), b, rows["node-aperture-if"].bounds.get())
            });
            assert!(test.debug_bounds("zoom-reset").is_none());
            test.simulate_event(ScrollEvent {
                position: steps.center(),
                modifiers: Default::default(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
                ..Default::default()
            });
            draw(test);
            let steps_scroll = test.update(|_, c| {
                let s = studio.read(c);
                assert_eq!(s.scroll.bounds(), steps);
                let offset = s.scroll.offset();
                assert!(offset.y < px(0.) && offset.x == px(0.));
                let first = s.canvas_controls.borrow()["node-aperture-if"].bounds.get();
                assert_eq!(first.top() - first_before.top(), offset.y);
                assert_eq!(snapshot(s), baseline);
                offset
            });

            test.simulate_keystrokes("alt-1 ctrl-0");
            draw(test);
            let (canvas, shell_bottom) = test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.document.editable().unwrap().view == View::Flowchart);
                assert!(matches!(s.camera, Camera::Actual));
                assert_eq!(s.scroll.offset(), Point::default());
                let shell = s.measure_shell(w, c.text_scale_factor());
                let width = shell.layout.canvas.w as f32;
                let camera_height = shell.canvas_bar();
                let height = shell.layout.canvas.h as f32 - camera_height;
                let canvas = s.flow_bounds().unwrap();
                let body_bottom = px((shell.layout.canvas.y + shell.layout.canvas.h) as f32);
                assert_eq!(canvas.size, size(px(width), px(height)));
                assert_eq!(body_bottom - canvas.bottom(), px(camera_height));
                assert!(body_bottom <= w.viewport_size().height);
                assert!(s.scroll.max_offset().y > px(100.));
                assert_eq!(snapshot(s), baseline);
                (canvas, body_bottom)
            });
            assert!(test.debug_bounds("lower-bar").is_none());
            let camera_strip = test.debug_bounds("designer-camera-strip").unwrap();
            let zoom = test
                .debug_bounds("zoom-reset")
                .expect("mounted zoom control");
            assert!(camera_strip.contains(&zoom.center()));
            assert!(!camera_strip.intersects(&canvas));
            assert!(camera_strip.bottom() <= shell_bottom);
            let start = point(canvas.left() + px(16.), canvas.center().y);
            let end = start - point(px(0.), px(38.));
            test.simulate_mouse_down(zoom.center(), MouseButton::Middle, Default::default());
            test.simulate_mouse_move(end, MouseButton::Middle, Default::default());
            test.simulate_mouse_up(end, MouseButton::Middle, Default::default());
            assert_eq!(
                studio.read_with(test, |s, _| s.scroll.offset()),
                Point::default()
            );

            test.simulate_mouse_down(start, MouseButton::Middle, Default::default());
            test.simulate_mouse_move(end, MouseButton::Middle, Default::default());
            test.simulate_mouse_up(end, MouseButton::Middle, Default::default());
            draw(test);
            let pan = studio.read_with(test, |s, _| {
                let offset = s.scroll.offset();
                assert_eq!(offset, point(px(0.), px(-38.)));
                assert_eq!(snapshot(s), baseline);
                offset
            });

            choose_zoom(test, "view.fit-selection");
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                let b = s.canvas_controls.borrow()["node-aperture-tail"]
                    .bounds
                    .get();
                assert!(
                    canvas.contains(&b.center()),
                    "{locale:?} Fit Selection: {canvas:?} / {b:?}"
                );
                assert_eq!(snapshot(s), baseline);
            });
            test.simulate_keystrokes("f");
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                assert!(matches!(s.camera, Camera::Fit));
                assert_eq!(s.flow_bounds(), Some(canvas));
                assert_eq!(s.scroll.offset(), Point::default());
                assert_eq!(snapshot(s), baseline);
            });

            test.simulate_keystrokes("alt-3");
            draw(test);
            test.update(|_, c| {
                let s = studio.read(c);
                assert!(s.document.editable().unwrap().view == View::Steps);
                assert_eq!(s.scroll.bounds(), steps);
                assert_eq!(s.scroll.offset(), Point::default());
                assert_eq!(snapshot(s), baseline);
            });
            assert!(test.debug_bounds("zoom-reset").is_none());
            eprintln!(
                "R3-APERTURE-ONLY {locale:?} {width}x{height}: Steps={steps:?} wheel={steps_scroll:?}; Flowchart={canvas:?} pan={pan:?}; camera={camera_strip:?}; Fit and history unchanged"
            );
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "camera/reveal_selected_test.rs"]
mod reveal_selected_test;
