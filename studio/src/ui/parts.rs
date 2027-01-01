//! Shared GPUI building blocks. Screen owners supply translated text, stable IDs,
//! focus handles and commands. Keep the actual editor, menu and table entities
//! alive across state changes. Never bind a command to an unavailable control.
use crate::style::{Family, Icon, Theme, metrics};
use gpui::{
    AppContext, Div, ElementId, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, rgb,
};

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

    /// Space between an edge and the words inside a control.
    pub fn inset(self) -> f32 {
        match self.density {
            Density::Compact => 9.,
            Density::Comfortable => metrics::SPACE_12,
        }
    }

    fn focus(self, mut item: Stateful<Div>) -> Stateful<Div> {
        let t = self.theme;
        if self.state == State::Focus {
            let current = std::mem::take(item.style());
            *item.style() = t.outline(current);
        }
        item.focus_visible(move |s| t.outline(s))
    }

    fn unavailable(self, item: Stateful<Div>, reason: &str) -> Stateful<Div> {
        let t = self.theme;
        let reason = SharedString::from(reason.to_owned());
        item.aria_description(reason.clone())
            .tooltip(move |_, cx| cx.new(|_| Tip(t, reason.clone())).into())
            .text_color(rgb(t.muted))
    }

    fn pressable(self, item: Stateful<Div>, solid: Option<Button>) -> Stateful<Div> {
        let t = self.theme;
        let (hover, pressed) = match solid {
            Some(Button::Primary) => (t.primary_hover(), t.ink),
            Some(Button::Run) => (t.run_hover, t.run_pressed()),
            _ => (t.hover, t.pressed),
        };
        match self.state {
            State::Disabled(reason) | State::Busy(reason) => {
                self.unavailable(item.bg(rgb(t.panel)), reason)
            }
            _ => self.focus(
                item.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(hover)))
                    .active(move |s| s.bg(rgb(pressed)))
                    .when(self.state == State::Hover, |item| item.bg(rgb(hover)))
                    .when(self.state == State::Pressed, |item| item.bg(rgb(pressed))),
            ),
        }
    }

    /// Keep the glyph slot present in every state, including while busy.
    pub fn action_icon(self, kind: Button, icon: Icon) -> Div {
        let t = self.theme;
        let ink = match kind {
            _ if !self.state.available() => t.muted,
            Button::Primary => t.accent_on,
            Button::Run => t.on_run,
            _ => t.ink,
        };
        div()
            .flex_none()
            .size(px(metrics::GLYPH))
            .flex()
            .items_center()
            .justify_center()
            .when_else(
                matches!(self.state, State::Busy(_)),
                |d| d.child(self.spinner()),
                |d| d.child(icon.glyph(ink)),
            )
    }

    pub fn spinner(self) -> Div {
        div()
            .flex_none()
            .size(px(14.))
            .rounded_full()
            .border_2()
            .border_t_0()
            .border_color(rgb(self.theme.muted))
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
            .when(kind == Button::Icon, |item| item.w(px(self.height())))
            .when(kind != Button::Icon, |item| item.px(px(self.inset())))
            .when(kind == Button::Secondary, |item| {
                item.border_color(rgb(t.button_edge)).bg(rgb(t.workspace))
            })
            .when(kind == Button::Primary, |item| {
                item.bg(rgb(t.ink)).text_color(rgb(t.accent_on))
            })
            .when(kind == Button::Run, |item| {
                item.bg(rgb(t.run)).text_color(rgb(t.on_run))
            })
            .font_weight(FontWeight::MEDIUM);
        let solid = matches!(kind, Button::Primary | Button::Run).then_some(kind);
        self.pressable(base, solid)
    }

    pub fn segments(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(name)
            .flex()
            .items_center()
            .min_w_0()
            .gap_1()
            .p(px(3.))
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(self.theme.border))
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
            .flex_1()
            .min_h(px(self.height() - 4.))
            .min_w_0()
            .when(selected && self.state == State::Rest, |item| {
                item.bg(rgb(t.workspace)).shadow_sm()
            })
            .when(selected, |item| item.font_weight(FontWeight::SEMIBOLD))
            .child(div().min_w_0().truncate().child(name))
    }

    /// A setting that is on or off, with a box in front of its words.
    pub fn check(
        self,
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        on: bool,
    ) -> Stateful<Div> {
        let t = self.theme;
        let words = words.into();
        let tick = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded(px(metrics::CHIP_RADIUS))
            .border_1()
            .map(|tick| {
                if on {
                    let glyph = Icon::Check.glyph(t.accent_on).size(px(12.));
                    tick.bg(rgb(t.accent))
                        .border_color(rgb(t.accent))
                        .child(glyph)
                } else {
                    tick.bg(rgb(t.workspace))
                        .border_color(rgb(t.control_outline))
                }
            });
        self.action(id, Button::Quiet, words.clone())
            .role(gpui::Role::CheckBox)
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .justify_start()
            .min_w_0()
            .px(px(4.))
            .child(tick)
            .child(div().min_w_0().truncate().child(words))
    }

    /// Native editors own the text role, selection, composition and focus.
    pub fn text_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        editor: impl IntoElement,
    ) -> Stateful<Div> {
        self.field_base(id, label, Role::Group).child(editor)
    }

    fn field_base(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        role: Role,
    ) -> Stateful<Div> {
        let t = self.theme;
        let field = div()
            .id(id)
            .role(role)
            .aria_label(label)
            .min_w_0()
            .min_h(px(self.height()))
            .flex()
            .items_center()
            .gap_2()
            .px(px(self.inset()))
            .border_1()
            .border_color(rgb(t.field_edge))
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(t.workspace))
            .text_color(rgb(t.ink));
        let field = match self.state {
            State::Disabled(reason) | State::Busy(reason) => {
                return self.unavailable(field.bg(rgb(t.panel)), reason);
            }
            State::Error(reason) => field
                .aria_description(reason.to_owned())
                .border_color(rgb(t.danger)),
            State::Hover | State::Pressed => field.border_color(rgb(t.ink)),
            _ => field.hover(move |s| s.border_color(rgb(t.ink))),
        };
        self.focus(field.when(role != Role::Group, |d| {
            d.focusable().tab_stop(true).cursor_pointer()
        }))
    }

    pub fn choice_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        open: bool,
    ) -> Stateful<Div> {
        let value = value.into();
        let shown = div().min_w_0().flex_1().truncate().child(value.clone());
        self.choice_field_of(id, label, value, shown, open)
    }

    pub fn quiet_choice_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: SharedString,
        open: bool,
    ) -> Stateful<Div> {
        let shown = div().min_w_0().truncate().child(value.clone());
        self.choice_field_of(id, label, value, shown, open)
            .border_color(gpui::transparent_black())
            .bg(gpui::transparent_black())
            .justify_end()
            .px_0()
    }

    /// The same for a value whose end matters. It takes up to three lines where
    /// one is too short.
    pub fn whole_choice_field(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        open: bool,
    ) -> Stateful<Div> {
        let value = value.into();
        let shown = div()
            .min_w_0()
            .flex_1()
            .whitespace_normal()
            .line_clamp(3)
            .text_ellipsis()
            .child(value.clone());
        self.choice_field_of(id, label, value, shown, open)
    }

    fn choice_field_of(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: SharedString,
        shown: Div,
        open: bool,
    ) -> Stateful<Div> {
        self.field_base(id, label, Role::ComboBox)
            .aria_expanded(open)
            .aria_value(value)
            .child(shown)
            .child(Icon::Expanded.glyph(self.theme.muted).flex_none())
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
        self.field_base(id, label, Role::Button)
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
            .child(Icon::Edit.glyph(self.theme.muted).flex_none())
    }

    pub fn field_group(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        input: impl IntoElement,
        help: Option<SharedString>,
    ) -> Stateful<Div> {
        self.labeled(id, label, None, input, help)
    }

    pub fn labeled(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        optional: Option<SharedString>,
        input: impl IntoElement,
        help: Option<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(label.clone())
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(metrics::FIELD_GAP))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .line_height(px(metrics::BODY_LINE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label)
                    .when_some(optional, |d, mark| d.child(self.caption(mark))),
            )
            .child(input)
            .when_else(
                matches!(self.state, State::Error(_)),
                |item| {
                    let State::Error(reason) = self.state else {
                        return item;
                    };
                    item.child(
                        div()
                            .id("error")
                            .role(Role::Alert)
                            .aria_label(reason.to_owned())
                            .flex()
                            .gap_1()
                            .text_size(px(metrics::CAPTION))
                            .line_height(px(metrics::CAPTION_LINE))
                            .text_color(rgb(self.theme.danger))
                            .child(Icon::Warning.glyph(self.theme.danger).flex_none())
                            .child(div().min_w_0().child(reason.to_owned())),
                    )
                },
                |item| item.when_some(help, |item, text| item.child(self.note(text))),
            )
    }

    pub fn caption(self, text: impl Into<SharedString>) -> Div {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(metrics::CAPTION))
            .line_height(px(metrics::CAPTION_LINE))
            .text_color(rgb(self.theme.muted))
            .child(text.into())
    }

    /// The same small words over as many lines as they need. `caption` is cut
    /// at the end of its line, also with a normal white space.
    pub fn note(self, text: impl Into<SharedString>) -> Div {
        div()
            .min_w_0()
            .whitespace_normal()
            .text_size(px(metrics::CAPTION))
            .line_height(px(metrics::CAPTION_LINE))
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
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(name)
            .flex()
            .items_center()
            .gap_1()
            .child(self.tile(icon, family))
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
        item.when(interactive, |d| self.pressable(d, None))
    }

    pub fn section(self, id: impl Into<ElementId>, name: impl Into<SharedString>) -> Stateful<Div> {
        let name = name.into();
        div()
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
            )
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
        div()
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
                item.flex_none()
                    .flex_row()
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
            })
    }

    pub fn progress(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        percent: u8,
    ) -> Stateful<Div> {
        let percent = percent.min(100);
        let t = self.theme;
        div()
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
            .child(format!("{percent}%"))
    }
}

