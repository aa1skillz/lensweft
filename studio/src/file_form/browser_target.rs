//! Offline authoring of a typed target. Page scope uses authored IDs.
use super::*;
use crate::ui::parts::{Density, Parts, Surface};
use gpui::AccessibleAction;
use lensweft_editor::{BrowserLocator, TargetRef};
use std::cell::Cell;

const FIND_BY: Msg = Msg::Source("Find by", "Tìm theo");
const ORIGIN: Msg = Msg::Source("HTTPS origin", "Nguồn HTTPS");
const TAB: Msg = Msg::Source("Tab ID", "ID tab");
const FRAME: Msg = Msg::Source("Frame ID", "ID frame");
const ROLE: Msg = Msg::Source("Role", "Vai trò");
const NAME: Msg = Msg::Source("Accessible name", "Tên truy cập");

#[derive(Clone, Copy, Eq, PartialEq)]
enum LocatorKind {
    TestId,
    RoleName,
    Text,
}

impl LocatorKind {
    const ALL: [Self; 3] = [Self::TestId, Self::RoleName, Self::Text];

    fn key(self) -> &'static str {
        match self {
            Self::TestId => "test_id",
            Self::RoleName => "role_name",
            Self::Text => "text",
        }
    }

    fn label(self) -> Msg {
        match self {
            Self::TestId => Msg::Source("Test ID", "Test ID"),
            Self::RoleName => Msg::Source("Role and name", "Vai trò và tên"),
            Self::Text => Msg::Source("Visible text", "Văn bản hiển thị"),
        }
    }

    fn navigate(self, key: &str) -> Self {
        let index = Self::ALL.iter().position(|&kind| kind == self).unwrap();
        match key {
            "home" => Self::TestId,
            "end" => Self::Text,
            "up" => Self::ALL[index.saturating_sub(1)],
            _ => Self::ALL[(index + 1).min(Self::ALL.len() - 1)],
        }
    }
}

pub(super) struct BrowserTargetDraft {
    pub(super) origin: Entity<TextInput>,
    pub(super) tab: Entity<TextInput>,
    pub(super) frame: Entity<TextInput>,
    // The held-value/reset machinery snapshots this stable key with the
    // other draft buffers. Only the strategy picker can write it.
    kind: Entity<TextInput>,
    pub(super) value: Entity<TextInput>,
    role: Entity<TextInput>,
    name: Entity<TextInput>,
    pub(super) strategy: FocusHandle,
    cursor: Cell<Option<LocatorKind>>,
    _watches: Vec<gpui::Subscription>,
}

impl BrowserTargetDraft {
    pub(super) fn new(
        prior: Option<&Input>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let target = match prior {
            Some(Input::TargetRef(target)) => Some(target),
            _ => None,
        };
        let (kind, value, role, name) = match target.map(|target| &target.locator) {
            Some(BrowserLocator::TestId(value)) => (LocatorKind::TestId, value.as_str(), "", ""),
            Some(BrowserLocator::Text(value)) => (LocatorKind::Text, value.as_str(), "", ""),
            Some(BrowserLocator::RoleName { role, name }) => {
                (LocatorKind::RoleName, "", role.as_str(), name.as_str())
            }
            None => (LocatorKind::TestId, "", "", ""),
        };
        let mut field = |value: &str, label: Msg, placeholder: Msg| {
            cx.new(|cx| {
                TextInput::new(theme, locale.label(placeholder), locale.label(label), cx)
                    .with_value(value)
                    .for_a_form(9.)
            })
        };
        let mut draft = Self {
            origin: field(
                target.map_or("", |target| &target.origin),
                ORIGIN,
                Msg::Source("https://example.com", "https://example.com"),
            ),
            tab: field(
                target.map_or("", |target| &target.tab),
                TAB,
                Msg::Source("e.g. main_tab", "VD main_tab"),
            ),
            frame: field(
                target
                    .and_then(|target| target.frame.as_deref())
                    .unwrap_or(""),
                FRAME,
                Msg::Source("Top-level page", "Trang cấp cao nhất"),
            ),
            kind: field(kind.key(), FIND_BY, FIND_BY),
            value: field(
                value,
                Msg::Source("Match value", "Giá trị cần tìm"),
                Msg::Source("Exact value", "Giá trị chính xác"),
            ),
            role: field(role, ROLE, Msg::Source("e.g. button", "VD button")),
            name: field(name, NAME, Msg::Source("Exact name", "Tên chính xác")),
            strategy: cx.focus_handle().tab_stop(true),
            cursor: Cell::new(None),
            _watches: Vec::new(),
        };
        draft._watches = draft
            .all_inputs()
            .into_iter()
            .map(|input| cx.observe(input, |_, _, cx| cx.notify()))
            .collect();
        draft
    }

