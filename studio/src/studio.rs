use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui::{
    AnyElement, App, Bounds, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    KeyBinding, MouseButton, PathBuilder, Pixels, Point, Role, ScrollHandle, SharedString,
    Stateful, Toggled, Window, WindowAppearance, actions, anchored, canvas, deferred, div, fill,
    point, prelude::*, px, rgb, size,
};
use lensweft_editor::{Action, Branch, Node, Orientation};

use crate::{
    graph::{Graph, Kind},
    input::TextInput,
    model::{
        DOCUMENT_NAME, Draft, LOG_ID, LOG_NAME, MESSAGE_LABEL, Sequence, Target, View, node_detail,
        node_title,
    },
    style::{Icon, PRIMARY, Theme, WHITE},
};

actions!(
    studio,
    [
        Tab,
        BackTab,
        InsertAfter,
        Submit,
        Dismiss,
        Undo,
        Vertical,
        Horizontal,
        Steps
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some("Studio");
    cx.bind_keys([
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("shift-tab", BackTab, context),
        KeyBinding::new("a", InsertAfter, Some("Studio && !MessageInput")),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("enter", Submit, Some("MessageInput")),
        KeyBinding::new("ctrl-z", Undo, context),
        KeyBinding::new("alt-1", Vertical, context),
        KeyBinding::new("alt-2", Horizontal, context),
        KeyBinding::new("alt-3", Steps, context),
    ]);
}

pub struct Studio {
    draft: Draft,
    focus: FocusHandle,
    picker: Option<Picker>,
    scroll: ScrollHandle,
    canvas_controls: RefCell<HashMap<String, CanvasControl>>,
    dark: bool,
    left_panel: bool,
    right_panel: bool,
    outline: bool,
    compact_panel: Option<Panel>,
    status: SharedString,
    error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Actions,
    Properties,
}

struct Picker {
    target: Target,
    anchor: Point<Pixels>,
    restore_focus: Option<FocusHandle>,
    input: Entity<TextInput>,
    cancel: FocusHandle,
    submit: FocusHandle,
    error: Option<&'static str>,
}

#[derive(Clone)]
struct CanvasControl {
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drawn: bool,
}

struct DragLog {
    revision: u64,
}

struct DragPreview(Theme);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.0;
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(36.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .text_size(px(13.))
            .child(Icon::Log.glyph(theme.accent))
            .child(LOG_NAME)
    }
}

