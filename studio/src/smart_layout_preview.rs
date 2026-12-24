//! Read-only GPUI consumer of the pinned-in-source structured Smart Layout engine.
use super::*;
use lensweft_flow_layout::{
    Density, Direction, Edge, Kind as StepKind, Layout, LayoutOpts, Role as LayoutRole, Step,
    TextMeasure, Words,
    arrowhead::terminal_arrow,
    projection::{ProjectionMode, SmartState, project},
};

const MAX_STEPS: usize = 96;
const MIN_SCALE: f32 = 0.7;

#[derive(Clone, Copy)]
enum RouteEmphasis {
    Base,
    Incoming,
    Outgoing,
}

impl RouteEmphasis {
    fn for_edge(edge: &Edge, selected: Option<&Id>) -> Self {
        match selected.map(Id::as_str) {
            Some(id) if edge.to == id => Self::Incoming,
            Some(id) if edge.from == id => Self::Outgoing,
            _ => Self::Base,
        }
    }

    fn color(self, theme: Theme) -> u32 {
        match self {
            Self::Base => theme.meaningful_edge,
            Self::Incoming => theme.success,
            Self::Outgoing => theme.accent,
        }
    }
}

pub(super) struct Preview {
    pin: DraftPin,
    layout: Layout,
    selected: Option<Id>,
    selection_epoch: u64,
    authored_order: Vec<Id>,
    focus: FocusHandle,
    direction_focus: FocusHandle,
    density_focus: FocusHandle,
    fit_focus: FocusHandle,
    density: Option<Density>,
    auto_view: Option<(lensweft_flow_layout::Size, SmartState)>,
    fit: bool,
    reveal_focus: FocusHandle,
    designer_focus: FocusHandle,
    branch_focus: [FocusHandle; 2],
    layout_visit: Rc<()>,
    scroll: ScrollHandle,
}

impl Preview {
    fn scale(&self, window: &Window) -> f32 {
        if self.fit {
            let aperture = self.scroll.bounds();
            if !aperture.is_empty() {
                return ((f32::from(aperture.size.width) - 12.) / self.layout.size.w as f32)
                    .min((f32::from(aperture.size.height) - 12.) / self.layout.size.h as f32)
                    .clamp(f32::EPSILON, 1.);
            }
        }
        let size = window.viewport_size();
        ((f32::from(size.width) - 32.) / self.layout.size.w as f32)
            .min((f32::from(size.height) - 118.) / self.layout.size.h as f32)
            .clamp(MIN_SCALE, 1.)
    }

    fn authored_neighbor(&self, forward: bool) -> Option<Id> {
        let current = self
            .selected
            .as_ref()
            .and_then(|selected| self.authored_order.iter().position(|id| id == selected));
        let next = match (current, forward) {
            (Some(index), true) => index.checked_add(1)?,
            (Some(index), false) => index.checked_sub(1)?,
            (None, true) => 0,
            (None, false) => self.authored_order.len().checked_sub(1)?,
        };
        self.authored_order.get(next).cloned()
    }

    fn authored_branches(&self) -> impl Iterator<Item = (&str, &Id)> {
        let selected = self.selected.as_ref().map(Id::as_str);
        self.layout.edges.iter().filter_map(move |edge| {
            if edge.kind != "branch" || selected != Some(edge.from.as_str()) {
                return None;
            }
            let target = self
                .authored_order
                .iter()
                .find(|id| id.as_str() == edge.to)?;
            Some((edge.label.as_deref()?, target))
        })
    }

    fn selection_caption(&self, locale: Locale) -> Option<String> {
        let selected = self.selected.as_ref()?;
        let index = self.authored_order.iter().position(|id| id == selected)?;
        let label = self
            .layout
            .nodes
            .iter()
            .find(|node| node.id == selected.as_str())?
            .label
            .as_deref()?;
        let step = locale.label(Msg::Source("Step", "Bước"));
        Some(format!(
            "{step} {}/{}: {label}",
            index + 1,
            self.authored_order.len()
        ))
    }

    fn selected_bounds(&self) -> Option<lensweft_flow_layout::Rect> {
        let id = self.selected.as_ref()?.as_str();
        self.layout
            .nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.bounds)
    }

    fn scroll_to(&self, offset: Point<Pixels>, window: &mut Window) {
        let max = self.scroll.max_offset();
        let offset = point(
            offset.x.clamp(-max.x, px(0.)),
            offset.y.clamp(-max.y, px(0.)),
        );
        if offset != self.scroll.offset() {
            self.scroll.set_offset(offset);
            window.refresh();
        }
    }

    fn key_scroll(&self, key: &str, window: &mut Window) -> bool {
        let viewport = self.scroll.bounds();
        if viewport.is_empty() {
            return false;
        }
        let mut offset = self.scroll.offset();
        let step = px(32.);
        match key {
            "left" => offset.x += step,
            "right" => offset.x -= step,
            "up" => offset.y += step,
            "down" => offset.y -= step,
            "pageup" | "pagedown" | "home" | "end" => {
                let horizontal = self.layout.direction == Direction::LeftToRight;
                let (axis, span, max) = if horizontal {
                    (
                        &mut offset.x,
                        viewport.size.width,
                        self.scroll.max_offset().x,
                    )
                } else {
                    (
                        &mut offset.y,
                        viewport.size.height,
                        self.scroll.max_offset().y,
                    )
                };
                let page = (span - step).max(step);
                *axis = match key {
                    "pageup" => *axis + page,
                    "pagedown" => *axis - page,
                    "home" => px(0.),
                    _ => -max,
                };
            }
            _ => return false,
        }
        self.scroll_to(offset, window);
        true
    }

    fn selected_center(&self, window: &Window) -> Option<Point<Pixels>> {
        let node = self.selected_bounds()?;
        let viewport = self.scroll.bounds();
        if viewport.is_empty() {
            return None;
        }
        let z = self.scale(window);
        Some(
            self.scroll.offset()
                + point(
                    (viewport.size.width - px(self.layout.size.w as f32 * z)).max(px(0.)) / 2.
                        + px((node.x + node.w / 2.) as f32 * z),
                    (viewport.size.height - px(self.layout.size.h as f32 * z)).max(px(0.)) / 2.
                        + px((node.y + node.h / 2.) as f32 * z),
                ),
        )
    }

    fn visible_selected_center(&self, window: &Window) -> Option<Point<Pixels>> {
        let viewport = self.scroll.bounds();
        self.selected_center(window)
            .filter(|center| viewport.contains(&(viewport.origin + *center)))
    }

    fn offset_for_anchor(&self, anchor: Point<Pixels>, window: &Window) -> Option<Point<Pixels>> {
        let viewport = self.scroll.bounds();
        let center = self.selected_center(window)?;
        // Avoid anchoring at a rounded edge. A reflow can leave the old
        // visible center at the very last DIP in the usable aperture.
        let inside = |axis: Pixels, span: Pixels| {
            let inset = px(12.).min(span / 2.);
            axis.clamp(inset, span - inset)
        };
        let target = point(
            inside(anchor.x, viewport.size.width),
            inside(anchor.y, viewport.size.height),
        );
        let z = self.scale(window);
        // The old ScrollHandle maximum belongs to the previous layout.
        // Seed against the actual frame dimensions of the new projection.
        let max_x = (px(self.layout.size.w as f32 * z) - viewport.size.width).max(px(0.));
        let max_y = (px(self.layout.size.h as f32 * z) - viewport.size.height).max(px(0.));
        let wanted = self.scroll.offset() + target - center;
        Some(point(
            wanted.x.clamp(-max_x, px(0.)),
            wanted.y.clamp(-max_y, px(0.)),
        ))
    }

    fn reveal_selected(&self, window: &mut Window) {
        let Some(node) = self.selected_bounds() else {
            return;
        };
        let viewport = self.scroll.bounds();
        if viewport.is_empty() {
            return;
        }
        let z = self.scale(window);
        let offset = self.scroll.offset();
        let w = viewport.size.width;
        let h = viewport.size.height;
        // Same centered frame used by the renderer. Work in viewport-local DIP
        // so no authoring camera or workflow selection is consulted.
        let x = offset.x
            + (w - px(self.layout.size.w as f32 * z)).max(px(0.)) / 2.
            + px(node.x as f32 * z);
        let y = offset.y
            + (h - px(self.layout.size.h as f32 * z)).max(px(0.)) / 2.
            + px(node.y as f32 * z);
        let correction = |origin: Pixels, size: Pixels, aperture: Pixels| {
            if size > aperture {
                aperture / 2. - (origin + size / 2.)
            } else {
                (-origin).max(px(0.)) - (origin + size - aperture).max(px(0.))
            }
        };
        self.scroll_to(
            offset
                + point(
                    correction(x, px(node.w as f32 * z), w),
                    correction(y, px(node.h as f32 * z), h),
                ),
            window,
        );
    }
}

fn measured_view(scroll: &ScrollHandle) -> Option<lensweft_flow_layout::Size> {
    let bounds = scroll.bounds();
    let w = f64::from(f32::from(bounds.size.width));
    let h = f64::from(f32::from(bounds.size.height));
    (w >= 1. && h >= 1.).then_some(lensweft_flow_layout::Size { w, h })
}

fn density_name(locale: Locale, density: Option<Density>) -> &'static str {
    locale.label(match density {
        None => Msg::Source("Auto", "Tự động"),
        Some(Density::Compact) => Msg::Source("Compact", "Gọn"),
        Some(Density::Normal) => Msg::Source("Normal", "Chuẩn"),
        Some(Density::Spacious) => Msg::Source("Spacious", "Thoáng"),
    })
}

fn steps(draft: &Draft, nodes: &[Node], locale: Locale, left: &mut usize) -> Option<Vec<Step>> {
    nodes
        .iter()
        .map(|node| {
            *left = left.checked_sub(1)?;
            let kind = match node {
                Node::Action { .. } => StepKind::Action,
                Node::ForEach { body, .. } => StepKind::ForEach(steps(draft, body, locale, left)?),
                Node::If {
                    then_body,
                    else_body,
                    ..
                }
                | Node::IfV2 {
                    then_body,
                    else_body,
                    ..
                } => StepKind::If {
                    then_body: steps(draft, then_body, locale, left)?,
                    else_body: steps(draft, else_body, locale, left)?,
                },
            };
            Some(Step {
                id: node.id().as_str().to_owned(),
                label: draft.localized_title(node, locale).to_owned(),
                kind,
            })
        })
        .collect()
}

