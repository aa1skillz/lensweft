//! Shared GPUI building blocks. Screen owners supply translated text, stable IDs,
//! focus handles and commands. Keep the actual editor, menu and table entities
//! alive across state changes. Never bind a command to an unavailable control.
use crate::style::{Family, Icon, Theme, metrics};
use gpui::{Div, ElementId, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, rgb};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Compact,
    Comfortable,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum State<'a> {
    #[default]
    Rest,
    Hover,
    Pressed,
    Focus,
    Disabled(&'a str),
    Busy(&'a str),
    Error(&'a str),
}

impl State<'_> {
    pub fn available(self) -> bool {
        !matches!(self, Self::Disabled(_) | Self::Busy(_))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Quiet,
    Icon,
    Run,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Panel,
    Sheet,
    Dialog,
    Menu,
    Popup,
    Toast,
    Badge,
    Table,
    Empty,
}

#[derive(Clone, Copy)]
pub struct Parts<'a> {
    pub theme: Theme,
    pub density: Density,
    pub state: State<'a>,
}

impl<'a> Parts<'a> {
    pub fn new(theme: Theme, density: Density) -> Self {
        Self {
            theme,
            density,
            state: State::Rest,
        }
    }

    pub fn state(self, state: State<'a>) -> Self {
        Self { state, ..self }
    }

    pub fn height(self) -> f32 {
        match self.density {
            Density::Compact => metrics::BUTTON,
            Density::Comfortable => metrics::FIELD,
        }
    }

    // The explicit states share the same fills as GPUI pointer/keyboard states.
    // In particular the focus mark never participates in layout.
    fn finish(
        self,
        item: Stateful<Div>,
        interactive: bool,
        solid: Option<Button>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let (hover, pressed) = match solid {
            Some(Button::Primary) => (t.primary_hover(), t.ink),
            Some(Button::Run) => (t.run_hover, t.run),
            _ => (t.hover, t.selection),
        };
        let focus = move |style| {
            if solid.is_some() {
                t.primary_focus_ring(style)
            } else {
                t.focus_ring(style)
            }
        };
        let item = item.when(interactive && self.state.available(), |item| {
            item.focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(hover)))
                .active(move |style| style.bg(rgb(pressed)))
                .focus_visible(focus)
        });
        match self.state {
            State::Rest => item,
            State::Hover => item.bg(rgb(hover)),
            State::Pressed => item.bg(rgb(pressed)),
            State::Focus => item.map(|mut item| {
                let current = std::mem::take(item.style());
                *item.style() = focus(current);
                item
            }),
            State::Disabled(reason) | State::Busy(reason) | State::Error(reason) => {
                let (icon, color) = match self.state {
                    State::Busy(_) => (Icon::Hourglass, t.muted),
                    State::Error(_) => (Icon::Warning, t.danger),
                    _ => (Icon::Lock, t.muted),
                };
                let reason = SharedString::from(reason.to_owned());
                item.aria_description(reason.clone())
                    .bg(rgb(t.panel))
                    .text_color(rgb(color))
                    .when(color == t.danger, |item| {
                        item.border_1().border_color(rgb(color))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap_1()
                            .child(icon.glyph(color).flex_none())
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(metrics::CAPTION))
                                    .child(reason),
                            ),
                    )
            }
        }
    }

    pub fn action(
        self,
        id: impl Into<ElementId>,
        kind: Button,
        name: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let base = bare_action(id)
            .aria_label(name)
            .h_auto()
            .min_h(px(self.height()))
            .min_w_0()
            .justify_center()
            .when(
                kind == Button::Icon
                    && !matches!(
                        self.state,
                        State::Disabled(_) | State::Busy(_) | State::Error(_)
                    ),
                |item| item.w(px(self.height())),
            )
            .when(kind != Button::Icon, |item| item.px_2())
            .when(kind == Button::Secondary, |item| {
                item.border_color(rgb(t.control_outline))
            })
            .when(kind == Button::Primary, |item| {
                item.bg(rgb(t.ink)).text_color(rgb(t.accent_on))
            })
            .when(kind == Button::Run, |item| {
                item.bg(rgb(t.run)).text_color(rgb(t.on_run))
            })
            .font_weight(FontWeight::MEDIUM);
        let solid = matches!(kind, Button::Primary | Button::Run).then_some(kind);
        self.finish(base, self.state.available(), solid)
    }

    pub fn segments(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let bar = div()
            .id(id)
            .role(Role::Group)
            .aria_label(name)
            .flex()
            .items_center()
            .min_w_0()
            .gap_1()
            .p(px(3.))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(self.theme.border));
        self.finish(bar, false, None)
    }

    pub fn segment(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        let t = self.theme;
        let name = name.into();
        self.action(id, Button::Quiet, name.clone())
            .aria_toggled(if selected {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .min_h(px(self.height() - 4.))
            .min_w_0()
            .when(selected && self.state == State::Rest, |item| {
                item.bg(rgb(t.workspace)).shadow_sm()
            })
            .when(selected, |item| item.font_weight(FontWeight::SEMIBOLD))
            .child(div().min_w_0().child(name))
    }

    /// Native editors own the text role, selection, composition and focus.
    pub fn text_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        editor: impl IntoElement,
    ) -> Stateful<Div> {
        self.finish(
            self.field_base(id, label, Role::Group).child(editor),
            false,
            None,
        )
    }

    fn field_base(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        role: Role,
    ) -> Stateful<Div> {
        let t = self.theme;
        div()
            .id(id)
            .role(role)
            .aria_label(label)
            .min_w_0()
            .min_h(px(self.height()))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .border_1()
            .border_color(rgb(t.control_outline))
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(t.workspace))
            .text_color(rgb(t.ink))
    }

    pub fn choice_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        open: bool,
    ) -> Stateful<Div> {
        let value = value.into();
        let item = self
            .field_base(id, label, Role::ComboBox)
            .aria_expanded(open)
            .aria_value(value.clone())
            .child(div().min_w_0().flex_1().truncate().child(value))
            .child(Icon::Expanded.glyph(self.theme.muted).flex_none());
        self.finish(item, true, None)
    }

    /// The caller supplies display-safe text. Do not derive a path or a grant.
    pub fn file_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        file: impl Into<SharedString>,
        folder: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let file = file.into();
        let folder = folder.into();
        let item = self
            .field_base(id, label, Role::Button)
            .py_1()
            .aria_value(format!("{file} · {folder}"))
            .child(Icon::File.glyph(self.theme.muted).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(file))
                    .child(self.caption(folder)),
            )
            .child(Icon::Edit.glyph(self.theme.muted).flex_none());
        self.finish(item, true, None)
    }

    pub fn field_group(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        input: impl IntoElement,
        help: Option<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        let item = div()
            .id(id)
            .role(Role::Group)
            .aria_label(label.clone())
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(input)
            .when_some(help, |item, text| item.child(self.caption(text)));
        self.finish(item, false, None)
    }

    pub fn caption(self, text: impl Into<SharedString>) -> Div {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(self.theme.muted))
            .child(text.into())
    }

    /// Decorative beside a named control. Standalone tiles use named_tile.
    pub fn tile(self, icon: Icon, family: Family) -> Div {
        let tone = self.theme.tone(family);
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(px(match self.density {
                Density::Compact => metrics::TILE,
                Density::Comfortable => metrics::BUTTON,
            }))
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(tone.fill))
            .child(icon.glyph(tone.ink))
    }

    pub fn named_tile(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Icon,
        family: Family,
    ) -> Stateful<Div> {
        self.finish(
            div()
                .id(id)
                .role(Role::Image)
                .aria_label(name)
                .flex()
                .items_center()
                .gap_1()
                .child(self.tile(icon, family)),
            false,
            None,
        )
    }

    pub fn row(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        interactive: bool,
    ) -> Stateful<Div> {
        let role = if interactive && self.state.available() {
            Role::Button
        } else {
            Role::ListItem
        };
        let item = div()
            .id(id)
            .role(role)
            .aria_label(name)
            .flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .min_h(px(self.height()))
            .px_1()
            .rounded(px(metrics::CONTROL_RADIUS));
        self.finish(item, interactive, None)
    }

    pub fn section(self, id: impl Into<ElementId>, name: impl Into<SharedString>) -> Stateful<Div> {
        let name = name.into();
        let item = div()
            .id(id)
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(name.clone())
            .flex()
            .items_center()
            .min_w_0()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            );
        self.finish(item, false, None)
    }

    pub fn surface(
        self,
        id: impl Into<ElementId>,
        kind: Surface,
        name: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let role = match kind {
            Surface::Dialog | Surface::Popup => Role::Dialog,
            Surface::Menu => Role::Menu,
            Surface::Toast | Surface::Empty => Role::Status,
            Surface::Badge => Role::Label,
            Surface::Table => Role::Table,
            Surface::Sheet | Surface::Panel => Role::Group,
        };
        let t = self.theme;
        let item = div()
            .id(id)
            .role(role)
            .aria_label(name)
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(px(metrics::DIALOG_RADIUS))
            .bg(rgb(t.workspace))
            .text_color(rgb(t.ink))
            .when(kind == Surface::Badge, |item| {
                item.flex_row()
                    .items_center()
                    .gap_1()
                    .bg(rgb(t.selection))
                    .px_2()
                    .py_1()
                    .text_size(px(metrics::CAPTION))
            })
            .when(kind == Surface::Empty, |item| {
                item.items_center().justify_center().gap_2().p_2()
            })
            .when(
                matches!(
                    kind,
                    Surface::Dialog | Surface::Popup | Surface::Menu | Surface::Toast
                ),
                |item| item.shadow_lg(),
            )
            .when(matches!(kind, Surface::Sheet | Surface::Panel), |item| {
                item.shadow_sm()
            });
        self.finish(item, false, None)
    }

    pub fn progress(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        percent: u8,
    ) -> Stateful<Div> {
        let percent = percent.min(100);
        let t = self.theme;
        let item = div()
            .id(id)
            .role(Role::ProgressIndicator)
            .aria_label(label)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value(percent.into())
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .text_size(px(metrics::CAPTION))
            .child(
                div()
                    .flex_1()
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(t.border))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(gpui::relative(f32::from(percent) / 100.))
                            .bg(rgb(t.ink)),
                    ),
            )
            .child(format!("{percent}%"));
        self.finish(item, false, None)
    }
}

/// Compatibility base. Existing screens attach their own names and handlers.
pub(crate) fn action_base(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    bare_action(id)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |style| theme.focus_ring(style))
}

fn bare_action(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .flex()
        .items_center()
        .gap_2()
        .h(px(metrics::BUTTON))
        .flex_none()
        .rounded(px(metrics::CONTROL_RADIUS))
        .border_1()
        .border_color(gpui::transparent_black())
}