impl Studio {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |_, window, cx| {
            if !window.is_window_active() {
                cx.stop_active_drag(window);
            }
        })
        .detach();
        Self {
            draft: Draft::sample(),
            focus,
            picker: None,
            scroll: ScrollHandle::new(),
            canvas_controls: RefCell::default(),
            dark: matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            left_panel: true,
            right_panel: true,
            outline: false,
            compact_panel: None,
            status: "Select a + to add an action".into(),
            error: false,
        }
    }

    fn theme(&self) -> Theme {
        if self.dark { Theme::DARK } else { Theme::LIGHT }
    }

    fn set_status(&mut self, status: impl Into<SharedString>, error: bool) {
        self.status = status.into();
        self.error = error;
    }

    fn toggle_panel(&mut self, panel: Panel, window: &Window, cx: &mut Context<Self>) {
        if Self::compact(window) {
            self.compact_panel = (self.compact_panel != Some(panel)).then_some(panel);
        } else {
            match panel {
                Panel::Actions => self.left_panel = !self.left_panel,
                Panel::Properties => self.right_panel = !self.right_panel,
            }
        }
        cx.notify();
    }

    fn compact(window: &Window) -> bool {
        window.viewport_size().width < px(1050.)
    }

    fn show_panel(&self, panel: Panel, window: &Window) -> bool {
        if Self::compact(window) {
            self.compact_panel == Some(panel)
        } else {
            match panel {
                Panel::Actions => self.left_panel,
                Panel::Properties => self.right_panel,
            }
        }
    }

    fn open_picker(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        restore_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        let theme = self.theme();
        let input = cx.new(|cx| TextInput::new(theme, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.picker = Some(Picker {
            target,
            anchor: position + point(px(10.), px(8.)),
            restore_focus,
            input,
            cancel: cx.focus_handle().tab_stop(true),
            submit: cx.focus_handle().tab_stop(true),
            error: None,
        });
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.take() {
            window.focus(picker.restore_focus.as_ref().unwrap_or(&self.focus), cx);
            cx.notify();
        }
    }

    fn insert_after(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.draft.target_after_selection();
        let focused = window.focused(cx);
        let position = self
            .canvas_controls
            .borrow()
            .get(&target.key())
            .map(|control| control.bounds.get().bottom_left())
            .filter(|position| self.scroll.bounds().contains(position))
            .unwrap_or_else(|| self.scroll.bounds().center());
        self.open_picker(target, position, focused, window, cx);
    }

    fn drop_log(
        &mut self,
        drag: &DragLog,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() {
            return;
        }
        match self.draft.drop_target(target, drag.revision) {
            Ok(target) => self.open_picker(
                target,
                window.mouse_position(),
                window.focused(cx),
                window,
                cx,
            ),
            Err(message) => {
                self.set_status(message, true);
                cx.notify();
            }
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let input = picker.input.read(cx);
        if input.is_composing() {
            return;
        }
        match self.draft.insert(&picker.target, input.value()) {
            Ok(()) => {
                self.set_status("Added Log message · Ctrl+Z to undo", false);
                self.close_picker(window, cx);
            }
            Err(message) => {
                picker.error = Some(message);
                window.focus(&picker.input.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.picker.is_some() || !self.draft.editor.can_undo() {
            return;
        }
        match self.draft.undo() {
            Ok(()) => self.set_status("Undid the last insertion", false),
            Err(message) => self.set_status(message, true),
        }
        cx.notify();
    }

    fn set_view(
        &mut self,
        view: View,
        orientation: Orientation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        if self.draft.view != view
            || (view == View::Flowchart && self.draft.editor.orientation() != orientation)
        {
            cx.stop_active_drag(window);
            self.scroll.set_offset(Point::default());
        }
        match view {
            View::Flowchart => self.draft.orient(orientation),
            View::Steps => self.draft.select_view(View::Steps),
        }
        cx.notify();
    }

    fn focus_step(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &self.picker {
            let controls = [
                picker.input.focus_handle(cx),
                picker.cancel.clone(),
                picker.submit.clone(),
            ];
            let index = controls
                .iter()
                .position(|handle| handle.is_focused(window))
                .unwrap_or(0);
            let next = if backward {
                (index + 2) % 3
            } else {
                (index + 1) % 3
            };
            window.focus(&controls[next], cx);
            return;
        }
        if backward {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        let controls = self.canvas_controls.borrow();
        let Some(target) = controls
            .values()
            .find(|control| control.focus.is_focused(window))
        else {
            return;
        };
        self.reveal(target.bounds.get(), window);
    }

    fn reveal(&self, target: Bounds<Pixels>, window: &mut Window) {
        let viewport = self.scroll.bounds();
        let padding = px(8.);
        let dx = (viewport.left() + padding - target.left()).max(px(0.))
            - (target.right() - viewport.right() + padding).max(px(0.));
        let dy = (viewport.top() + padding - target.top()).max(px(0.))
            - (target.bottom() - viewport.bottom() + padding).max(px(0.));
        if dx != px(0.) || dy != px(0.) {
            self.scroll.set_offset(self.scroll.offset() + point(dx, dy));
            window.refresh();
        }
    }

    fn canvas_control(
        &self,
        key: String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, CanvasControl) {
        let mut controls = self.canvas_controls.borrow_mut();
        let control = controls
            .entry(key.clone())
            .or_insert_with(|| CanvasControl {
                focus: cx.focus_handle().tab_stop(true),
                bounds: Rc::default(),
                drawn: true,
            });
        control.drawn = true;
        let control = control.clone();
        let bounds = control.bounds.clone();
        let element = button(theme, key)
            .track_focus(&control.focus)
            .relative()
            .child(
                canvas(move |current, _, _| bounds.set(current), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            );
        (element, control)
    }

    fn top_bar(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let (icon, label) = if self.dark {
            (Icon::Sun, "Light theme")
        } else {
            (Icon::Moon, "Dark theme")
        };
        div()
            .flex()
            .items_center()
            .h(px(40.))
            .flex_none()
            .px_3()
            .gap_3()
            .bg(rgb(theme.titlebar))
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(Icon::Mark.glyph(PRIMARY).size(px(24.)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child("Lensweft"),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.muted))
                    .child("Studio"),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.muted))
                    .child("Development build"),
            )
            .child(
                button(theme, "theme")
                    .aria_label(label)
                    .w(px(32.))
                    .justify_center()
                    .child(icon.glyph(theme.muted))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dark = !this.dark;
                        cx.notify();
                    })),
            )
    }

    fn toolbar(&self, theme: Theme, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let can_undo = self.draft.editor.can_undo();
        let left = self.show_panel(Panel::Actions, window);
        let right = self.show_panel(Panel::Properties, window);
        let mode = |id, label, icon: Icon, view, orientation, selected| {
            button(theme, id)
                .aria_label(label)
                .aria_toggled(toggled(selected))
                .px_2()
                .when(selected, |element| {
                    element
                        .bg(rgb(theme.selection))
                        .text_color(rgb(theme.accent))
                })
                .child(icon.glyph(if selected { theme.accent } else { theme.muted }))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_view(view, orientation, window, cx)
                }))
        };
        let flow = self.draft.view == View::Flowchart;
        let vertical = self.draft.editor.orientation() == Orientation::Vertical;
        div()
            .flex()
            .items_center()
            .h(px(44.))
            .flex_none()
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .child(if can_undo {
                button(theme, "undo")
                    .aria_label("Undo insertion, Control Z")
                    .px_2()
                    .child(Icon::Undo.glyph(theme.ink))
                    .child("Undo")
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .text_color(rgb(theme.muted))
                    .child(Icon::Undo.glyph(theme.muted))
                    .child("Undo")
                    .into_any_element()
            })
            .child(div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border)))
            .child(
                button(theme, "library")
                    .aria_label("Actions and outline")
                    .aria_toggled(toggled(left))
                    .px_2()
                    .when(left, |element| {
                        element
                            .bg(rgb(theme.selection))
                            .text_color(rgb(theme.accent))
                    })
                    .child(Icon::Actions.glyph(if left { theme.accent } else { theme.muted }))
                    .child("Actions")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_panel(Panel::Actions, window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(mode(
                "vertical",
                "Vertical",
                Icon::Down,
                View::Flowchart,
                Orientation::Vertical,
                flow && vertical,
            ))
            .child(mode(
                "horizontal",
                "Horizontal",
                Icon::Right,
                View::Flowchart,
                Orientation::Horizontal,
                flow && !vertical,
            ))
            .child(mode(
                "steps",
                "Steps",
                Icon::Steps,
                View::Steps,
                Orientation::Vertical,
                !flow,
            ))
            .child(div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border)))
            .child(
                button(theme, "properties")
                    .aria_label("Properties")
                    .aria_toggled(toggled(right))
                    .px_2()
                    .when(right, |element| {
                        element
                            .bg(rgb(theme.selection))
                            .text_color(rgb(theme.accent))
                    })
                    .child(Icon::Properties.glyph(if right { theme.accent } else { theme.muted }))
                    .child("Properties")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_panel(Panel::Properties, window, cx)
                    })),
            )
    }

    fn panel_header(
        &self,
        label: &'static str,
        panel: Panel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .h(px(38.))
            .px_3()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(div().flex_1())
            .child(
                button(theme, (label, 0_u32))
                    .aria_label(format!("Close {label}"))
                    .w(px(28.))
                    .justify_center()
                    .child(Icon::Close.glyph(theme.muted))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.toggle_panel(panel, window, cx)
                        }),
                    ),
            )
    }

    fn actions_panel(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let revision = self.draft.document().revision();
        let tab = |label, outline| {
            let active = self.outline == outline;
            button(theme, (label, 1_u32))
                .aria_label(label)
                .aria_toggled(toggled(active))
                .px_2()
                .when(active, |element| {
                    element
                        .bg(rgb(theme.selection))
                        .text_color(rgb(theme.accent))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.outline = outline;
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_col()
            .w(px(222.))
            .flex_none()
            .h_full()
            .bg(rgb(theme.panel))
            .border_r_1()
            .border_color(rgb(theme.border))
            .child(self.panel_header("Action library", Panel::Actions, theme, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_2()
                    .child(tab("Actions", false))
                    .child(tab("Outline", true)),
            )
            .child(
                div()
                    .id("library-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .when(self.outline, |body| {
                        body.children(self.outline_rows(
                            Sequence::root(self.draft.document()),
                            0,
                            theme,
                            cx,
                        ))
                    })
                    .when(!self.outline, |body| {
                        body.child(
                            div()
                                .py_2()
                                .text_size(px(12.))
                                .text_color(rgb(theme.muted))
                                .child("System"),
                        )
                        .child(
                            button(theme, "log-library")
                                .aria_label("Log message, add after selection")
                                .w_full()
                                .px_2()
                                .child(Icon::Log.glyph(theme.accent))
                                .child(LOG_NAME)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.insert_after(window, cx)
                                    }),
                                )
                                .on_drag(DragLog { revision }, move |_, _, _, cx| {
                                    cx.new(|_| DragPreview(theme))
                                }),
                        )
                        .child(
                            div()
                                .mt_3()
                                .pt_3()
                                .border_t_1()
                                .border_color(rgb(theme.border))
                                .text_size(px(12.))
                                .text_color(rgb(theme.muted))
                                .child("Adds a message to the workflow log."),
                        )
                    }),
            )
            .when(!self.outline, |panel| {
                panel.child(
                    div()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .text_size(px(12.))
                        .text_color(rgb(theme.muted))
                        .child("Drag to a + or press A to insert after the selection."),
                )
            })
    }

    fn outline_rows(
        &self,
        sequence: Sequence<'_>,
        depth: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for node in sequence.nodes {
            let id = node.id().clone();
            let selected = self.draft.selected.as_ref() == Some(node.id());
            rows.push(
                button(theme, format!("outline-{}", id.as_str()))
                    .w_full()
                    .pl(px(8. + 12. * depth as f32))
                    .aria_label(node_title(node))
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.bg(rgb(theme.selection)).text_color(rgb(theme.accent))
                    })
                    .child(node_icon(node).glyph(if selected { theme.accent } else { theme.muted }))
                    .child(div().truncate().child(node_title(node)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.selected = Some(id.clone());
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if let Node::If {
                id,
                then_body,
                else_body,
                ..
            } = node
            {
                for (branch, nodes) in [(Branch::Then, then_body), (Branch::Else, else_body)] {
                    let sequence = sequence.branch(id, branch, nodes);
                    rows.push(
                        div()
                            .pl(px(14. + 12. * depth as f32))
                            .py_1()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child(sequence.name())
                            .into_any_element(),
                    );
                    rows.extend(self.outline_rows(sequence, depth + 1, theme, cx));
                }
            }
        }
        rows
    }

    fn properties_panel(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let content = if let Some(node) = self.draft.selected_node() {
            let (label, kind, action_id) = match node {
                Node::Action { action, .. } => (MESSAGE_LABEL, "Text", Some(action.id())),
                Node::If { .. } => ("Condition", "Boolean", None),
            };
            let value = match node {
                Node::Action {
                    action: Action::Log { message },
                    ..
                } => message.as_str(),
                Node::If {
                    condition: true, ..
                } => "True",
                Node::If { .. } => "False",
            };
            div()
                .flex()
                .flex_col()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(node_icon(node).glyph(theme.accent))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(16.))
                                        .child(node_title(node)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(theme.muted))
                                        .child(action_id.unwrap_or("If / Else")),
                                ),
                        ),
                )
                .child(
                    div()
                        .pt_3()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .mb_3()
                                .child("Inputs"),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .mb_2()
                                .text_size(px(12.))
                                .text_color(rgb(theme.muted))
                                .child(label)
                                .child(kind),
                        )
                        .child(
                            div()
                                .min_h(px(34.))
                                .px_2()
                                .py_2()
                                .rounded(px(4.))
                                .bg(rgb(theme.canvas))
                                .border_1()
                                .border_color(rgb(theme.border))
                                .child(value.to_owned()),
                        ),
                )
        } else {
            div()
                .p_4()
                .text_color(rgb(theme.muted))
                .child("Select a step to inspect its inputs.")
        };
        div()
            .flex()
            .flex_col()
            .w(px(256.))
            .flex_none()
            .h_full()
            .bg(rgb(theme.workspace))
            .border_l_1()
            .border_color(rgb(theme.border))
            .child(self.panel_header("Properties", Panel::Properties, theme, cx))
            .child(
                div()
                    .id("properties-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }

    fn slot(
        &self,
        target: Target,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (element, control) = self.canvas_control(target.key(), theme, cx);
        let description = target.description();
        let click_target = target.clone();
        let drop_target = target;
        element
            .aria_label(format!("Add action. {description}"))
            .h(px(32.))
            .when(compact, |slot| {
                slot.w(px(32.)).justify_center().child(
                    div()
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(theme.panel))
                        .border_1()
                        .border_color(rgb(theme.edge))
                        .child(Icon::Plus.glyph(theme.accent).size(px(12.))),
                )
            })
            .when(!compact, |slot| {
                slot.px_2()
                    .text_size(px(12.))
                    .text_color(rgb(theme.muted))
                    .child(Icon::Plus.glyph(theme.accent).size(px(14.)))
                    .child("Insert")
            })
            .drag_over::<DragLog>(move |style, _, _, _| {
                style
                    .bg(rgb(theme.selection))
                    .border_color(rgb(theme.accent))
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    this.open_picker(
                        click_target.clone(),
                        event.position(),
                        Some(control.focus.clone()),
                        window,
                        cx,
                    );
                }),
            )
            .on_drop(cx.listener(move |this, drag: &DragLog, window, cx| {
                this.drop_log(drag, drop_target.clone(), window, cx);
            }))
    }

    fn node_button(
        &self,
        node: &Node,
        scope: &str,
        row: Option<usize>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = node.id().clone();
        let title = node_title(node);
        let detail = node_detail(node);
        let selected = self.draft.selected.as_ref() == Some(&id);
        let (element, _) = self.canvas_control(format!("node-{}", id.as_str()), theme, cx);
        let accessible_label = if let Some(row) = row {
            format!("Step {row}. {title}. {detail}. {scope}")
        } else {
            format!("{title}. {detail}. {scope}")
        };
        element
            .aria_label(accessible_label)
            .aria_selected(selected)
            .h(px(if row.is_some() { 50. } else { 54. }))
            .w_full()
            .px_3()
            .min_w_0()
            .bg(rgb(if row.is_some() {
                theme.workspace
            } else {
                theme.node
            }))
            .border_color(rgb(theme.border))
            .when(selected, |element| {
                element
                    .border_color(rgb(theme.accent))
                    .bg(rgb(theme.selection))
            })
            .when_some(row, |element, index| {
                element.child(
                    div()
                        .w_6()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(theme.muted))
                        .child(index.to_string()),
                )
            })
            .child(node_icon(node).glyph(if selected { theme.accent } else { theme.muted }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .truncate()
                            .child(detail.to_owned()),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.draft.selected = Some(id.clone());
                if Self::compact(window) && this.compact_panel != Some(Panel::Actions) {
                    this.compact_panel = Some(Panel::Properties);
                }
                cx.notify();
            }))
    }

    fn flowchart(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let orientation = self.draft.editor.orientation();
        let graph = Graph::new(Sequence::root(self.draft.document()), orientation);
        let edge = rgb(theme.edge);
        let connectors = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let at = |(x, y)| bounds.origin + point(px(x), px(y));
                for (from, to) in graph.segments {
                    let from = at(from);
                    let to = at(to);
                    let origin = point(from.x.min(to.x), from.y.min(to.y));
                    let extent = size(
                        (to.x - from.x).abs().max(px(1.)),
                        (to.y - from.y).abs().max(px(1.)),
                    );
                    window.paint_quad(fill(Bounds::new(origin, extent), edge));
                }
                for tip in graph.arrows {
                    let tip = at(tip);
                    let (base, offset) = match orientation {
                        Orientation::Vertical => (point(px(0.), px(-5.)), point(px(3.), px(0.))),
                        Orientation::Horizontal => (point(px(-5.), px(0.)), point(px(0.), px(3.))),
                    };
                    let mut path = PathBuilder::fill();
                    path.move_to(tip);
                    path.line_to(tip + base + offset);
                    path.line_to(tip + base - offset);
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, edge);
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let items = graph.items.into_iter().map(|item| {
            let (x, y) = item.origin;
            let (w, h) = item.size;
            let content = match item.kind {
                Kind::Start | Kind::End => {
                    let (icon, label) = if matches!(item.kind, Kind::Start) {
                        (Icon::Start, "Start")
                    } else {
                        (Icon::Stop, "End")
                    };
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .bg(rgb(theme.workspace))
                        .border_1()
                        .border_color(rgb(theme.border))
                        .rounded_full()
                        .text_size(px(12.))
                        .text_color(rgb(theme.muted))
                        .child(icon.glyph(theme.muted).size(px(14.)))
                        .child(label)
                        .into_any_element()
                }
                Kind::Node(node, scope) => self
                    .node_button(node, &scope, None, theme, cx)
                    .h_full()
                    .into_any_element(),
                Kind::Slot(target) => self.slot(target, true, theme, cx).into_any_element(),
                Kind::Branch(label) => div()
                    .text_size(px(11.))
                    .text_color(rgb(theme.muted))
                    .child(label)
                    .into_any_element(),
                Kind::Join => div()
                    .size_full()
                    .rounded_full()
                    .bg(rgb(theme.edge))
                    .into_any_element(),
            };
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .child(content)
        });
        div()
            .flex()
            .w_full()
            .h_full()
            .min_w(px(graph.size.0))
            .min_h(px(graph.size.1))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mx_auto()
                    .my_auto()
                    .w(px(graph.size.0))
                    .h(px(graph.size.1))
                    .child(connectors)
                    .children(items),
            )
    }

    fn steps_rows(
        &self,
        sequence: Sequence<'_>,
        depth: usize,
        index: &mut usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let indent = px(24. * depth as f32);
        for (gap, node) in sequence.nodes.iter().enumerate() {
            rows.push(
                div()
                    .pl(indent + px(28.))
                    .child(self.slot(sequence.target(gap), false, theme, cx))
                    .into_any_element(),
            );
            *index += 1;
            rows.push(
                div()
                    .pl(indent)
                    .child(self.node_button(node, sequence.name(), Some(*index), theme, cx))
                    .into_any_element(),
            );
            if let Node::If {
                id,
                then_body,
                else_body,
                ..
            } = node
            {
                for (branch, nodes) in [(Branch::Then, then_body), (Branch::Else, else_body)] {
                    let sequence = sequence.branch(id, branch, nodes);
                    rows.push(
                        div()
                            .pl(indent + px(26.))
                            .pt_2()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child(sequence.name())
                            .into_any_element(),
                    );
                    rows.extend(self.steps_rows(sequence, depth + 1, index, theme, cx));
                }
            }
        }
        rows.push(
            div()
                .pl(indent + px(28.))
                .child(self.slot(sequence.target(sequence.nodes.len()), false, theme, cx))
                .into_any_element(),
        );
        rows
    }

    fn designer(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let view = match self.draft.view {
            View::Flowchart => self.flowchart(theme, cx).into_any_element(),
            View::Steps => div()
                .px_5()
                .py_3()
                .flex()
                .flex_col()
                .w_full()
                .children(self.steps_rows(
                    Sequence::root(self.draft.document()),
                    0,
                    &mut 0,
                    theme,
                    cx,
                ))
                .into_any_element(),
        };
        div()
            .id("designer-scroll")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(theme.canvas))
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, window, cx| {
                if event.modifiers.shift && this.scroll.max_offset().x > px(0.) {
                    let delta = event.delta.pixel_delta(px(36.));
                    if delta.x == px(0.) {
                        this.scroll
                            .set_offset(this.scroll.offset() + point(delta.y, px(0.)));
                        cx.stop_propagation();
                        window.refresh();
                    }
                }
            }))
            .child(view)
    }

    fn picker(&self, picker: &Picker, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let form = div()
            .id("insert-picker")
            .role(Role::Dialog)
            .aria_label("Add action")
            .occlude()
            .w(px(364.))
            .bg(rgb(theme.workspace))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(theme.border))
            .shadow_lg()
            .child(
                div()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child("Add action"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child(picker.target.description()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .py_1()
                            .child(Icon::Log.glyph(theme.accent))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(LOG_NAME))
                            .child(
                                div()
                                    .ml_auto()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme.muted))
                                    .child(LOG_ID),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child(format!("{MESSAGE_LABEL} · Required")),
                    )
                    .child(picker.input.clone())
                    .when_some(picker.error, |body, error| {
                        body.child(
                            div()
                                .id("message-error")
                                .role(Role::Alert)
                                .aria_label(error)
                                .text_size(px(12.))
                                .text_color(rgb(theme.danger))
                                .child(error),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(
                        button(theme, "cancel-insert")
                            .track_focus(&picker.cancel)
                            .px_3()
                            .aria_label("Cancel insertion")
                            .child("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_picker(window, cx)),
                            ),
                    )
                    .child(
                        button_base(theme, "commit-insert")
                            .track_focus(&picker.submit)
                            .px_3()
                            .aria_label("Add log message")
                            .bg(rgb(PRIMARY))
                            .text_color(rgb(WHITE))
                            .hover(|style| style.bg(rgb(0x1f54b8)))
                            .child("Add action")
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("picker-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_picker(window, cx);
                        }),
                    ),
            )
            .child(
                deferred(
                    div().absolute().inset_0().child(
                        anchored()
                            .position(picker.anchor)
                            .snap_to_window_with_margin(px(12.))
                            .child(form),
                    ),
                )
                .with_priority(1),
            )
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for control in self.canvas_controls.get_mut().values_mut() {
            control.drawn = false;
        }
        let theme = self.theme();
        let mode = match (self.draft.view, self.draft.editor.orientation()) {
            (View::Steps, _) => "Steps",
            (_, Orientation::Vertical) => "Flowchart · Vertical",
            (_, Orientation::Horizontal) => "Flowchart · Horizontal",
        };
        let root = div()
            .id("lensweft-studio")
            .role(Role::Application)
            .aria_label("Lensweft Studio")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .font_family(if cfg!(windows) {
                "Segoe UI"
            } else {
                "DejaVu Sans"
            })
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .key_context("Studio")
            .on_action(cx.listener(|this, _: &Tab, window, cx| this.focus_step(false, window, cx)))
            .on_action(
                cx.listener(|this, _: &BackTab, window, cx| this.focus_step(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InsertAfter, window, cx| this.insert_after(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.submit(window, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if !cx.stop_active_drag(window)
                    && this
                        .picker
                        .as_ref()
                        .is_some_and(|picker| !picker.input.read(cx).is_composing())
                {
                    this.close_picker(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Vertical, window, cx| {
                this.set_view(View::Flowchart, Orientation::Vertical, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Horizontal, window, cx| {
                this.set_view(View::Flowchart, Orientation::Horizontal, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Steps, window, cx| {
                this.set_view(View::Steps, Orientation::Vertical, window, cx)
            }))
            .child(self.top_bar(theme, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(36.))
                    .flex_none()
                    .px_3()
                    .gap_4()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.panel))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(theme.muted))
                            .child(Icon::Workflow.glyph(theme.muted))
                            .child("Workflows"),
                    )
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .border_b_2()
                            .border_color(rgb(theme.accent))
                            .bg(rgb(theme.workspace))
                            .child(Icon::File.glyph(theme.muted))
                            .child(DOCUMENT_NAME),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child("Sample draft"),
                    ),
            )
            .child(self.toolbar(theme, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .flex_none()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .px_2()
                            .border_b_2()
                            .border_color(rgb(theme.accent))
                            .child("Main"),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(px(12.))
                            .text_color(rgb(theme.muted))
                            .child(mode),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.show_panel(Panel::Actions, window), |body| {
                        body.child(self.actions_panel(theme, cx))
                    })
                    .child(self.designer(theme, cx))
                    .when(self.show_panel(Panel::Properties, window), |body| {
                        body.child(self.properties_panel(theme, cx))
                    }),
            )
            .child(
                div()
                    .id("studio-status")
                    .role(Role::Status)
                    .aria_label(self.status.clone())
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .flex_none()
                    .px_3()
                    .gap_2()
                    .bg(rgb(theme.titlebar))
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .text_size(px(12.))
                    .text_color(rgb(theme.muted))
                    .child(
                        Icon::Info
                            .glyph(if self.error {
                                theme.danger
                            } else {
                                theme.muted
                            })
                            .size(px(14.)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(if self.error {
                                theme.danger
                            } else {
                                theme.muted
                            }))
                            .child(self.status.clone()),
                    )
                    .child(div().ml_auto().flex_none().child(format!(
                        "In memory · Revision {}",
                        self.draft.document().revision()
                    ))),
            )
            .when_some(self.picker.as_ref(), |root, picker| {
                root.child(self.picker(picker, theme, cx))
            });
        self.canvas_controls
            .get_mut()
            .retain(|_, control| control.drawn);
        root
    }
}

fn button(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    button_base(theme, id).hover(move |style| style.bg(rgb(theme.hover)))
}

fn button_base(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .gap_2()
        .h(px(32.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .focus_visible(move |style| style.border_color(rgb(theme.focus)))
}

fn toggled(active: bool) -> Toggled {
    if active {
        Toggled::True
    } else {
        Toggled::False
    }
}

fn node_icon(node: &Node) -> Icon {
    match node {
        Node::If { .. } => Icon::Branch,
        Node::Action { .. } => Icon::Log,
    }
}