fn append_authored_order(nodes: &[Node], ids: &mut Vec<Id>) {
    for node in nodes {
        ids.push(node.id().clone());
        if let Node::If {
            then_body,
            else_body,
            ..
        }
        | Node::IfV2 {
            then_body,
            else_body,
            ..
        } = node
        {
            append_authored_order(then_body, ids);
            append_authored_order(else_body, ids);
        }
    }
}

struct NativeText<'a> {
    window: &'a Window,
    locale: Locale,
}

impl TextMeasure for NativeText<'_> {
    fn width(&self, label: &str) -> f64 {
        let run = gpui::TextRun {
            len: label.len(),
            font: gpui::font(adaptive::FAMILY),
            color: rgb(0).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = self.window.text_system().shape_line(
            label.to_owned().into(),
            px(metrics::CAPTION),
            &[run],
            None,
        );
        f64::from(f32::from(line.width).ceil())
    }

    fn branch_label(&self, _: &Step, key: &str, default: &str) -> String {
        match key {
            "body" => self.locale.label(Msg::Source("Loop body", "Thân vòng lặp")),
            "then" => self.locale.label(Msg::ThenBranch),
            "else" => self.locale.label(Msg::ElseBranch),
            _ => default,
        }
        .to_owned()
    }
}

impl Studio {
    pub(super) fn smart_layout_preview_trigger(
        &self,
        show_label: bool,
        height: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self
            .locale
            .label(Msg::Source("Preview layout", "Xem trước bố cục"));
        let pin = DraftPin::current(self).map(Rc::new);
        let key_pin = pin.clone();
        let reason = self.document.editable().and_then(|d| {
            d.document()
                .body()
                .is_empty()
                .then(|| {
                    self.locale.label(Msg::Source(
                        "Add a step to preview layout.",
                        "Thêm bước để xem trước bố cục.",
                    ))
                })
                .or_else(|| {
                    // Use the same count and recursion limit as the projection input.
                    fn fits(nodes: &[Node], left: &mut usize) -> bool {
                        nodes.iter().all(|node| {
                            let Some(next) = left.checked_sub(1) else {
                                return false;
                            };
                            *left = next;
                            match node {
                                Node::If {
                                    then_body,
                                    else_body,
                                    ..
                                }
                                | Node::IfV2 {
                                    then_body,
                                    else_body,
                                    ..
                                } => fits(then_body, left) && fits(else_body, left),
                                Node::Action { .. } => true,
                                Node::ForEach { body, .. } => fits(body, left),
                            }
                        })
                    }
                    (!fits(d.document().body(), &mut { MAX_STEPS })).then(|| {
                        self.locale.label(Msg::Source(
                            "Layout preview shows up to 96 steps.",
                            "Chỉ xem trước bố cục tối đa 96 bước.",
                        ))
                    })
                })
        });
        if let Some(reason) = reason {
            return div()
                .id("unavailable-smart-layout-preview")
                .debug_selector(|| "smart-layout-preview".into())
                .role(Role::Label)
                .h(px(height))
                .px_2()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap_1()
                .text_color(rgb(theme.muted))
                .aria_label(label)
                .aria_description(reason)
                .tooltip(commands::tip(theme, reason))
                .child(Icon::PreviewLayout.glyph(theme.muted))
                .when(show_label, |status| status.child(label));
        }
        button(theme, "smart-layout-preview")
            .debug_selector(|| "smart-layout-preview".into())
            .key_context("ActivateChoice")
            .track_focus(&self.smart_layout_trigger)
            .h(px(height))
            .px_2()
            .flex_none()
            .justify_center()
            .gap_1()
            .aria_label(label)
            .tooltip(commands::tip(theme, label))
            .child(Icon::PreviewLayout.glyph(theme.accent))
            .when(show_label, |button| button.child(label))
            .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                if studio.smart_layout_trigger.is_focused(window)
                    && let Some(pin) = &key_pin
                {
                    studio.open_smart_layout_preview(pin, window, cx);
                }
            }))
            .on_click(cx.listener(move |studio, _, window, cx| {
                if let Some(pin) = &pin {
                    studio.open_smart_layout_preview(pin, window, cx);
                }
            }))
    }

    fn open_smart_layout_preview(
        &mut self,
        pin: &DraftPin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || !self.smart_layout_trigger.is_rendered(window)
            || self.blocked(cx)
            || self.reorder.is_some()
            || self.workbench.drag.is_some()
            || cx.has_active_drag()
            || self.debugger.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.smart_layout_preview.is_some()
            || !pin.matches(self)
        {
            return;
        }
        let Some(draft) = self
            .document
            .editable()
            .filter(|draft| draft.view == View::Flowchart)
        else {
            return;
        };
        let Some(current) = DraftPin::current(self) else {
            return;
        };
        let direction = match pin.orientation {
            Orientation::Vertical => Direction::TopToBottom,
            Orientation::Horizontal => Direction::LeftToRight,
        };
        let Some((layout, _)) =
            self.project_smart_preview(draft, direction, None, None, None, window)
        else {
            return;
        };
        let focus = cx.focus_handle().tab_stop(true);
        let selected = draft.selected.clone();
        // Projection has already checked the MAX_STEPS bound. Use the authored
        // order, not the renderer's order, which also contains synthetic joins.
        let mut authored_order = Vec::new();
        append_authored_order(draft.document().body(), &mut authored_order);
        let scroll = ScrollHandle::new();
        self.smart_layout_preview = Some(Preview {
            pin: current,
            layout,
            selected,
            selection_epoch: 0,
            authored_order,
            focus: focus.clone(),
            direction_focus: cx.focus_handle().tab_stop(true),
            density_focus: cx.focus_handle().tab_stop(true),
            fit_focus: cx.focus_handle().tab_stop(true),
            density: None,
            auto_view: None,
            fit: false,
            reveal_focus: cx.focus_handle().tab_stop(true),
            designer_focus: cx.focus_handle().tab_stop(true),
            branch_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            layout_visit: Rc::new(()),
            scroll,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn project_smart_preview(
        &self,
        draft: &Draft,
        direction: Direction,
        density: Option<Density>,
        aperture: Option<lensweft_flow_layout::Size>,
        previous: Option<&SmartState>,
        window: &Window,
    ) -> Option<(Layout, SmartState)> {
        let body = steps(draft, draft.document().body(), self.locale, &mut {
            MAX_STEPS
        })
        .filter(|body| !body.is_empty())?;
        let options = LayoutOpts {
            dir: direction,
            words: Words {
                start: self.locale.label(Msg::FlowStart).into(),
                end: self.locale.label(Msg::FlowEnd).into(),
                empty: self.locale.label(Msg::Source("Empty", "Trống")).into(),
                ..Words::default()
            },
            ..LayoutOpts::default()
        };
        let size = window.viewport_size();
        let viewport = aperture.unwrap_or(lensweft_flow_layout::Size {
            w: f64::from(f32::from(size.width) - 32.).max(1.),
            h: f64::from(f32::from(size.height) - 118.).max(1.),
        });
        let identity = format!(
            "{}:{}:{}",
            draft.document().id().as_str(),
            draft.document().revision(),
            self.locale.name()
        );
        let text = NativeText {
            window,
            locale: self.locale,
        };
        let result = project(
            &body,
            &options,
            &text,
            &Default::default(),
            ProjectionMode::Smart {
                viewport,
                identity: &identity,
                locked: lensweft_flow_layout::smart::Lock {
                    direction: Some(direction),
                    density,
                },
                previous,
                force: false,
            },
        )
        .ok()?;
        let layout = lensweft_flow_layout::smart::preview_if_arms(
            &body,
            &options,
            viewport,
            &text,
            result.geometry.layout,
        );
        Some((layout, result.smart?.state().clone()))
    }

    fn rotate_smart_preview(
        &mut self,
        focus: &FocusHandle,
        layout_visit: &Rc<()>,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(focus, window) else {
            return;
        };
        self.change_preview_arrangement(
            focus,
            layout_visit,
            direction,
            preview.density,
            window,
            cx,
        );
    }

    fn change_preview_arrangement(
        &mut self,
        focus: &FocusHandle,
        layout_visit: &Rc<()>,
        direction: Direction,
        density: Option<Density>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(focus, window) else {
            return;
        };
        if !Rc::ptr_eq(&preview.layout_visit, layout_visit)
            || (preview.layout.direction == direction && preview.density == density)
        {
            return;
        }
        let anchor = preview.visible_selected_center(window);
        let aperture = measured_view(&preview.scroll);
        let Some((layout, state)) = self.document.editable().and_then(|draft| {
            self.project_smart_preview(draft, direction, density, aperture, None, window)
        }) else {
            return;
        };
        let preview = self.smart_layout_preview.as_mut().unwrap();
        preview.layout = layout;
        preview.density = density;
        preview.auto_view = aperture
            .filter(|_| density.is_none())
            .map(|view| (view, state));
        self.reframe_preview(focus, anchor, window, cx);
    }

    fn toggle_preview_fit(
        &mut self,
        focus: &FocusHandle,
        layout_visit: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(focus, window) else {
            return;
        };
        if !Rc::ptr_eq(&preview.layout_visit, layout_visit) || preview.scroll.bounds().is_empty() {
            return;
        }
        let fit = !preview.fit;
        let anchor = (!fit)
            .then(|| preview.visible_selected_center(window))
            .flatten();
        self.smart_layout_preview.as_mut().unwrap().fit = fit;
        self.reframe_preview(focus, anchor, window, cx);
    }

    fn reframe_preview(
        &mut self,
        focus: &FocusHandle,
        anchor: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = self.smart_layout_preview.as_mut().unwrap();
        let next_visit = Rc::new(());
        preview.layout_visit = next_visit.clone();
        // Seed the next paint using the most recent measured aperture. A
        // delayed callback by itself can briefly remount at the origin and
        // entirely lose the selected step in a shorter wrapped-header view.
        let seeded = anchor
            .and_then(|anchor| preview.offset_for_anchor(anchor, window))
            .unwrap_or_default();
        preview.scroll.set_offset(seeded);
        cx.notify();
        let Some(anchor) = anchor else { return };
        let focus = focus.clone();
        // Correct against the newly measured aperture, only on the exact
        // generation and before a user scroll replaces the seeded offset.
        cx.on_next_frame(window, move |_, window, c| {
            c.on_next_frame(window, move |studio, window, _| {
                let Some(preview) = studio
                    .current_preview(&focus, window)
                    .filter(|preview| Rc::ptr_eq(&preview.layout_visit, &next_visit))
                else {
                    return;
                };
                let observed = preview.scroll.offset();
                if (observed.x - seeded.x).abs() > px(0.02)
                    || (observed.y - seeded.y).abs() > px(0.02)
                {
                    return;
                }
                if let Some(offset) = preview.offset_for_anchor(anchor, window) {
                    preview.scroll_to(offset, window);
                }
            });
        });
    }

    fn close_smart_layout_preview(
        &mut self,
        origin: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .smart_layout_preview
            .as_ref()
            .is_some_and(|preview| &preview.focus == origin)
        {
            return;
        }
        let current = self.smart_layout_preview.take().unwrap();
        if current.pin.matches(self)
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.view == View::Flowchart)
        {
            window.focus(&self.smart_layout_trigger, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn inspect_preview_step(
        &mut self,
        focus: &FocusHandle,
        visit: &Rc<()>,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(focus, window) else {
            return;
        };
        if !Rc::ptr_eq(&preview.layout_visit, visit) || !preview.authored_order.contains(&id) {
            return;
        }
        let preview = self.smart_layout_preview.as_mut().unwrap();
        if preview.selected.as_ref() != Some(&id) {
            preview.selection_epoch = preview.selection_epoch.wrapping_add(1);
        }
        preview.selected = Some(id);
        preview.reveal_selected(window);
        cx.notify();
    }

    fn follow_preview_branch(
        &mut self,
        focus: &FocusHandle,
        visit: &Rc<()>,
        origin: &Id,
        target: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(focus, window) else {
            return;
        };
        if !Rc::ptr_eq(&preview.layout_visit, visit)
            || preview.selected.as_ref() != Some(origin)
            || !preview.authored_branches().any(|(_, id)| id == target)
        {
            return;
        }
        self.inspect_preview_step(focus, visit, target.clone(), window, cx);
        // The branch controls can disappear at a leaf. Keep keyboard browsing
        // in the same preview rather than leaving focus on a removed control.
        window.focus(focus, cx);
    }

    fn smart_layout_branch_controls(
        &self,
        preview: &Preview,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(origin) = preview.selected.as_ref() else {
            return Vec::new();
        };
        let follow = self
            .locale
            .label(Msg::Source("Follow branch", "Theo nhánh"));
        preview
            .authored_branches()
            .zip(&preview.branch_focus)
            .map(|((label, target), control)| {
                let id = format!("smart-layout-preview-follow-{}", target.as_str());
                let accessible = format!("{follow}: {label}");
                let follow_click = (
                    preview.focus.clone(),
                    preview.layout_visit.clone(),
                    origin.clone(),
                    target.clone(),
                );
                let follow_key = follow_click.clone();
                let key_focus = control.clone();
                button(theme, SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .key_context("ActivateChoice")
                    .track_focus(control)
                    .h(px(24.))
                    .px_2()
                    .border_color(rgb(theme.control_outline))
                    .aria_label(accessible.clone())
                    .tooltip(commands::tip(theme, &accessible))
                    .child(label.to_owned())
                    .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                        if key_focus.is_focused(window) {
                            let (focus, visit, origin, target) = &follow_key;
                            studio.follow_preview_branch(focus, visit, origin, target, window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        let (focus, visit, origin, target) = &follow_click;
                        studio.follow_preview_branch(focus, visit, origin, target, window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn reveal_preview_step_in_designer(
        &mut self,
        caller: &FocusHandle,
        visit: &Rc<()>,
        target: &Id,
        selection_epoch: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.current_preview(caller, window) else {
            return;
        };
        if !Rc::ptr_eq(&preview.layout_visit, visit)
            || preview.selection_epoch != selection_epoch
            || preview.selected.as_ref() != Some(target)
            || !preview.authored_order.contains(target)
            || !preview.designer_focus.is_rendered(window)
            || self.workbench.drawer.is_some()
        {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let target = target.clone();
        let pose = (self.camera, self.scroll.offset());
        self.close_smart_layout_preview(caller, window, cx);
        if let Some(draft) = self.document.editable_mut() {
            draft.selected = Some(target.clone());
        }
        self.retire_branch_caller();
        cx.notify();
        // Wait for measured live Canvas bounds, not the preview's geometry.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |studio, window, cx| {
                if studio.smart_layout_preview.is_none()
                    && pin.matches(studio)
                    && studio.smart_layout_trigger.is_focused(window)
                    && (studio.camera, studio.scroll.offset()) == pose
                    && studio.document.editable().is_some_and(|draft| {
                        draft.view == View::Flowchart && draft.selected.as_ref() == Some(&target)
                    })
                    && let Some(paint) = studio.fit_selection_paint(cx)
                {
                    studio.focus_camera_selection(&paint, window, cx);
                }
            });
        });
    }

    fn smart_layout_designer_control(
        &self,
        preview: &Preview,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let target = preview.selected.as_ref()?.clone();
        if self.workbench.drawer.is_some() || !preview.authored_order.contains(&target) {
            return None;
        }
        let label = self.locale.label(Msg::Source(
            "Reveal in Designer",
            "Hiện trong Trình thiết kế",
        ));
        // GPUI must not carry a pending mouse press across a different
        // selection or layout, including a return to the same authored ID.
        use std::hash::{Hash as _, Hasher as _};
        let mut digest = std::hash::DefaultHasher::new();
        ElementId::from(&preview.designer_focus).hash(&mut digest);
        Rc::as_ptr(&preview.layout_visit).hash(&mut digest);
        preview.selection_epoch.hash(&mut digest);
        let element =
            ElementId::NamedInteger("smart-layout-preview-designer".into(), digest.finish());
        let click = (
            preview.focus.clone(),
            preview.layout_visit.clone(),
            target,
            preview.selection_epoch,
        );
        let keys = click.clone();
        let control = preview.designer_focus.clone();
        Some(
            button(theme, element)
                .debug_selector(|| "smart-layout-preview-designer".into())
                .key_context("ActivateChoice")
                .track_focus(&preview.designer_focus)
                .flex_none()
                .min_w(px(32.))
                .justify_center()
                .aria_label(label)
                .tooltip(commands::tip(theme, label))
                .child(Icon::Right.glyph(theme.accent))
                .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                    if control.is_focused(window) {
                        studio.reveal_preview_step_in_designer(
                            &keys.0, &keys.1, &keys.2, keys.3, window, cx,
                        );
                    }
                }))
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.reveal_preview_step_in_designer(
                        &click.0, &click.1, &click.2, click.3, window, cx,
                    );
                })),
        )
    }

    fn current_preview(&self, focus: &FocusHandle, window: &Window) -> Option<&Preview> {
        self.smart_layout_preview.as_ref().filter(|preview| {
            &preview.focus == focus
                && preview.focus.is_rendered(window)
                && window.is_window_active()
                && preview.pin.matches(self)
                && self
                    .document
                    .editable()
                    .is_some_and(|draft| draft.view == View::Flowchart)
        })
    }

    pub(super) fn smart_layout_preview_view(
        &self,
        preview: &Preview,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        if preview.fit || preview.density.is_none() {
            let before = preview.scroll.bounds();
            let anchor = preview.visible_selected_center(window);
            let offset = preview.scroll.offset();
            let focus = preview.focus.clone();
            let visit = preview.layout_visit.clone();
            cx.on_next_frame(window, move |_, window, c| {
                c.on_next_frame(window, move |studio, window, c| {
                    let Some(preview) = studio
                        .current_preview(&focus, window)
                        .filter(|preview| Rc::ptr_eq(&preview.layout_visit, &visit))
                    else {
                        return;
                    };
                    let fit_changed = preview.fit && preview.scroll.bounds() != before;
                    if let Some(aperture) = measured_view(&preview.scroll)
                        && preview.density.is_none()
                        && preview
                            .auto_view
                            .as_ref()
                            .is_none_or(|(last, _)| *last != aperture)
                    {
                        let direction = preview.layout.direction;
                        let prior = preview.auto_view.as_ref().map(|(_, state)| state);
                        let anchor = anchor.filter(|_| preview.scroll.offset() == offset);
                        if let Some((layout, state)) =
                            studio.document.editable().and_then(|draft| {
                                studio.project_smart_preview(
                                    draft,
                                    direction,
                                    None,
                                    Some(aperture),
                                    prior,
                                    window,
                                )
                            })
                        {
                            let preview = studio.smart_layout_preview.as_mut().unwrap();
                            preview.auto_view = Some((aperture, state));
                            if preview.layout != layout {
                                preview.layout = layout;
                                if anchor.is_some() {
                                    studio.reframe_preview(&focus, anchor, window, c);
                                } else {
                                    // Never snap a newly panned or unselected view to its origin.
                                    preview.layout_visit = Rc::new(());
                                    c.notify();
                                }
                            }
                        }
                    }
                    if fit_changed {
                        c.notify();
                    }
                });
            });
        }
        let narrow = crate::workbench::Band::of(adaptive::viewport(window).0)
            == crate::workbench::Band::Single;
        let theme = self.theme();
        let title = self.locale.label(Msg::Source(
            "Smart Layout preview",
            "Xem trước bố cục thông minh",
        ));
        let help = self.locale.label(Msg::Source(
            "Read-only preview · Pins not included · Workflow unchanged",
            "Chỉ xem · Không gồm vị trí ghim · Không đổi quy trình",
        ));
        let visible_help = if narrow {
            self.locale.label(Msg::Source(
                "Read-only · Pins omitted · Draft unchanged",
                "Chỉ xem · Không gồm ghim · Không đổi bản nháp",
            ))
        } else {
            help
        };
        let back = self
            .locale
            .label(Msg::Source("Back to Flowchart", "Về lưu đồ"));
        let caller = preview.focus.clone();
        let close = caller.clone();
        let close_key = caller.clone();
        let keys = self.locale.label(Msg::Source(
            "Arrows pan. Page Up, Page Down, Home and End move along the layout. Ctrl+Up and Ctrl+Down show the previous and next step.",
            "Dùng phím mũi tên để cuộn. Page Up, Page Down, Home và End di chuyển theo chiều bố cục. Ctrl+Lên và Ctrl+Xuống xem bước trước và bước sau.",
        ));
        let reveal = self
            .locale
            .label(Msg::Source("Reveal selected step", "Hiện bước đã chọn"));
        let nav_focus = preview.focus.clone();
        let nav_visit = preview.layout_visit.clone();
        let selection_caption = preview.selection_caption(self.locale);
        let reveal_focus = preview.focus.clone();
        let reveal_key = reveal_focus.clone();
        let layout = &preview.layout;
        let direction = self.locale.label(match layout.direction {
            Direction::TopToBottom => Msg::Source("Top to bottom", "Từ trên xuống"),
            Direction::LeftToRight => Msg::Source("Left to right", "Từ trái sang phải"),
        });
        let next_density = match preview.density {
            None => Some(Density::Compact),
            Some(Density::Compact) => Some(Density::Normal),
            Some(Density::Normal) => Some(Density::Spacious),
            Some(Density::Spacious) => None,
        };
        let density_policy = density_name(self.locale, preview.density);
        let density_name_current = density_name(self.locale, Some(layout.density));
        let change_density = self.locale.label(Msg::Source(
            "Switch preview density to",
            "Đổi mật độ xem trước sang",
        ));
        let density_label = format!(
            "{change_density} {}",
            density_name(self.locale, next_density)
        );
        let fit_text = self.locale.label(if preview.fit {
            Msg::Source("Restore readable zoom", "Khôi phục cỡ xem dễ đọc")
        } else {
            Msg::Source("Fit preview to view", "Vừa khung xem trước")
        });
        let current_direction = layout.direction;
        let density_origin = preview.focus.clone();
        let density_visit = preview.layout_visit.clone();
        let density_key_origin = density_origin.clone();
        let density_key_visit = density_visit.clone();
        let fit_origin = preview.focus.clone();
        let fit_visit = preview.layout_visit.clone();
        let fit_key_origin = fit_origin.clone();
        let fit_key_visit = fit_visit.clone();
        let alternate = match layout.direction {
            Direction::TopToBottom => Direction::LeftToRight,
            Direction::LeftToRight => Direction::TopToBottom,
        };
        let rotate = self.locale.label(match alternate {
            Direction::LeftToRight => Msg::Source("Preview left to right", "Xem từ trái sang phải"),
            Direction::TopToBottom => Msg::Source("Preview top to bottom", "Xem từ trên xuống"),
        });
        let rotate_focus = preview.focus.clone();
        let rotate_visit = preview.layout_visit.clone();
        let rotate_key_focus = rotate_focus.clone();
        let rotate_key_visit = rotate_visit.clone();
        let policy_label = self
            .locale
            .label(Msg::Source("Density setting", "Thiết lập mật độ"));
        let arrangement = if narrow {
            format!("{direction} · {density_name_current} ({density_policy})")
        } else {
            format!("{direction} · {density_name_current} · {policy_label}: {density_policy}")
        };
        let z = preview.scale(window);
        let coord = |p: lensweft_flow_layout::Point| (p.x as f32 * z, p.y as f32 * z);
        let mut base = Vec::new();
        let mut incoming = Vec::new();
        let mut outgoing = Vec::new();
        for edge in &layout.edges {
            match RouteEmphasis::for_edge(edge, preview.selected.as_ref()) {
                RouteEmphasis::Base => base.push(edge),
                RouteEmphasis::Incoming => incoming.push(edge),
                RouteEmphasis::Outgoing => outgoing.push(edge),
            }
        }
        let legend = preview.selected.as_ref().map(|_| {
            let arriving = self.locale.label(Msg::Source("Incoming", "Đi vào"));
            let leaving = self.locale.label(Msg::Source("Outgoing", "Đi ra"));
            (
                format!("{arriving}: {}", incoming.len()),
                format!("{leaving}: {}", outgoing.len()),
            )
        });
        // Paint incident routes over neutral routes where the geometry shares
        // a channel. The layout's actual edge and port identities stay intact.
        let paths = div()
            .absolute()
            .inset_0()
            .children(
                [
                    (RouteEmphasis::Base, base),
                    (RouteEmphasis::Incoming, incoming),
                    (RouteEmphasis::Outgoing, outgoing),
                ]
                .into_iter()
                .filter(|(_, group)| !group.is_empty())
                .map(|(emphasis, group)| {
                    let segments = group
                        .iter()
                        .flat_map(|e| e.points.windows(2).map(|p| (coord(p[0]), coord(p[1]))))
                        .collect();
                    let arrows = group
                        .iter()
                        .filter(|_| super::flowchart_paint::show_arrowheads(z))
                        .filter_map(|e| {
                            let a = terminal_arrow(e, 5., 3.)?;
                            Some([coord(a.tip), coord(a.base_left), coord(a.base_right)])
                        })
                        .collect();
                    Self::flowchart_paths(
                        segments,
                        arrows,
                        Theme {
                            meaningful_edge: emphasis.color(theme),
                            ..theme
                        },
                    )
                }),
            )
            .into_any_element();
        let items = layout.nodes.iter().map(|node| {
            let r = node.bounds;
            let selected = preview
                .selected
                .as_ref()
                .is_some_and(|id| id.as_str() == node.id);
            let label = node.label.clone().unwrap_or_default();
            let authored = preview
                .authored_order
                .iter()
                .find(|id| id.as_str() == node.id)
                .cloned();
            let content = match node.role {
                LayoutRole::End if node.id == "__start" || node.id == "__end" => {
                    Self::flowchart_terminal(node.id == "__start", label.into(), z, theme)
                }
                LayoutRole::Join => div()
                    .size_full()
                    .rounded_full()
                    .bg(rgb(theme.meaningful_edge))
                    .into_any_element(),
                LayoutRole::Empty => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(theme.muted))
                    .child(label)
                    .into_any_element(),
                _ => div()
                    .id(SharedString::from(format!(
                        "smart-layout-inspect-{}",
                        node.id
                    )))
                    .debug_selector({
                        let id = node.id.clone();
                        move || format!("smart-layout-node-{id}")
                    })
                    .size_full()
                    .flex()
                    .items_center()
                    .px_2()
                    .border_1()
                    .border_color(rgb(if selected {
                        theme.accent
                    } else {
                        theme.control_outline
                    }))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(if selected {
                        theme.selection
                    } else {
                        theme.node
                    }))
                    .when_some(authored, |card, id| {
                        let focus = preview.focus.clone();
                        let visit = preview.layout_visit.clone();
                        card.cursor_pointer()
                            .role(Role::Button)
                            .aria_label(label.clone())
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.inspect_preview_step(&focus, &visit, id.clone(), window, cx);
                            }))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(super::flowchart_paint::title_size(metrics::BODY, z)))
                            .child(label),
                    )
                    .into_any_element(),
            };
            div()
                .absolute()
                .left(px(r.x as f32 * z))
                .top(px(r.y as f32 * z))
                .w(px(r.w as f32 * z))
                .h(px(r.h as f32 * z))
                .child(content)
        });
        let labels = layout
            .edges
            .iter()
            .filter_map(|e| {
                Some((
                    e.label.as_ref()?,
                    e.label_box?,
                    RouteEmphasis::for_edge(e, preview.selected.as_ref()),
                ))
            })
            .map(|(label, r, emphasis)| {
                let color = match emphasis {
                    RouteEmphasis::Base => theme.muted,
                    _ => emphasis.color(theme),
                };
                div()
                    .absolute()
                    .left(px(r.x as f32 * z))
                    .top(px(r.y as f32 * z))
                    .w(px(r.w as f32 * z))
                    .h(px(r.h as f32 * z))
                    .text_color(rgb(color))
                    .text_size(px(super::flowchart_paint::caption_size(
                        metrics::CAPTION,
                        z,
                    )))
                    .child(label.clone())
            });
        let frame = Self::flowchart_frame(
            (layout.size.w as f32, layout.size.h as f32),
            z,
            paths,
            items.chain(labels).map(IntoElement::into_any_element),
        );
        div()
            .id("smart-layout-preview-view")
            .debug_selector(|| "smart-layout-preview-view".into())
            .role(Role::Dialog)
            .key_context("Studio")
            .aria_label(title)
            .aria_description(format!("{help}. {keys}"))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .font_family(adaptive::FAMILY)
            .on_key_down(
                cx.listener(move |studio, event: &KeyDownEvent, window, cx| {
                    if event.prefer_character_input {
                        return;
                    }
                    let Some(preview) = studio
                        .current_preview(&nav_focus, window)
                        .filter(|preview| Rc::ptr_eq(&preview.layout_visit, &nav_visit))
                    else {
                        return;
                    };
                    let key = event.keystroke.key.as_str();
                    let modifiers = event.keystroke.modifiers;
                    if modifiers
                        == (gpui::Modifiers {
                            control: true,
                            ..Default::default()
                        })
                        && matches!(key, "up" | "down")
                    {
                        if let Some(id) = preview.authored_neighbor(key == "down") {
                            studio.inspect_preview_step(&nav_focus, &nav_visit, id, window, cx);
                        }
                    } else if modifiers != Default::default() || !preview.key_scroll(key, window) {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_action(|_: &Tab, window, cx| {
                window.focus_next(cx);
                cx.stop_propagation();
            })
            .on_action(|_: &BackTab, window, cx| {
                window.focus_prev(cx);
                cx.stop_propagation();
            })
            .on_action(cx.listener(move |studio, _: &Dismiss, window, cx| {
                studio.close_smart_layout_preview(&caller, window, cx);
            }))
            .child(
                div()
                    .debug_selector(|| "smart-layout-preview-header".into())
                    .flex_none()
                    .flex()
                    .when(narrow, |header| {
                        header.flex_col().items_start().gap_1().py_1()
                    })
                    .when(!narrow, |header| header.items_center().gap_2().py_2())
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .debug_selector(|| "smart-layout-preview-heading".into())
                            .min_w_0()
                            .when(narrow, |heading| heading.w_full())
                            .when(!narrow, |heading| heading.flex_1())
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(
                                div()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(visible_help),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "smart-layout-preview-arrangement".into())
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(arrangement),
                            )
                            .when_some(selection_caption, |heading, caption| {
                                heading.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(metrics::CAPTION))
                                        .child(
                                            div()
                                                .id("smart-layout-preview-current-step")
                                                .debug_selector(|| {
                                                    "smart-layout-preview-current-step".into()
                                                })
                                                .role(Role::Status)
                                                .aria_label(caption.clone())
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(rgb(theme.ink))
                                                .truncate()
                                                .child(caption),
                                        )
                                        .children(
                                            self.smart_layout_branch_controls(preview, theme, cx),
                                        ),
                                )
                            })
                            .when_some(legend, |heading, (incoming, outgoing)| {
                                let chip = |text: String, emphasis: RouteEmphasis| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .w(px(10.))
                                                .h(px(2.))
                                                .bg(rgb(emphasis.color(theme))),
                                        )
                                        .child(text)
                                };
                                heading.child(
                                    div()
                                        .id("smart-layout-preview-connections")
                                        .debug_selector(|| {
                                            "smart-layout-preview-connections".into()
                                        })
                                        .role(Role::Status)
                                        .aria_label(format!("{incoming} · {outgoing}"))
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(8.))
                                        .text_size(px(metrics::CAPTION))
                                        .child(chip(incoming, RouteEmphasis::Incoming))
                                        .child(chip(outgoing, RouteEmphasis::Outgoing)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "smart-layout-preview-controls".into())
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_1()
                            .when(narrow, |controls| controls.w_full().flex_wrap())
                            .child(
                                button(theme, "smart-layout-preview-direction")
                                    .debug_selector(|| "smart-layout-preview-direction".into())
                                    .key_context("ActivateChoice")
                                    .track_focus(&preview.direction_focus)
                                    .flex_none()
                                    .min_w(px(32.))
                                    .justify_center()
                                    .aria_label(rotate)
                                    .tooltip(commands::tip(theme, rotate))
                                    .child(Icon::PreviewLayout.glyph(theme.accent))
                                    .on_action(cx.listener(
                                        move |studio, _: &ActivateChoice, window, cx| {
                                            if studio
                                                .current_preview(&rotate_key_focus, window)
                                                .is_some_and(|preview| {
                                                    preview.direction_focus.is_focused(window)
                                                })
                                            {
                                                studio.rotate_smart_preview(
                                                    &rotate_key_focus,
                                                    &rotate_key_visit,
                                                    alternate,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.rotate_smart_preview(
                                            &rotate_focus,
                                            &rotate_visit,
                                            alternate,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                button(theme, "smart-layout-preview-density")
                                    .debug_selector(|| "smart-layout-preview-density".into())
                                    .key_context("ActivateChoice")
                                    .track_focus(&preview.density_focus)
                                    .flex_none()
                                    .min_w(px(32.))
                                    .justify_center()
                                    .aria_label(density_label.clone())
                                    .tooltip(commands::tip(theme, &density_label))
                                    .child(Icon::Steps.glyph(theme.accent))
                                    .on_action(cx.listener(
                                        move |studio, _: &ActivateChoice, window, cx| {
                                            if studio
                                                .current_preview(&density_key_origin, window)
                                                .is_some_and(|preview| {
                                                    preview.density_focus.is_focused(window)
                                                })
                                            {
                                                studio.change_preview_arrangement(
                                                    &density_key_origin,
                                                    &density_key_visit,
                                                    current_direction,
                                                    next_density,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.change_preview_arrangement(
                                            &density_origin,
                                            &density_visit,
                                            current_direction,
                                            next_density,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                button(theme, "smart-layout-preview-fit")
                                    .debug_selector(|| "smart-layout-preview-fit".into())
                                    .key_context("ActivateChoice")
                                    .track_focus(&preview.fit_focus)
                                    .flex_none()
                                    .min_w(px(32.))
                                    .justify_center()
                                    .aria_label(fit_text)
                                    .aria_toggled(if preview.fit {
                                        Toggled::True
                                    } else {
                                        Toggled::False
                                    })
                                    .tooltip(commands::tip(theme, fit_text))
                                    .child(Icon::Canvas.glyph(theme.accent))
                                    .on_action(cx.listener(
                                        move |studio, _: &ActivateChoice, window, cx| {
                                            if studio
                                                .current_preview(&fit_key_origin, window)
                                                .is_some_and(|preview| {
                                                    preview.fit_focus.is_focused(window)
                                                })
                                            {
                                                studio.toggle_preview_fit(
                                                    &fit_key_origin,
                                                    &fit_key_visit,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.toggle_preview_fit(
                                            &fit_origin,
                                            &fit_visit,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .children(self.smart_layout_designer_control(preview, theme, cx))
                            .when(preview.selected_bounds().is_some(), |header| {
                                header.child(
                                    button(theme, "smart-layout-preview-reveal")
                                        .debug_selector(|| "smart-layout-preview-reveal".into())
                                        .key_context("ActivateChoice")
                                        .track_focus(&preview.reveal_focus)
                                        .flex_none()
                                        .px_2()
                                        .aria_label(reveal)
                                        .tooltip(commands::tip(theme, reveal))
                                        .child(Icon::Canvas.glyph(theme.accent))
                                        .on_action(cx.listener(
                                            move |studio, _: &ActivateChoice, window, _| {
                                                if let Some(preview) =
                                                    studio.current_preview(&reveal_key, window)
                                                    && preview.reveal_focus.is_focused(window)
                                                {
                                                    preview.reveal_selected(window);
                                                }
                                            },
                                        ))
                                        .on_click(cx.listener(move |studio, _, window, _| {
                                            if let Some(preview) =
                                                studio.current_preview(&reveal_focus, window)
                                            {
                                                preview.reveal_selected(window);
                                            }
                                        })),
                                )
                            })
                            .child(
                                button(theme, "smart-layout-preview-back")
                                    .debug_selector(|| "smart-layout-preview-back".into())
                                    .key_context("ActivateChoice")
                                    .track_focus(&preview.focus)
                                    .flex_none()
                                    .px_2()
                                    .aria_label(back)
                                    .child(back)
                                    .on_action(cx.listener(
                                        move |studio, _: &ActivateChoice, window, cx| {
                                            if studio
                                                .current_preview(&close_key, window)
                                                .is_some_and(|preview| {
                                                    preview.focus.is_focused(window)
                                                })
                                            {
                                                studio.close_smart_layout_preview(
                                                    &close_key, window, cx,
                                                );
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.close_smart_layout_preview(&close, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("smart-layout-preview-viewport")
                    .debug_selector(|| "smart-layout-preview-viewport".into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(rgb(theme.canvas))
                    .text_size(px(metrics::CAPTION * z))
                    .overflow_scroll()
                    .track_scroll(&preview.scroll)
                    .child(frame),
            )
    }

    pub(super) fn reconcile_smart_layout_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(preview) = &self.smart_layout_preview
            && (!preview.pin.matches(self)
                || self
                    .document
                    .editable()
                    .is_none_or(|draft| draft.view != View::Flowchart))
        {
            let focus = preview.focus.clone();
            self.close_smart_layout_preview(&focus, window, cx);
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    #[gpui::test]
    fn r4_smart_layout_stacks_nested_if_arms_without_crossings_or_edits(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let mut inner = wire["body"][0].clone();
        inner["id"] = "inner".into();
        inner["then"][0]["id"] = "upper".into();
        inner["else"][0]["id"] = "lower".into();
        wire["body"][0]["then"][0] = inner;
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("nested If fixture")
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(430.), px(820.)));
        let before = studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            let before = (draft.workflow_bytes(), draft.editor().history_state());
            s.document = Document::Editable(Box::new(draft));
            w.focus(&s.focus, c);
            c.notify();
            before
        });
        draw(visual);
        let trigger = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(trigger, Default::default());
        for _ in 0..4 {
            draw(visual);
            visual.update(|w, c| w.simulate_next_frame(c));
        }
        studio.read_with(visual, |s, _| {
            let layout = &s.smart_layout_preview.as_ref().unwrap().layout;
            let m = lensweft_flow_layout::metrics::metrics(layout, None, false);
            assert_eq!(
                (
                    m.overlaps,
                    m.crossings,
                    m.edge_node,
                    m.label_collisions,
                    m.non_orthogonal
                ),
                (0, 0, 0, 0, 0)
            );
            let bounds = |id: &str| layout.nodes.iter().find(|n| n.id == id).unwrap().bounds;
            for (first, second) in [("upper", "lower"), ("lower", "missing_attachment")] {
                let (a, b) = (bounds(first), bounds(second));
                assert_eq!(a.x, b.x);
                assert!(a.y + a.h < b.y);
            }
            let draft = s.document.editable().unwrap();
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                before
            );
        });
    }

    #[gpui::test]
    fn smart_layout_designer_handoff_refuses_a_press_from_a_retired_selection(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        for (locale, bounds) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(bounds);
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("has_attachment").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let snapshot = studio.read_with(visual, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    s.camera,
                )
            });
            let trigger = visual
                .debug_bounds("smart-layout-preview")
                .unwrap()
                .center();
            visual.simulate_click(trigger, Default::default());
            draw(visual);
            let selector = "smart-layout-preview-designer";
            let held = visual.debug_bounds(selector).unwrap().center();
            visual.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: held,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            });
            visual.simulate_keystrokes("ctrl-down");
            draw(visual);
            studio.read_with(visual, |s, _| {
                assert_eq!(
                    s.smart_layout_preview
                        .as_ref()
                        .unwrap()
                        .selected
                        .as_ref()
                        .map(Id::as_str),
                    Some("ready_for_review")
                );
            });
            let target = if locale == Locale::Vi {
                visual.simulate_keystrokes("ctrl-up");
                draw(visual);
                "has_attachment"
            } else {
                "ready_for_review"
            };
            assert!(visual.debug_bounds(selector).unwrap().contains(&held));
            visual.simulate_event(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: held,
                modifiers: Default::default(),
                click_count: 1,
            });
            draw(visual);
            studio.read_with(visual, |s, _| {
                let preview = s
                    .smart_layout_preview
                    .as_ref()
                    .expect("PREVIEW_RETIRED_PRESS_TRANSFERRED_SELECTION");
                assert_eq!(preview.selected.as_ref().map(Id::as_str), Some(target));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .map(Id::as_str),
                    Some("has_attachment")
                );
            });
            let fresh = visual.debug_bounds(selector).unwrap().center();
            visual.simulate_click(fresh, Default::default());
            for _ in 0..4 {
                visual.update(|w, c| w.simulate_next_frame(c));
                draw(visual);
            }
            studio.update_in(visual, |s, w, _| {
                let d = s.document.editable().unwrap();
                assert!(s.smart_layout_preview.is_none());
                assert_eq!(d.selected.as_ref().map(Id::as_str), Some(target));
                let cards = s.canvas_controls.borrow();
                let card = &cards[&format!("node-{target}")];
                assert!(card.focus.is_focused(w) && card.focus.is_rendered(w));
                assert_eq!(d.portable_test_wire().unwrap(), snapshot.0);
                assert_eq!(d.editor().history_state(), snapshot.1);
                assert!(s.camera == snapshot.2);
            });
        }
    }

    #[gpui::test]
    fn smart_layout_reveals_the_inspected_step_in_designer_only_on_explicit_handoff(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        for (locale, bounds) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(bounds);
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("has_attachment").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let before = studio.read_with(visual, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                    s.camera,
                )
            });
            for handoff in [false, true] {
                let trigger = visual
                    .debug_bounds("smart-layout-preview")
                    .unwrap()
                    .center();
                visual.simulate_click(trigger, Default::default());
                draw(visual);
                let branch = visual
                    .debug_bounds("smart-layout-preview-follow-missing_attachment")
                    .unwrap()
                    .center();
                visual.simulate_click(branch, Default::default());
                draw(visual);
                studio.read_with(visual, |s, _| {
                    assert_eq!(
                        s.smart_layout_preview
                            .as_ref()
                            .unwrap()
                            .selected
                            .as_ref()
                            .map(Id::as_str),
                        Some("missing_attachment")
                    );
                    assert_eq!(
                        s.document
                            .editable()
                            .unwrap()
                            .selected
                            .as_ref()
                            .map(Id::as_str),
                        Some("has_attachment")
                    );
                });
                if handoff {
                    let control = visual
                        .debug_bounds("smart-layout-preview-designer")
                        .expect("PREVIEW_MISSING_DESIGNER_HANDOFF");
                    visual.simulate_click(control.center(), Default::default());
                } else {
                    visual.simulate_keystrokes("escape");
                }
                for _ in 0..4 {
                    visual.update(|w, c| w.simulate_next_frame(c));
                    draw(visual);
                }
                studio.update_in(visual, |s, w, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.smart_layout_preview.is_none() && draft.view == View::Flowchart);
                    if handoff {
                        assert_eq!(
                            draft.selected.as_ref().map(Id::as_str),
                            Some("missing_attachment")
                        );
                        let cards = s.canvas_controls.borrow();
                        let card = &cards["node-missing_attachment"];
                        assert!(card.focus.is_focused(w) && card.focus.is_rendered(w));
                    } else {
                        assert_eq!(
                            draft.selected.as_ref().map(Id::as_str),
                            Some("has_attachment")
                        );
                        assert!(s.smart_layout_trigger.is_focused(w));
                    }
                    assert_eq!(draft.portable_test_wire().unwrap(), before.0);
                    assert_eq!(draft.editor().history_state(), before.1);
                    assert!(s.camera == before.2);
                });
            }
        }
    }

    #[gpui::test]
    fn smart_layout_preview_follows_a_named_branch_without_editing(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        for (locale, bounds) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(bounds);
            visual.simulate_accessibility_activation();
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("has_attachment").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    s.camera,
                    s.scroll.offset(),
                )
            };
            let original = studio.read_with(visual, snapshot);
            let trigger = visual
                .debug_bounds("smart-layout-preview")
                .unwrap()
                .center();
            visual.simulate_click(trigger, Default::default());
            draw(visual);
            let else_route = "smart-layout-preview-follow-missing_attachment";
            let route = visual
                .debug_bounds(else_route)
                .expect("PREVIEW_NAMED_BRANCH_CANNOT_BE_FOLLOWED");
            assert!(route.size.width >= px(24.) && route.size.height >= px(24.));
            let then_route = "smart-layout-preview-follow-ready_for_review";
            assert!(visual.debug_bounds(then_route).is_some());
            let viewport = visual
                .debug_bounds("smart-layout-preview-viewport")
                .unwrap();
            assert!(route.bottom() <= viewport.top());
            assert!(viewport.size.height >= px(100.));
            let label = format!(
                "{}: {}",
                locale.label(Msg::Source("Follow branch", "Theo nhánh")),
                locale.label(Msg::ElseBranch)
            );
            visual.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                }));
            });
            if locale == Locale::En {
                visual.simulate_click(route.center(), Default::default());
            } else {
                visual.simulate_keystrokes("tab tab enter");
            }
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                assert_eq!(
                    preview.selected.as_ref().map(Id::as_str),
                    Some("missing_attachment"),
                    "follow Else directly rather than advancing in authored order to Then"
                );
                assert!(preview.focus.is_focused(w));
                assert!(preview.visible_selected_center(w).is_some());
            });
            assert!(visual.debug_bounds(else_route).is_none());
            assert!(visual.debug_bounds(then_route).is_none());
            visual.simulate_keystrokes("escape");
            draw(visual);
            studio.update_in(visual, |s, w, c| {
                assert!(s.smart_layout_preview.is_none());
                assert!(s.smart_layout_trigger.is_focused(w));
                let after = snapshot(s, c);
                assert_eq!(after.0, original.0);
                assert_eq!(after.1, original.1);
                assert_eq!(after.2, original.2);
                assert!(after.3 == original.3);
                assert_eq!(after.4, original.4);
            });
        }
    }

    #[gpui::test]
    fn smart_layout_preview_explains_connections_of_the_inspected_step(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        for (locale, bounds, branch, leaf) in [
            (
                Locale::En,
                size(px(1440.), px(900.)),
                "Incoming: 1 · Outgoing: 2",
                "Incoming: 1 · Outgoing: 1",
            ),
            (
                Locale::Vi,
                size(px(352.), px(320.)),
                "Đi vào: 1 · Đi ra: 2",
                "Đi vào: 1 · Đi ra: 1",
            ),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(bounds);
            visual.simulate_accessibility_activation();
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = None;
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    s.camera,
                    s.scroll.offset(),
                )
            };
            let original = studio.read_with(visual, snapshot);
            let click = |visual: &mut VisualTestContext, selector: &'static str| {
                let center = visual.debug_bounds(selector).unwrap().center();
                visual.simulate_click(center, Default::default());
                draw(visual);
            };
            click(visual, "smart-layout-preview");
            assert!(
                visual
                    .debug_bounds("smart-layout-preview-connections")
                    .is_none()
            );
            let assert_connections = |visual: &mut VisualTestContext, expected: &str, id: &str| {
                let legend = visual
                    .debug_bounds("smart-layout-preview-connections")
                    .expect("PREVIEW_SELECTED_CONNECTIONS_NOT_EXPLAINED");
                let viewport = visual
                    .debug_bounds("smart-layout-preview-viewport")
                    .unwrap();
                assert!(!legend.is_empty() && legend.bottom() <= viewport.top());
                assert!(viewport.size.height >= px(100.));
                studio.update_in(visual, |s, w, _| {
                    let preview = s.smart_layout_preview.as_ref().unwrap();
                    assert_eq!(preview.selected.as_ref().map(Id::as_str), Some(id));
                    let raw = w.debug_a11y_tree_json().expect("active accessibility tree");
                    let tree: serde_json::Value = serde_json::from_str(&raw).unwrap();
                    assert!(
                        tree["nodes"]
                            .as_object()
                            .unwrap()
                            .values()
                            .any(|node| node["aria"]["label"] == expected),
                        "mounted connection directions must be available without color"
                    );
                });
            };
            visual.simulate_keystrokes("ctrl-down");
            draw(visual);
            assert_connections(visual, branch, "has_attachment");

            click(visual, "smart-layout-preview-direction");
            assert_connections(visual, branch, "has_attachment");
            click(visual, "smart-layout-preview-fit");
            for _ in 0..3 {
                draw(visual);
                visual.update(|w, c| w.simulate_next_frame(c));
            }
            draw(visual);
            click(visual, "smart-layout-node-missing_attachment");
            assert_connections(visual, leaf, "missing_attachment");

            visual.simulate_keystrokes("escape");
            draw(visual);
            studio.update_in(visual, |s, w, c| {
                assert!(s.smart_layout_preview.is_none());
                assert!(s.smart_layout_trigger.is_focused(w));
                let after = snapshot(s, c);
                assert_eq!(after.0, original.0);
                assert_eq!(after.1, original.1);
                assert_eq!(after.2, original.2);
                assert!(after.3 == original.3);
                assert_eq!(after.4, original.4);
            });
        }
    }

    #[gpui::test]
    fn smart_layout_preview_navigates_authored_branches_without_editing(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        for (locale, bounds) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
            let source = wire["body"][0]["else"][0].clone();
            let branch = wire["body"][0]["else"].as_array_mut().unwrap();
            for i in 0..12 {
                let mut action = source.clone();
                action["id"] = serde_json::json!(format!("branch_preview_{i}"));
                branch.push(action);
            }
            let mut next = source;
            next["id"] = serde_json::json!("after_branch");
            wire["body"].as_array_mut().unwrap().push(next);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(bounds);
            visual.simulate_accessibility_activation();
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("has_attachment").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let original = studio.read_with(visual, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    s.camera,
                    s.scroll.offset(),
                )
            });
            let trigger = visual
                .debug_bounds("smart-layout-preview")
                .unwrap()
                .center();
            visual.simulate_click(trigger, Default::default());
            draw(visual);
            let assert_inspected = |visual: &mut VisualTestContext, id: &str| {
                draw(visual);
                studio.read_with(visual, |s, _| {
                    assert_eq!(
                        s.smart_layout_preview
                            .as_ref()
                            .unwrap()
                            .selected
                            .as_ref()
                            .map(Id::as_str),
                        Some(id),
                        "PREVIEW_AUTHORED_STEP_NOT_INSPECTED"
                    );
                    assert_eq!(s.document.editable().unwrap().selected, original.2);
                });
                let viewport = visual
                    .debug_bounds("smart-layout-preview-viewport")
                    .unwrap();
                let selector = match id {
                    "ready_for_review" => "smart-layout-node-ready_for_review",
                    "missing_attachment" => "smart-layout-node-missing_attachment",
                    "branch_preview_11" => "smart-layout-node-branch_preview_11",
                    "after_branch" => "smart-layout-node-after_branch",
                    _ => panic!("unexpected test step"),
                };
                let item = visual.debug_bounds(selector).unwrap();
                assert!(
                    viewport.contains(&item.center()),
                    "inspected step is visible"
                );
            };
            visual.simulate_keystrokes("ctrl-down");
            assert_inspected(visual, "ready_for_review");
            visual.simulate_keystrokes("ctrl-down");
            assert_inspected(visual, "missing_attachment");
            for _ in 0..13 {
                visual.simulate_keystrokes("ctrl-down");
                draw(visual);
            }
            assert_inspected(visual, "after_branch");
            visual.simulate_keystrokes("ctrl-down");
            assert_inspected(visual, "after_branch");
            visual.simulate_keystrokes("ctrl-up");
            assert_inspected(visual, "branch_preview_11");

            let fit = visual
                .debug_bounds("smart-layout-preview-fit")
                .unwrap()
                .center();
            visual.simulate_click(fit, Default::default());
            for _ in 0..3 {
                draw(visual);
                visual.update(|w, c| w.simulate_next_frame(c));
            }
            draw(visual);
            let then_item = visual
                .debug_bounds("smart-layout-node-ready_for_review")
                .unwrap()
                .center();
            visual.simulate_click(then_item, Default::default());
            assert_inspected(visual, "ready_for_review");

            visual.simulate_keystrokes("escape");
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                assert!(s.smart_layout_preview.is_none());
                assert!(s.smart_layout_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.portable_test_wire().unwrap(), original.0);
                assert_eq!(draft.editor().history_state(), original.1);
                assert_eq!(draft.selected, original.2);
                assert!(s.camera == original.3);
                assert_eq!(s.scroll.offset(), original.4);
            });
        }
    }

    #[gpui::test]
    fn smart_layout_preview_auto_evaluates_the_measured_aperture_after_reflow(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
        else {
            panic!("editable authored branch fixture");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(1024.), px(768.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            s.document = Document::Editable(Box::new(draft));
            s.locale = Locale::Vi;
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        let trigger = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(trigger, Default::default());
        let assert_measured = |visual: &mut VisualTestContext| {
            // Materialize the rendered scroll bounds before the lease-checked
            // deferred Auto projection reads the actual aperture.
            for _ in 0..4 {
                draw(visual);
                visual.update(|w, c| w.simulate_next_frame(c));
            }
            let aperture = visual
                .debug_bounds("smart-layout-preview-viewport")
                .unwrap();
            let expected = lensweft_flow_layout::Size {
                w: f64::from(f32::from(aperture.size.width)),
                h: f64::from(f32::from(aperture.size.height)),
            };
            studio.read_with(visual, |s, _| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                let (observed, recommendation) = preview.auto_view.as_ref().unwrap();
                assert_eq!(*observed, expected);
                assert_eq!(recommendation.evaluated_view(), expected);
                assert_eq!(recommendation.arrangement().density, preview.layout.density);
            });
            expected
        };
        let wide = assert_measured(visual);
        visual.simulate_resize(size(px(352.), px(320.)));
        let single = assert_measured(visual);
        assert!(single.w < wide.w / 2. && single.h < wide.h / 2.);

        let density = visual
            .debug_bounds("smart-layout-preview-density")
            .unwrap()
            .center();
        visual.simulate_click(density, Default::default());
        draw(visual);
        visual.simulate_resize(size(px(1440.), px(900.)));
        for _ in 0..4 {
            draw(visual);
            visual.update(|w, c| w.simulate_next_frame(c));
        }
        studio.read_with(visual, |s, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert_eq!(preview.density, Some(Density::Compact));
            assert_eq!(preview.layout.density, Density::Compact);
            assert!(preview.auto_view.is_none(), "locked density bypasses Auto");
        });
    }

    #[gpui::test]
    fn smart_layout_preview_vi_narrow_header_preserves_controls_and_geometry(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
        else {
            panic!("editable authored branch fixture");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(1024.), px(768.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            draft.selected = draft
                .document()
                .body()
                .first()
                .map(|node| node.id().clone());
            s.document = Document::Editable(Box::new(draft));
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        let before = studio.read_with(visual, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.selected.clone(),
                s.camera,
            )
        });
        let trigger = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(trigger, Default::default());
        draw(visual);
        let heading = visual.debug_bounds("smart-layout-preview-heading").unwrap();
        let controls = visual
            .debug_bounds("smart-layout-preview-controls")
            .unwrap();
        assert!(
            controls.left() >= heading.right(),
            "wide layout places metadata and controls side by side"
        );

        visual.simulate_resize(size(px(352.), px(320.)));
        draw(visual);
        let assert_compact = |visual: &mut VisualTestContext| {
            let header = visual.debug_bounds("smart-layout-preview-header").unwrap();
            let heading = visual.debug_bounds("smart-layout-preview-heading").unwrap();
            let arrangement = visual
                .debug_bounds("smart-layout-preview-arrangement")
                .unwrap();
            let controls = visual
                .debug_bounds("smart-layout-preview-controls")
                .unwrap();
            let viewport = visual
                .debug_bounds("smart-layout-preview-viewport")
                .unwrap();
            assert!(heading.size.width >= px(290.) && !arrangement.is_empty());
            assert!(arrangement.bottom() <= controls.top());
            assert!(viewport.top() >= header.bottom() && viewport.size.height >= px(100.));
            for id in [
                "smart-layout-preview-direction",
                "smart-layout-preview-density",
                "smart-layout-preview-fit",
                "smart-layout-preview-reveal",
                "smart-layout-preview-back",
            ] {
                let bounds = visual.debug_bounds(id).unwrap();
                assert!(
                    bounds.size.width >= px(24.) && bounds.size.height >= px(24.),
                    "{id} retains its target"
                );
                assert!(bounds.left() >= controls.left() && bounds.right() <= controls.right());
                assert!(bounds.top() >= controls.top() && bounds.bottom() <= controls.bottom());
            }
        };
        assert_compact(visual);

        let density = visual
            .debug_bounds("smart-layout-preview-density")
            .unwrap()
            .center();
        visual.simulate_click(density, Default::default());
        draw(visual);
        assert_compact(visual);
        studio.update_in(visual, |s, w, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert_eq!(preview.density, Some(Density::Compact));
            assert!(preview.visible_selected_center(w).is_some());
        });
        let back = visual
            .debug_bounds("smart-layout-preview-back")
            .unwrap()
            .center();
        visual.simulate_click(back, Default::default());
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.is_none());
            assert!(s.smart_layout_trigger.is_focused(w));
            let d = s.document.editable().unwrap();
            assert_eq!(d.portable_test_wire().unwrap(), before.0);
            assert_eq!(d.editor().history_state(), before.1);
            assert_eq!(d.selected, before.2);
            assert!(s.camera == before.3);
        });
    }

    #[gpui::test]
    fn smart_layout_preview_density_and_fit_preserve_the_draft_and_selection(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        for compact in [false, true] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
            let example = wire["body"][0]["else"][0].clone();
            wire["body"][0]["else"] = serde_json::Value::Array(
                (0..32)
                    .map(|i| {
                        let mut step = example.clone();
                        step["id"] = serde_json::json!(format!("preview_density_{i}"));
                        step
                    })
                    .collect(),
            );
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("editable authored branch fixture");
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1440.), px(900.))
            });
            visual.simulate_accessibility_activation();
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("preview_density_2").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = if compact { Locale::Vi } else { Locale::En };
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            let original = studio.read_with(visual, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                    s.scroll.offset(),
                    draft.selected.clone(),
                )
            });
            let trigger = visual
                .debug_bounds("smart-layout-preview")
                .unwrap()
                .center();
            visual.simulate_click(trigger, Default::default());
            draw(visual);
            let reveal = visual
                .debug_bounds("smart-layout-preview-reveal")
                .unwrap()
                .center();
            visual.simulate_click(reveal, Default::default());
            draw(visual);
            let auto = studio.update_in(visual, |s, w, c| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                assert!(preview.visible_selected_center(w).is_some());
                w.focus(&preview.density_focus, c);
                preview.layout.clone()
            });
            let mut heights = Vec::new();
            for choice in [
                Some(Density::Compact),
                Some(Density::Normal),
                Some(Density::Spacious),
                None,
            ] {
                if compact {
                    visual.simulate_keystrokes("space");
                } else {
                    let density = visual
                        .debug_bounds("smart-layout-preview-density")
                        .unwrap()
                        .center();
                    visual.simulate_click(density, Default::default());
                }
                draw(visual);
                studio.update_in(visual, |s, w, _| {
                    let preview = s.smart_layout_preview.as_ref().unwrap();
                    assert_eq!(preview.density, choice);
                    assert!(preview.visible_selected_center(w).is_some());
                    assert_eq!(preview.selected, original.3);
                    if let Some(choice) = choice {
                        assert_eq!(preview.layout.density, choice);
                        heights.push(preview.layout.size.h);
                    } else {
                        assert_eq!(preview.layout, auto);
                    }
                });
            }
            assert!(heights.windows(2).all(|pair| pair[0] < pair[1]));
            let fit = visual
                .debug_bounds("smart-layout-preview-fit")
                .unwrap()
                .center();
            visual.simulate_click(fit, Default::default());
            draw(visual);
            studio.update_in(visual, |s, w, c| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                assert!(preview.fit);
                assert!(preview.scale(w) < MIN_SCALE);
                assert!(preview.scroll.max_offset().y <= px(1.));
                assert_eq!(preview.layout, auto);
                w.focus(&preview.fit_focus, c);
            });
            visual.simulate_keystrokes("enter");
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                assert!(!preview.fit);
                assert!(preview.scale(w) >= MIN_SCALE);
                assert!(preview.scroll.max_offset().y > px(1.));
                assert!(preview.visible_selected_center(w).is_some());
            });
            visual.simulate_keystrokes("escape");
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                assert!(s.smart_layout_preview.is_none());
                assert!(s.smart_layout_trigger.is_focused(w));
                assert!(s.camera == camera::Camera::Manual(1.25));
                assert_eq!(s.scroll.offset(), original.2);
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.portable_test_wire().unwrap(), original.0);
                assert_eq!(draft.editor().history_state(), original.1);
                assert_eq!(draft.selected, original.3);
            });
        }
    }

    #[gpui::test]
    fn smart_layout_preview_opens_reveals_and_returns_through_keyboard_focus(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let example = wire["body"][0]["else"][0].clone();
        wire["body"][0]["else"] = serde_json::Value::Array(
            (0..24)
                .map(|i| {
                    let mut step = example.clone();
                    step["id"] = serde_json::json!(format!("preview_keyboard_{i}"));
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable authored branch fixture");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(640.), px(430.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            draft.selected = Some(Id::new("preview_keyboard_2").unwrap());
            s.document = Document::Editable(Box::new(draft));
            s.locale = Locale::Vi;
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        studio.update_in(visual, |s, w, c| {
            assert!(s.smart_layout_trigger.is_rendered(w));
            w.focus(&s.steps_focus, c);
        });
        // The rest of the bar and the panel strip precede the trigger.
        for _ in 0..12 {
            visual.simulate_keystrokes("tab");
            draw(visual);
            if studio.update_in(visual, |s, w, _| s.smart_layout_trigger.is_focused(w)) {
                break;
            }
        }
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_trigger.is_focused(w))
        });
        let before = studio.read_with(visual, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                s.scroll.offset(),
            )
        });
        visual.simulate_keystrokes("enter");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.as_ref().unwrap().focus.is_focused(w));
        });
        visual.simulate_keystrokes("end shift-tab");
        draw(visual);
        let end = studio.update_in(visual, |s, w, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert!(preview.reveal_focus.is_focused(w));
            preview.scroll.offset()
        });
        visual.simulate_keystrokes("space");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert!(preview.reveal_focus.is_focused(w));
            assert!(preview.scroll.offset().y > end.y);
            assert!(preview.visible_selected_center(w).is_some());
        });
        visual.simulate_keystrokes("delete ctrl-z tab");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.as_ref().unwrap().focus.is_focused(w));
        });
        visual.simulate_keystrokes("enter");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.is_none());
            assert!(s.smart_layout_trigger.is_focused(w));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.portable_test_wire().unwrap(), before.0);
            assert_eq!(draft.editor().history_state(), before.1);
            assert_eq!(s.scroll.offset(), before.2);
        });
    }

    #[gpui::test]
    fn smart_layout_preview_direction_roundtrip_keeps_the_editing_graph(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let wire = include_bytes!("../samples/route-request.lwflow");
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("editable authored branch fixture");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(640.), px(430.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            draft.selected = draft
                .document()
                .body()
                .first()
                .map(|node| node.id().clone());
            s.document = Document::Editable(Box::new(draft));
            s.locale = Locale::Vi;
            s.camera = camera::Camera::Manual(1.25);
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        let original = studio.read_with(visual, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                draft.editor().orientation(),
                draft.selected.clone(),
                s.scroll.offset(),
            )
        });
        let trigger = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(trigger, Default::default());
        draw(visual);
        let reveal = visual
            .debug_bounds("smart-layout-preview-reveal")
            .unwrap()
            .center();
        visual.simulate_click(reveal, Default::default());
        draw(visual);
        let (first, was_visible) = studio.update_in(visual, |s, w, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            (
                preview.layout.clone(),
                preview.visible_selected_center(w).is_some(),
            )
        });
        assert!(was_visible);
        let rotate = visual
            .debug_bounds("smart-layout-preview-direction")
            .unwrap()
            .center();
        visual.simulate_click(rotate, Default::default());
        draw(visual);
        studio.update_in(visual, |s, w, c| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert_ne!(preview.layout.direction, first.direction);
            assert!(preview.visible_selected_center(w).is_some());
            assert_eq!(preview.selected, original.3);
            w.focus(&preview.direction_focus, c);
        });
        visual.simulate_keystrokes("enter");
        draw(visual);
        studio.read_with(visual, |s, _| {
            let preview = s.smart_layout_preview.as_ref().unwrap();
            assert_eq!(preview.layout, first, "exact direction roundtrip");
            assert_eq!(
                s.document.editable().unwrap().editor().orientation(),
                original.2
            );
        });
        visual.simulate_keystrokes("escape");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.is_none());
            assert!(s.smart_layout_trigger.is_focused(w));
            assert_eq!(s.scroll.offset(), original.4);
            assert!(s.camera == camera::Camera::Manual(1.25));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.portable_test_wire().unwrap(), original.0);
            assert_eq!(draft.editor().history_state(), original.1);
            assert_eq!(draft.editor().orientation(), original.2);
            assert_eq!(draft.selected, original.3);
        });
    }

    #[gpui::test]
    fn unavailable_smart_layout_preview_never_mounts_the_live_focus_stop(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        wire["body"] = serde_json::json!([]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable empty workflow");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(640.), px(430.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            s.document = Document::Editable(Box::new(draft));
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        let disabled = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(disabled, Default::default());
        for _ in 0..4 {
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                assert!(!s.smart_layout_trigger.is_rendered(w));
                assert!(!s.smart_layout_trigger.is_focused(w));
                assert!(s.smart_layout_preview.is_none());
            });
            visual.simulate_keystrokes("tab");
        }
        assert!(visual.debug_bounds("smart-layout-preview-view").is_none());
    }

    #[gpui::test]
    fn smart_layout_preview_keyboard_and_reveal_only_scroll_the_preview(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let example = wire["body"][0]["else"][0].clone();
        wire["body"][0]["else"] = serde_json::Value::Array(
            (0..32)
                .map(|i| {
                    let mut step = example.clone();
                    step["id"] = serde_json::json!(format!("smart_preview_scroll_{i}"));
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable source fixture");
        };
        let (studio, visual) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        visual.simulate_resize(size(px(640.), px(430.)));
        visual.simulate_accessibility_activation();
        studio.update_in(visual, |s, w, c| {
            w.activate_window();
            let mut draft = Draft::new(workflow);
            draft.view = View::Flowchart;
            draft.selected = Some(Id::new("smart_preview_scroll_2").unwrap());
            s.document = Document::Editable(Box::new(draft));
            s.locale = Locale::Vi;
            s.camera = camera::Camera::Manual(1.25);
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(visual);
        let pose = studio.read_with(visual, |s, _| s.scroll.offset());
        let trigger = visual
            .debug_bounds("smart-layout-preview")
            .unwrap()
            .center();
        visual.simulate_click(trigger, Default::default());

        draw(visual);
        assert!(
            visual
                .debug_bounds("smart-layout-preview-arrangement")
                .is_some()
        );
        let offset = |visual: &mut VisualTestContext| {
            studio.read_with(visual, |s, _| {
                assert_eq!(s.scroll.offset(), pose);
                assert!(s.camera == camera::Camera::Manual(1.25));
                s.smart_layout_preview.as_ref().unwrap().scroll.offset()
            })
        };
        let top = offset(visual);
        visual.simulate_keystrokes("pagedown");
        draw(visual);
        let page = offset(visual);
        assert!(page.y < top.y);
        visual.simulate_keystrokes("end");
        draw(visual);
        let end = offset(visual);
        assert!(end.y < page.y);
        let reveal = visual
            .debug_bounds("smart-layout-preview-reveal")
            .unwrap()
            .center();
        visual.simulate_click(reveal, Default::default());
        draw(visual);
        assert!(offset(visual).y > end.y);
        let viewport = visual
            .debug_bounds("smart-layout-preview-viewport")
            .unwrap();
        let selected = visual
            .debug_bounds("smart-layout-node-smart_preview_scroll_2")
            .unwrap();
        assert!(
            viewport.contains(&selected.center()),
            "reveal uses the painted preview geometry"
        );
        visual.simulate_keystrokes("home");
        draw(visual);
        assert_eq!(offset(visual).y, top.y);
        visual.simulate_keystrokes("escape");
        draw(visual);
        studio.update_in(visual, |s, w, _| {
            assert!(s.smart_layout_preview.is_none());
            assert_eq!(s.scroll.offset(), pose);
            assert!(s.smart_layout_trigger.is_focused(w));
            assert!(s.camera == camera::Camera::Manual(1.25));
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "smart_preview_scroll_2",
            );
        });
    }

    #[gpui::test]
    fn smart_layout_preview_projects_live_flow_and_returns_without_editing(
        cx: &mut TestAppContext,
    ) {
        cx.update(bind_keys);
        for compact in [false, true] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
            let branch_action = wire["body"][0]["else"][0].clone();
            wire["body"][0]["else"] = serde_json::Value::Array(
                (0..12)
                    .map(|i| {
                        let mut action = branch_action.clone();
                        action["id"] = serde_json::json!(format!("smart_layout_witness_{i}"));
                        action
                    })
                    .collect(),
            );
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("editable source fixture")
            };
            let (studio, visual) =
                cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            visual.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1440.), px(900.))
            });
            visual.simulate_accessibility_activation();
            studio.update_in(visual, |s, w, c| {
                w.activate_window();
                let mut draft = Draft::new(workflow);
                draft.view = View::Flowchart;
                draft.selected = Some(Id::new("smart_layout_witness_2").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = if compact { Locale::Vi } else { Locale::En };
                s.apply_theme(compact, c);
                s.camera = camera::Camera::Manual(1.25);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(visual);
            studio.update_in(visual, |s, w, _| {
                let y = s.scroll.max_offset().y;
                assert!(y > px(20.), "workflow exceeds the original viewport");
                s.scroll.set_offset(point(px(0.), px(-20.)));
                w.refresh();
            });
            draw(visual);
            let original = studio.read_with(visual, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    s.scroll.offset(),
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            let trigger = visual.debug_bounds("smart-layout-preview").unwrap();
            visual.simulate_click(trigger.center(), Default::default());
            draw(visual);
            assert!(visual.debug_bounds("smart-layout-preview-view").is_some());
            assert!(
                visual
                    .debug_bounds("smart-layout-node-smart_layout_witness_2")
                    .is_some()
            );
            assert!(visual.debug_bounds("designer-camera-strip").is_none());
            studio.read_with(visual, |s, _| {
                let preview = s.smart_layout_preview.as_ref().unwrap();
                assert!(
                    preview
                        .layout
                        .edges
                        .iter()
                        .any(|edge| edge.points.len() > 2)
                );
                assert_eq!(preview.selected, original.3);
                assert_eq!(s.document.editable().unwrap().selected, original.3);
            });
            visual.simulate_keystrokes("delete ctrl-z");
            draw(visual);
            assert!(visual.debug_bounds("smart-layout-preview-view").is_some());
            if compact {
                let back = visual
                    .debug_bounds("smart-layout-preview-back")
                    .unwrap()
                    .center();
                visual.simulate_click(back, Default::default());
            } else {
                visual.simulate_keystrokes("escape");
            }
            draw(visual);
            assert!(visual.debug_bounds("smart-layout-preview-view").is_none());
            assert!(visual.debug_bounds("designer-camera-strip").is_some());
            studio.update_in(visual, |s, w, _| {
                assert!(s.smart_layout_trigger.is_focused(w));
                let d = s.document.editable().unwrap();
                assert!(s.camera == camera::Camera::Manual(1.25));
                assert_eq!(s.scroll.offset(), original.0);
                assert_eq!(d.portable_test_wire().unwrap(), original.1);
                assert_eq!(d.editor().history_state(), original.2);
                assert_eq!(d.selected, original.3);
            });
        }
    }
}