    pub(super) fn all_inputs(&self) -> [&Entity<TextInput>; 7] {
        [
            &self.origin,
            &self.tab,
            &self.frame,
            &self.kind,
            &self.value,
            &self.role,
            &self.name,
        ]
    }

    fn selected(&self, cx: &App) -> LocatorKind {
        match self.kind.read(cx).value() {
            "role_name" => LocatorKind::RoleName,
            "text" => LocatorKind::Text,
            _ => LocatorKind::TestId,
        }
    }

    fn match_inputs(&self, cx: &App) -> Vec<(&Entity<TextInput>, Msg, &'static str)> {
        match self.selected(cx) {
            LocatorKind::TestId => vec![(
                &self.value,
                Msg::Source("Test ID value", "Giá trị Test ID"),
                "browser-target-test-id",
            )],
            LocatorKind::RoleName => vec![
                (&self.role, ROLE, "browser-target-role"),
                (&self.name, NAME, "browser-target-name"),
            ],
            LocatorKind::Text => vec![(
                &self.value,
                Msg::Source("Exact text", "Văn bản chính xác"),
                "browser-target-text",
            )],
        }
    }

    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        std::iter::once(self.strategy.clone())
            .chain(
                self.match_inputs(cx)
                    .into_iter()
                    .map(|(input, _, _)| input.focus_handle(cx)),
            )
            .chain([&self.origin, &self.tab, &self.frame].map(|input| input.focus_handle(cx)))
            .collect()
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.all_inputs()
            .iter()
            .any(|input| input.read(cx).is_composing())
    }

    fn read_parts<'a>(&self, cx: &'a App) -> (&'a str, &'a str, &'a str) {
        (
            self.origin.read(cx).value(),
            self.tab.read(cx).value(),
            self.frame.read(cx).value(),
        )
    }

    fn first_missing<'a>(&'a self, cx: &App) -> Option<(&'a Entity<TextInput>, Msg)> {
        for (input, _, _) in self.match_inputs(cx) {
            if input.read(cx).value().is_empty() {
                return Some((
                    input,
                    Msg::Source(
                        "Enter the exact value to match.",
                        "Nhập giá trị chính xác cần tìm.",
                    ),
                ));
            }
        }
        let (origin, tab, frame) = self.read_parts(cx);
        if origin.is_empty() {
            return Some((
                &self.origin,
                Msg::Source("Enter an HTTPS origin.", "Nhập nguồn HTTPS."),
            ));
        }
        if Id::new(tab).is_err() {
            return Some((
                &self.tab,
                Msg::Source(
                    "Tab ID must start with a letter. Use letters, digits, _ or -.",
                    "ID tab phải bắt đầu bằng chữ cái. Dùng chữ cái, số, _ hoặc -.",
                ),
            ));
        }
        if !frame.is_empty() && (Id::new(frame).is_err() || frame == tab) {
            return Some((
                &self.frame,
                Msg::Source(
                    "Use a valid Frame ID different from the Tab ID, or leave it empty.",
                    "Dùng ID frame hợp lệ khác ID tab hoặc để trống.",
                ),
            ));
        }
        None
    }

    pub(super) fn refused_focus(&self, cx: &App) -> FocusHandle {
        self.first_missing(cx)
            .map_or(&self.origin, |(input, _)| input)
            .focus_handle(cx)
    }

    pub(super) fn parse(&self, cx: &App) -> Result<Input, Msg> {
        if let Some((_, message)) = self.first_missing(cx) {
            return Err(message);
        }
        let (origin, tab, frame) = self.read_parts(cx);
        let locator = match self.selected(cx) {
            LocatorKind::TestId => BrowserLocator::TestId(self.value.read(cx).value().to_owned()),
            LocatorKind::Text => BrowserLocator::Text(self.value.read(cx).value().to_owned()),
            LocatorKind::RoleName => BrowserLocator::RoleName {
                role: self.role.read(cx).value().to_owned(),
                name: self.name.read(cx).value().to_owned(),
            },
        };
        TargetRef::new(
            origin.to_owned(),
            tab.to_owned(),
            (!frame.is_empty()).then(|| frame.to_owned()),
            locator,
        )
        .map(Input::TargetRef)
        .ok_or(Msg::Source(
            "Check the HTTPS origin and the exact match values.",
            "Kiểm tra nguồn HTTPS và các giá trị cần tìm chính xác.",
        ))
    }

    pub(super) fn render(
        &self,
        form: &BindingForm,
        index: usize,
        locale: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Div {
        let parts = Parts::new(theme, Density::Compact);
        let field = |control: &Entity<TextInput>, caption: Msg, selector: &'static str| {
            div()
                .relative()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .debug_selector(move || selector.into())
                .children(form.exact_control_reveal(&control.focus_handle(cx)))
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .child(locale.label(caption)),
                )
                .child(control.clone())
        };
        let scope = locale.label(Msg::Source("Page scope", "Phạm vi trang"));
        div()
            .debug_selector(|| "browser-target-structured-controls".into())
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .child(self.strategy_field(form, index, parts, locale, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(self.match_inputs(cx).into_iter().map(
                        |(input, caption, selector)| {
                            field(input, caption, selector).flex_1().min_w(px(112.))
                        },
                    )),
            )
            .child(
                div()
                    .id("browser-target-scope")
                    .role(Role::Group)
                    .aria_label(scope)
                    .debug_selector(|| "browser-target-scope".into())
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(parts.caption(scope).font_weight(FontWeight::SEMIBOLD))
                    .child(field(&self.origin, ORIGIN, "browser-target-origin"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                field(&self.tab, TAB, "browser-target-tab")
                                    .flex_1()
                                    .min_w(px(112.)),
                            )
                            .child(
                                field(
                                    &self.frame,
                                    Msg::Source("Frame ID (optional)", "ID frame (tùy chọn)"),
                                    "browser-target-frame",
                                )
                                .flex_1()
                                .min_w(px(112.)),
                            ),
                    ),
            )
    }

    fn strategy_field(
        &self,
        form: &BindingForm,
        index: usize,
        parts: Parts<'_>,
        locale: Locale,
        cx: &Context<Studio>,
    ) -> Div {
        const SELECT: &str = "browser-target-find-by";
        let theme = parts.theme;
        let label = locale.label(FIND_BY);
        let selected = self.selected(cx);
        let cursor = self.cursor.get();
        let focus = &self.strategy;
        let keyboard = focus.clone();
        let tab_out = focus.clone();
        let backtab_out = focus.clone();
        let click = focus.clone();
        let ax_focus = focus.clone();
        let studio = cx.entity().downgrade();
        let outside = focus.clone();
        let trigger = parts
            .choice_field(
                SELECT,
                label,
                locale.label(selected.label()),
                cursor.is_some(),
            )
            .debug_selector(|| SELECT.into())
            .track_focus(focus)
            .capture_key_down(cx.listener(move |studio, event, w, c| {
                studio.browser_strategy_key(index, &keyboard, event, w, c);
            }))
            .on_action(cx.listener(move |s, _: &Tab, w, c| {
                s.set_browser_strategy(index, &tab_out, StrategyAction::Close, w, c);
                c.propagate();
            }))
            .on_action(cx.listener(move |s, _: &BackTab, w, c| {
                s.set_browser_strategy(index, &backtab_out, StrategyAction::Close, w, c);
                c.propagate();
            }))
            .on_click(cx.listener(move |s, _, w, c| {
                s.set_browser_strategy(index, &click, StrategyAction::Toggle, w, c);
            }))
            .on_a11y_action(
                if cursor.is_some() {
                    AccessibleAction::Collapse
                } else {
                    AccessibleAction::Expand
                },
                move |_, w, c| {
                    let _ = studio.update(c, |s, c| {
                        let action = if cursor.is_some() {
                            StrategyAction::Close
                        } else {
                            StrategyAction::Open
                        };
                        s.set_browser_strategy(index, &ax_focus, action, w, c);
                    });
                },
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .children(form.control_reveal(focus, None, px(4.)))
            .child(div().text_size(px(metrics::CAPTION)).child(label))
            .child(trigger)
            .when_some(cursor, |group, current| {
                group.child(
                    parts
                        .surface("browser-target-options", Surface::Menu, label)
                        .role(Role::ListBox)
                        .aria_size_of_set(LocatorKind::ALL.len())
                        .debug_selector(|| "browser-target-options".into())
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .p_1()
                        .border_1()
                        .border_color(rgb(theme.border))
                        .children(LocatorKind::ALL.into_iter().enumerate().map(
                            |(position, kind)| {
                                let id = format!("browser-target-option-{}", kind.key());
                                let option_focus = focus.clone();
                                let words = locale.label(kind.label());
                                div()
                                    .id(id)
                                    .debug_selector(move || {
                                        format!("browser-target-option-{}", kind.key())
                                    })
                                    .role(Role::ListBoxOption)
                                    .aria_label(words)
                                    .aria_selected(selected == kind)
                                    .aria_position_in_set(position)
                                    .flex()
                                    .items_center()
                                    .min_h(px(metrics::BUTTON))
                                    .gap_2()
                                    .px_2()
                                    .rounded(px(metrics::CONTROL_RADIUS))
                                    .child(
                                        div()
                                            .w(px(16.))
                                            .flex_none()
                                            .child(library::check(theme, selected == kind)),
                                    )
                                    .child(div().min_w_0().child(words))
                                    .when(current == kind, |row| {
                                        row.aria_active_descendant().bg(rgb(theme.selection))
                                    })
                                    .hover(move |style| style.bg(rgb(theme.hover)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.set_browser_strategy(
                                            index,
                                            &option_focus,
                                            StrategyAction::Pick(kind),
                                            w,
                                            c,
                                        );
                                    }))
                            },
                        )),
                )
            })
            .when(cursor.is_some(), |group| {
                group.on_mouse_down_out(cx.listener(move |s, _, w, c| {
                    s.set_browser_strategy(index, &outside, StrategyAction::Close, w, c);
                }))
            })
    }
}

