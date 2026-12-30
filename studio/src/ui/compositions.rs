//! Parts own layout and accessibility. The screen owns all domain decisions,
//! values, focus restoration, command routing and (for tables) virtualization.
use super::*;
use gpui::{FontFeatures, Toggled, relative};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Check,
    Switch,
    Radio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuMark {
    None,
    Checked,
    Submenu,
}

#[derive(Clone, Copy)]
pub struct Tile {
    pub icon: Icon,
    pub family: Family,
}

impl Tile {
    pub fn new(icon: Icon, family: Family) -> Self {
        Self { icon, family }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Idle,
    Queued,
    Running,
    Succeeded,
    Failed,
    Stopped,
    Skipped,
}

pub struct ListItem<'a> {
    pub tile: Tile,
    pub name: &'a str,
    pub detail: &'a str,
    pub value: Option<&'a str>,
    pub selected: bool,
}

pub struct Cell<'a> {
    pub label: &'a str,
    pub numeric: bool,
    pub sorted: bool,
}

impl Parts<'_> {
    pub fn heading(self, title: impl Into<SharedString>) -> Div {
        div()
            .min_w_0()
            .font_family(crate::style::DISPLAY)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(metrics::HEADING))
            .line_height(px(metrics::HEADING_LINE))
            .child(title.into())
    }

    pub fn tooltip(self, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
        let text = text.into();
        div()
            .id(id)
            .role(Role::Tooltip)
            .aria_label(text.clone())
            .bg(rgb(self.theme.ink))
            .text_color(rgb(self.theme.accent_on))
            .rounded(px(metrics::CONTROL_RADIUS))
            .shadow_md()
            .text_size(px(metrics::CAPTION))
            .line_height(px(metrics::CAPTION_LINE))
            .px_2()
            .py_1()
            .child(text)
    }

    pub fn button(
        self,
        id: impl Into<ElementId>,
        kind: Button,
        label: impl Into<SharedString>,
        icon: Option<Icon>,
    ) -> Stateful<Div> {
        let label = label.into();
        self.action(id, kind, label.clone())
            .when_some(icon, |item, icon| item.child(self.action_icon(kind, icon)))
            .when(kind != Button::Icon, |item| {
                item.child(div().min_w_0().child(label))
            })
    }

    pub fn toggle(
        self,
        id: impl Into<ElementId>,
        kind: Toggle,
        name: impl Into<SharedString>,
        checked: bool,
    ) -> Stateful<Div> {
        let name = name.into();
        let t = self.theme;
        let role = match kind {
            Toggle::Check => Role::CheckBox,
            Toggle::Switch => Role::Switch,
            Toggle::Radio => Role::RadioButton,
        };
        // An unavailable mark keeps its shape and loses its weight.
        let on = if self.state.available() {
            t.accent
        } else {
            t.muted
        };
        let edge = if self.state.available() {
            t.control_outline
        } else {
            t.muted
        };
        let faint = !self.state.available();
        let mark = div()
            .flex_none()
            .when(faint, |d| d.opacity(0.55))
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(rgb(edge))
            .bg(rgb(t.workspace))
            .when(checked, |d| d.border_color(rgb(on)).bg(rgb(on)))
            .when_else(
                kind == Toggle::Check,
                |d| {
                    d.rounded(px(metrics::CHIP_RADIUS))
                        .when(checked, |d| d.child(Icon::Check.glyph(t.accent_on)))
                },
                |d| {
                    d.rounded_full()
                        .when(kind == Toggle::Switch, |d| {
                            d.w(px(32.)).px(px(2.)).when_else(
                                checked,
                                |d| d.justify_end(),
                                |d| d.justify_start(),
                            )
                        })
                        .when(checked || kind == Toggle::Switch, |d| {
                            d.child(
                                div()
                                    .rounded_full()
                                    .size(px(if kind == Toggle::Switch { 12. } else { 8. }))
                                    .bg(rgb(if checked { t.accent_on } else { t.muted })),
                            )
                        })
                },
            );
        let item = div()
            .id(id)
            .role(role)
            .aria_label(name.clone())
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .min_w_0()
            .min_h(px(self.height()))
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            .child(mark)
            .child(div().min_w_0().child(name));
        self.pressable(item, None)
    }

    pub fn number_field(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        editor: impl IntoElement,
    ) -> Stateful<Div> {
        self.field_base(id, name, Role::Group)
            .child(Icon::Hash.glyph(self.theme.muted).flex_none())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_right()
                    .font_features(tabular())
                    .child(editor),
            )
    }

    pub fn date_field(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        editor: impl IntoElement,
    ) -> Stateful<Div> {
        self.field_base(id, name, Role::Group)
            .child(div().min_w_0().flex_1().child(editor))
            .child(Icon::Calendar.glyph(self.theme.muted).flex_none())
    }

    pub fn fields(self) -> Div {
        div().min_w_0().flex().flex_col().gap(px(metrics::SPACE_14))
    }

    pub fn badge(self, id: impl Into<ElementId>, name: impl Into<SharedString>) -> Stateful<Div> {
        let name = name.into();
        self.surface(id, Surface::Badge, name.clone())
            .rounded(px(metrics::CONTROL_RADIUS))
            .line_height(px(metrics::CAPTION_LINE))
            .py_0()
            .child(name)
    }

    pub fn counted_segment(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        count: usize,
        selected: bool,
    ) -> Stateful<Div> {
        let name = name.into();
        self.segment(id, name.clone(), selected)
            .aria_label(format!("{name}, {count}"))
            .child(self.badge("count", count.to_string()))
    }

    /// The trailing button occupies its space even while transparent. Give
    /// the owning row's focus state to this builder for keyboard discovery.
    pub fn row_action(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Icon,
    ) -> Stateful<Div> {
        self.state(State::Rest)
            .button(id, Button::Icon, name, Some(icon))
            .when(
                !matches!(self.state, State::Focus | State::Hover | State::Pressed),
                |d| {
                    d.opacity(0.)
                        .group_hover("item", |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                },
            )
    }

    pub fn list_item(self, id: impl Into<ElementId>, item: ListItem<'_>) -> Stateful<Div> {
        let t = self.theme;
        let title = item.name.to_owned();
        let description = item.value.map_or_else(
            || item.detail.to_owned(),
            |value| format!("{} · {value}", item.detail),
        );
        self.row(id, title.clone(), true)
            .group("item")
            .aria_selected(item.selected)
            .when(self.state.available(), |row| {
                row.aria_description(description)
            })
            .gap(px(11.))
            .px_2()
            .py(px(if self.density == Density::Compact {
                4.
            } else {
                7.
            }))
            .when(item.selected && self.state == State::Rest, |row| {
                row.bg(rgb(t.workspace)).shadow_sm()
            })
            .child(self.tile(item.tile.icon, item.tile.family))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(self.caption(item.detail.to_owned())),
            )
            .when_some(item.value, |row, v| {
                row.child(self.caption(v.to_owned()).font_features(tabular()))
            })
    }

    pub fn disclosure(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        expanded: bool,
    ) -> Stateful<Div> {
        let name = name.into();
        self.row(id, name.clone(), true)
            .aria_expanded(expanded)
            .child(
                if expanded {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                }
                .glyph(self.theme.muted),
            )
            .child(div().min_w_0().child(name))
    }

    pub fn divider(self) -> Div {
        div().flex_none().h(px(1.)).bg(rgb(self.theme.border))
    }

    pub fn menu_item(
        self,
        id: impl Into<ElementId>,
        icon: Icon,
        name: impl Into<SharedString>,
        shortcut: Option<&str>,
        mark: MenuMark,
    ) -> Stateful<Div> {
        let name = name.into();
        let ink = if self.state.available() {
            self.theme.ink
        } else {
            self.theme.muted
        };
        self.row(id, name.clone(), true)
            .role(Role::MenuItem)
            .px_2()
            .child(icon.glyph(ink).flex_none())
            .child(div().flex_1().min_w_0().child(name))
            .when_some(shortcut, |d, k| {
                d.aria_keyshortcuts(k.to_owned())
                    .child(self.caption(k.to_owned()))
            })
            .when(mark == MenuMark::Checked, |d| {
                d.role(Role::MenuItemCheckBox)
                    .aria_toggled(Toggled::True)
                    .child(Icon::Check.glyph(ink))
            })
            .when(mark == MenuMark::Submenu, |d| {
                d.aria_expanded(false).child(Icon::Collapsed.glyph(ink))
            })
    }

    pub fn dialog_header(self, title: impl Into<SharedString>, close: impl IntoElement) -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(self.heading(title).flex_1())
            .child(close)
    }

    pub fn dialog_footer(self, secondary: impl IntoElement, primary: impl IntoElement) -> Div {
        crate::ui::dialog::footer().child(secondary).child(primary)
    }

    pub fn split_dialog(
        self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        aside: impl IntoElement,
        detail: impl IntoElement,
    ) -> Stateful<Div> {
        self.surface(id, Surface::Dialog, title)
            .flex_row()
            .overflow_hidden()
            .child(
                div()
                    .min_w_0()
                    .flex_none()
                    .h_full()
                    .w(relative(380. / 1080.))
                    .bg(rgb(self.theme.panel))
                    .px(px(14.))
                    .py(px(18.))
                    .child(aside),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .py(px(22.))
                    .px(px(28.))
                    .child(detail),
            )
    }

    pub fn toast(
        self,
        id: impl Into<ElementId>,
        message: impl Into<SharedString>,
        action: impl IntoElement,
        close: impl IntoElement,
    ) -> Stateful<Div> {
        let message = message.into();
        self.surface(id, Surface::Toast, message.clone())
            .flex_row()
            .items_center()
            .gap_2()
            .p_2()
            .child(Icon::Check.glyph(self.theme.success))
            .child(div().min_w_0().flex_1().child(message))
            .child(action)
            .child(close)
    }

    pub fn empty(
        self,
        id: impl Into<ElementId>,
        tile: Tile,
        message: impl Into<SharedString>,
        action: impl IntoElement,
    ) -> Stateful<Div> {
        let message = message.into();
        self.surface(id, Surface::Empty, message.clone())
            .p_4()
            .child(self.tile(tile.icon, tile.family))
            .child(div().text_center().child(message))
            .child(action)
    }

    /// Header is a sibling of the scrollport so it stays put on vertical scroll.
    pub fn table(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        header: impl IntoElement,
        rows: impl IntoElement,
    ) -> Stateful<Div> {
        self.surface(id, Surface::Table, name)
            .rounded(px(metrics::CONTROL_RADIUS))
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .id("table-body")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(rows),
            )
    }

    pub fn table_row(
        self,
        id: impl Into<ElementId>,
        cells: &[Cell<'_>],
        header: bool,
        selected: bool,
    ) -> Stateful<Div> {
        let t = self.theme;
        div()
            .id(id)
            .role(Role::Row)
            .flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .items_center()
            .border_b_1()
            .border_color(rgb(t.border))
            .py_2()
            .when_else(
                header,
                |d| d.bg(rgb(t.panel)).font_weight(FontWeight::SEMIBOLD),
                |d| {
                    d.aria_selected(selected)
                        .when(selected, |d| d.bg(rgb(t.selection)))
                        .when(!selected, |d| {
                            d.hover(move |s| s.bg(rgb(t.hover)))
                                .when(self.state == State::Hover, |d| d.bg(rgb(t.hover)))
                        })
                },
            )
            .children(cells.iter().enumerate().map(|(i, cell)| {
                let label = cell.label.to_owned();
                div()
                    .id(("cell", i))
                    .role(if header {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    })
                    .aria_label(label.clone())
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .items_center()
                    .gap_1()
                    .when(cell.numeric, |d| d.justify_end().font_features(tabular()))
                    .child(div().min_w_0().truncate().child(label))
                    .when(header && cell.sorted, |d| {
                        d.child(Icon::Down.glyph(t.ink).flex_none())
                    })
            }))
    }

    pub fn step(
        self,
        id: impl Into<ElementId>,
        item: ListItem<'_>,
        status: StepStatus,
        status_label: &str,
    ) -> Stateful<Div> {
        let t = self.theme;
        let selected = item.selected;
        let (icon, color) = match status {
            StepStatus::Idle => (Icon::Steps, t.muted),
            StepStatus::Queued => (Icon::Clock, t.muted),
            StepStatus::Running => (Icon::Refresh, t.ink),
            StepStatus::Succeeded => (Icon::Check, t.success),
            StepStatus::Failed => (Icon::Warning, t.danger),
            StepStatus::Stopped => (Icon::Stop, t.muted),
            StepStatus::Skipped => (Icon::Right, t.muted),
        };
        self.list_item(id, item)
            .min_h(px(62.))
            .px_3()
            .rounded(px(metrics::CARD_RADIUS))
            .bg(rgb(t.node))
            .border_2()
            .border_color(rgb(if selected { t.ink } else { t.node }))
            .when_else(selected, |d| d.shadow_lg(), |d| d.shadow_sm())
            .when(status != StepStatus::Idle, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(color))
                        .text_size(px(metrics::CAPTION))
                        .child(icon.glyph(color))
                        .child(status_label.to_owned()),
                )
            })
    }

    pub fn connector(self, family: Family) -> Div {
        div()
            .w(px(2.))
            .flex_none()
            .bg(rgb(self.theme.tone(family).ink))
    }
}
fn tabular() -> FontFeatures {
    static FEATURES: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

impl Parts<'_> {
    /// Uses the same scroll handle as the list, including keyboard reveals.
    pub fn scrollbar(self, id: ElementId, scroll: gpui::ScrollHandle) -> impl IntoElement + use<> {
        herogpui_components::scrollbar::Scrollbar::new(id, scroll)
            .track(px(8.))
            .inset(px(1.))
            .thumb_color(rgb(self.theme.muted))
            .auto_hide(false)
    }

    pub fn splitter(
        self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let t = self.theme;
        self.focus(
            div()
                .id(id)
                .group("splitter")
                .role(Role::Splitter)
                .aria_label(name)
                .aria_orientation(gpui::Orientation::Vertical)
                .focusable()
                .tab_stop(true)
                .cursor_col_resize()
                .w(px(8.))
                .h_full()
                .flex()
                .justify_center()
                .rounded(px(metrics::CHIP_RADIUS))
                .hover(move |s| s.bg(rgb(t.hover)))
                .child(
                    div()
                        .w(px(1.))
                        .h_full()
                        .bg(rgb(t.border))
                        .group_hover("splitter", move |s| s.bg(rgb(t.ink))),
                ),
        )
    }
}