/// Buttons that belong to the canvas, on one small surface like the panels.
pub(crate) fn quiet_group(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .rounded(px(metrics::CARD_RADIUS))
        .bg(rgb(theme.workspace))
        .shadow(theme.floats())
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

struct Tip(Theme, SharedString);
impl gpui::Render for Tip {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        Parts::new(self.0, Density::Compact)
            .tooltip("control-description", self.1.clone())
            .max_w((window.viewport_size().width - px(24.)).clamp(px(1.), px(320.)))
    }
}

#[path = "compositions.rs"]
mod compositions;
pub use compositions::*;

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use gpui::{Context, Render, TestAppContext, Window, size};

    struct Specimen(Density);

    impl Render for Specimen {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let theme = Theme::LIGHT;
            let p = Parts::new(theme, self.0);
            div()
                .size_full()
                .font(crate::style::interface_font())
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .children(
                    [
                        State::Rest,
                        State::Hover,
                        State::Pressed,
                        State::Focus,
                        State::Disabled("Bitte zuerst eine Datei auswählen."),
                        State::Busy("読み込んでいます"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, state)| {
                        let x = p.state(state);
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                x.button(
                                    ("run", i),
                                    Button::Run,
                                    "Ausführung starten",
                                    Some(Icon::Start),
                                )
                                .debug_selector(move || format!("run-{i}")),
                            )
                            .child(
                                x.button(
                                    ("icon", i),
                                    Button::Icon,
                                    "設定を変更",
                                    Some(Icon::Settings),
                                )
                                .debug_selector(move || format!("icon-{i}")),
                            )
                            .child(
                                x.choice_field(("choice", i), "Encoding", "UTF-8", false)
                                    .w(px(160.))
                                    .debug_selector(move || format!("choice-{i}")),
                            )
                    }),
                )
                .child(
                    p.segments("switch", "View")
                        .w(px(420.))
                        .debug_selector(|| "switch".into())
                        .child(
                            p.segment("chart", "Ausführungsdiagramm", true)
                                .debug_selector(|| "chart".into()),
                        )
                        .child(
                            p.segment("steps", "ワークフローのステップ", false)
                                .debug_selector(|| "steps".into()),
                        )
                        .child(
                            p.counted_segment("results", "Ausführungsergebnisse", 150, false)
                                .debug_selector(|| "results".into()),
                        ),
                )
        }
    }
    #[gpui::test]
    fn stable_control_geometry_and_segment_widths(cx: &mut TestAppContext) {
        for density in [Density::Compact, Density::Comfortable] {
            let (_, test) = cx.add_window_view(|_, _| Specimen(density));
            test.simulate_resize(size(px(820.), px(540.)));
            test.run_until_parked();
            test.update(|w, a| {
                w.refresh();
                w.draw(a).clear(a);
            });
            for names in [
                ["run-0", "run-1", "run-2", "run-3", "run-4", "run-5"],
                ["icon-0", "icon-1", "icon-2", "icon-3", "icon-4", "icon-5"],
                [
                    "choice-0", "choice-1", "choice-2", "choice-3", "choice-4", "choice-5",
                ],
            ] {
                let first = test.debug_bounds(names[0]).unwrap();
                assert!(first.size.height >= px(metrics::BUTTON));
                for name in &names[1..] {
                    let next = test.debug_bounds(name).unwrap();
                    assert_eq!(first.size, next.size, "{name}");
                    assert_eq!(first.origin.x, next.origin.x, "{name}");
                }
            }
            let bar = test.debug_bounds("switch").unwrap();
            let first = test.debug_bounds("chart").unwrap();
            for id in ["steps", "results"] {
                let other = test.debug_bounds(id).unwrap();
                assert!(f32::from(other.size.width - first.size.width).abs() <= 1.);
                assert!(bar.contains(&other.center()) && other.right() <= bar.right());
            }
        }
    }
}