#[derive(Clone, Copy)]
enum StrategyAction {
    Open,
    Close,
    Toggle,
    Move(LocatorKind),
    Pick(LocatorKind),
}

impl Studio {
    fn current_browser_strategy(
        &self,
        index: usize,
        focus: &FocusHandle,
        window: &Window,
    ) -> Option<(&BindingForm, &BrowserTargetDraft)> {
        let Phase::Bindings(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        let target = form.rows.get(index)?.browser_target.as_ref()?;
        (!self.file_busy && target.strategy == *focus && focus.is_rendered(window))
            .then_some((form, target))
    }

    fn set_browser_strategy(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        action: StrategyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((form, target)) = self.current_browser_strategy(index, focus, window) else {
            return;
        };
        let current = target.cursor.get();
        let next = match action {
            StrategyAction::Close => None,
            StrategyAction::Toggle if current.is_some() => None,
            StrategyAction::Move(kind) if current.is_some() => Some(kind),
            StrategyAction::Pick(kind) if current.is_some() && !form.composing(cx) => {
                target
                    .kind
                    .update(cx, |input, cx| input.restore_value(kind.key(), window, cx));
                None
            }
            StrategyAction::Open | StrategyAction::Toggle if !form.composing(cx) => {
                Some(current.unwrap_or_else(|| target.selected(cx)))
            }
            _ => return,
        };
        if !matches!(action, StrategyAction::Close) {
            window.focus(focus, cx);
        }
        if current != next {
            target.cursor.set(next);
            if focus.is_focused(window) {
                form.reveal_focus(window, cx);
            }
            cx.notify();
        }
    }

    fn browser_strategy_key(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !focus.is_focused(window) || event.keystroke.modifiers != gpui::Modifiers::default() {
            return;
        }
        let Some((_, target)) = self.current_browser_strategy(index, focus, window) else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let action = match (target.cursor.get(), key) {
            (Some(kind), "enter" | "space") => StrategyAction::Pick(kind),
            (Some(_), "escape") => StrategyAction::Close,
            (Some(kind), "up" | "down" | "home" | "end") => {
                StrategyAction::Move(kind.navigate(key))
            }
            (None, "enter" | "space" | "up" | "down") => StrategyAction::Open,
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held || matches!(action, StrategyAction::Move(_)) {
            self.set_browser_strategy(index, focus, action, window, cx);
        }
    }
}
