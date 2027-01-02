use std::rc::Rc;

use gpui::{
    AccessibleAction, Anchor, App, DismissEvent, Div, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement as _, Window, div,
};
use gpui_component::{Selectable, menu::PopupMenu, popover::Popover};

#[derive(gpui::Action, Clone, PartialEq)]
#[action(namespace = lensweft_menu, no_json)]
struct Choose(SharedString);

#[derive(IntoElement)]
struct Trigger(Stateful<Div>);

impl Selectable for Trigger {
    fn selected(self, open: bool) -> Self {
        Self(self.0.aria_expanded(open))
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl RenderOnce for Trigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

pub(crate) struct Choice {
    pub key: SharedString,
    pub label: SharedString,
    pub checked: bool,
}

/// Keep Studio's controlled open state and action callbacks around the Kit menu.
pub(crate) fn choices(
    id: impl Into<SharedString>,
    trigger: (Stateful<Div>, &FocusHandle),
    anchor: Anchor,
    open: bool,
    items: Vec<Option<Choice>>,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    choose: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Popover {
    choice_menu(
        id,
        trigger,
        anchor,
        open,
        (items, true),
        |_| None,
        change,
        choose,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn choices_with_icons(
    id: impl Into<SharedString>,
    trigger: (Stateful<Div>, &FocusHandle),
    anchor: Anchor,
    open: bool,
    items: Vec<Option<Choice>>,
    icon: fn(&str) -> Option<crate::style::Icon>,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    choose: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Popover {
    choice_menu(
        id,
        trigger,
        anchor,
        open,
        (items, true),
        icon,
        change,
        choose,
    )
}

/// Checked entries that can be switched independently.
pub(crate) fn toggles(
    id: impl Into<SharedString>,
    trigger: (Stateful<Div>, &FocusHandle),
    anchor: Anchor,
    open: bool,
    items: Vec<Option<Choice>>,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    choose: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Popover {
    choice_menu(
        id,
        trigger,
        anchor,
        open,
        (items, false),
        |_| None,
        change,
        choose,
    )
}

#[allow(clippy::too_many_arguments)]
fn choice_menu(
    id: impl Into<SharedString>,
    trigger: (Stateful<Div>, &FocusHandle),
    anchor: Anchor,
    open: bool,
    (items, single): (Vec<Option<Choice>>, bool),
    icon: fn(&str) -> Option<crate::style::Icon>,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    choose: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Popover {
    let (trigger, focus) = trigger;
    let focus = focus.clone();
    let id = id.into();
    let state_id: SharedString = format!("{id}-choices").into();
    let accessibility_id = id.clone();
    let change = Rc::new(change);
    let activate_trigger = change.clone();
    let trigger_focus = focus.clone();
    let trigger = trigger
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            window.focus(&trigger_focus, cx);
            activate_trigger(&!open, window, cx);
        })
        .on_action(move |action: &Choose, window, cx| {
            cx.stop_propagation();
            choose(&action.0, window, cx);
        });
    Popover::new(id)
        .appearance(false)
        .anchor(anchor)
        .open(open)
        .trigger(Trigger(trigger))
        .on_open_change(move |open, window, cx| change(open, window, cx))
        .content(move |_, window, cx| {
            let popover = cx.entity().downgrade();
            let menu = window.use_keyed_state(state_id.clone(), cx, |window, cx| {
                let select_first = window.last_input_was_keyboard()
                    && !items.iter().flatten().any(|item| item.checked);
                let menu = PopupMenu::build(window, cx, |menu, _, _| {
                    let menu = menu
                        .action_context(focus.clone())
                        .accessibility_id(accessibility_id.clone())
                        .scrollable(true);
                    items.iter().fold(
                        if single {
                            menu.single_selection()
                        } else {
                            menu
                        },
                        |menu, item| match item {
                            None => menu.separator(),
                            Some(choice) if icon(&choice.key).is_some() => menu.menu_with_icon(
                                choice.label.clone(),
                                gpui_component::Icon::empty()
                                    .path(icon(&choice.key).unwrap().asset()),
                                Box::new(Choose(choice.key.clone())),
                            ),
                            Some(Choice {
                                key,
                                label,
                                checked,
                            }) => menu.menu_with_check(
                                label.clone(),
                                *checked,
                                Box::new(Choose(key.clone())),
                            ),
                        },
                    )
                });
                let menu_focus = menu.focus_handle(cx);
                window.defer(cx, move |window, cx| {
                    window.focus(&menu_focus, cx);
                    if select_first {
                        // A keyboard-opened chooser without a current value
                        // starts on its first item. Pointer opens stay neutral.
                        if let Ok(first) = cx.build_action("ui::SelectFirst", None) {
                            menu_focus.dispatch_action(first.as_ref(), window, cx);
                        }
                    }
                });
                window
                    .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                        let _ = popover.update(cx, |state, cx| state.dismiss(window, cx));
                    })
                    .detach();
                menu
            });
            div()
                .debug_selector(|| "dropdown-menu".into())
                .key_context(super::KIT_SURFACE)
                .child(menu.read(cx).clone())
        })
}
