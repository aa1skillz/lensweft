//! Offline authoring of a typed target. Page scope uses authored IDs.
use super::*;
use crate::ui::parts::{Density, Parts, Surface};
use gpui::AccessibleAction;
use lensweft_editor::{BrowserLocator, TargetRef};
use std::cell::Cell;

#[path = "browser_place.rs"]
mod place;
#[path = "browser_target_reuse.rs"]
mod reuse;

pub(super) use reuse::supported as supports_wait_target_reuse;

const FIND_BY: Msg = Msg::Source("Find by", "Tìm theo");
const ORIGIN: Msg = Msg::Source("HTTPS origin", "Nguồn HTTPS");
const TAB: Msg = Msg::Source("Tab ID", "ID tab");
const FRAME_ID: Msg = Msg::Source("Frame ID", "ID frame");
const FRAME: Msg = Msg::Source("Frame ID (optional)", "ID frame (tùy chọn)");
const TEST_ID: Msg = Msg::Source("Test ID value", "Giá trị Test ID");
const TEXT: Msg = Msg::Source("Exact text", "Văn bản chính xác");
const PAGE_SCOPE: Msg = Msg::Source("Page scope", "Phạm vi trang");
const TOP_LEVEL: Msg = Msg::Source("Top-level page", "Trang cấp cao nhất");
const ROLE: Msg = Msg::Source("Role", "Vai trò");
const NAME: Msg = Msg::Source("Accessible name", "Tên truy cập");
const ROLE_WIDTH: f32 = 104.;
const NAME_WIDTH: f32 = 176.;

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
            Self::RoleName => Msg::Source("What it is and its words", "Loại và chữ trên trang"),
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
    kind: Cell<LocatorKind>,
    text: Entity<TextInput>,
    pub(super) value: Entity<TextInput>,
    role: Entity<TextInput>,
    name: Entity<TextInput>,
    pub(super) strategy: FocusHandle,
    menu_focus: FocusHandle,
    cursor: Cell<Option<LocatorKind>>,
    scope_focus: FocusHandle,
    scope_expanded: Cell<Option<bool>>,
    reuse: Option<reuse::Reuse>,
    place_first: bool,
    role_choice: FocusHandle,
    role_open: Cell<bool>,
    custom_role: Cell<bool>,
    website_only: Cell<bool>,
    suggestion: RefCell<(String, String)>,
    _watches: Vec<gpui::Subscription>,
}

pub(super) struct BrowserTargetHeld {
    custom_role: bool,
    kind: LocatorKind,
    values: [String; 7],
}

impl BrowserTargetHeld {
    fn from_target(target: Option<&TargetRef>) -> Self {
        let mut values = <[String; 7]>::default();
        let kind = if let Some(target) = target {
            values[0].clone_from(&target.origin);
            values[1].clone_from(&target.tab);
            if let Some(frame) = &target.frame {
                values[2].clone_from(frame);
            }
            match &target.locator {
                BrowserLocator::TestId(value) => {
                    values[4].clone_from(value);
                    LocatorKind::TestId
                }
                BrowserLocator::Text(text) => {
                    values[3].clone_from(text);
                    LocatorKind::Text
                }
                BrowserLocator::RoleName { role, name } => {
                    values[5].clone_from(role);
                    values[6].clone_from(name);
                    LocatorKind::RoleName
                }
            }
        } else {
            LocatorKind::TestId
        };
        Self {
            custom_role: place::custom_role(&values[5]),
            kind,
            values,
        }
    }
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
        let BrowserTargetHeld {
            custom_role,
            kind,
            values: [origin, tab, frame, text, value, role, name],
        } = BrowserTargetHeld::from_target(target);
        let mut field = |value: &str, label: Msg, placeholder: Msg| {
            cx.new(|cx| {
                TextInput::new(theme, locale.label(placeholder), locale.label(label), cx)
                    .with_value(value)
                    .for_a_form(9.)
            })
        };
        let mut draft = Self {
            origin: field(
                &origin,
                ORIGIN,
                Msg::Source("https://example.com", "https://example.com"),
            ),
            tab: field(&tab, TAB, Msg::Source("e.g. main_tab", "VD main_tab")),
            frame: field(&frame, FRAME, TOP_LEVEL),
            kind: Cell::new(kind),
            text: field(
                &text,
                TEXT,
                Msg::Source("e.g. Invoice status", "VD Trạng thái hóa đơn"),
            ),
            value: field(
                &value,
                TEST_ID,
                Msg::Source("e.g. invoice-status", "VD invoice-status"),
            ),
            role: field(&role, ROLE, Msg::Source("e.g. button", "VD button")),
            name: cx.new(|cx| {
                TextInput::new(
                    theme,
                    locale.label(Msg::Source("Exact name", "Tên chính xác")),
                    locale.label(NAME),
                    cx,
                )
                .with_value(&name)
                .for_a_form(9.)
                .align_start_at_rest()
            }),
            strategy: cx.focus_handle().tab_stop(true),
            menu_focus: cx.focus_handle(),
            cursor: Cell::new(None),
            scope_focus: cx.focus_handle().tab_stop(true),
            scope_expanded: Cell::new(Some(true)),
            reuse: None,
            place_first: false,
            role_choice: cx.focus_handle().tab_stop(true),
            role_open: Cell::new(false),
            custom_role: Cell::new(custom_role),
            website_only: Cell::new(false),
            suggestion: RefCell::default(),
            _watches: Vec::new(),
        };
        draft._watches = draft
            .all_inputs()
            .into_iter()
            .map(|input| cx.observe(input, |_, _, cx| cx.notify()))
            .collect();
        draft
    }

    pub(super) fn enable_wait_reuse(
        &mut self,
        slot: Option<lensweft_editor::InsertionSlot>,
        cx: &App,
    ) {
        self.reuse = Some(reuse::Reuse::new(slot, cx));
    }

    pub(super) fn all_inputs(&self) -> [&Entity<TextInput>; 7] {
        [
            &self.origin,
            &self.tab,
            &self.frame,
            &self.text,
            &self.value,
            &self.role,
            &self.name,
        ]
    }

    pub(super) fn summarize_scope(&self) {
        self.scope_expanded.set(None);
    }

    fn scope_expanded(&self, cx: &App) -> bool {
        self.scope_expanded
            .get()
            .unwrap_or_else(|| self.scope_error(cx).is_some())
    }

    /// Everything that is written or chosen here, in one line.
    pub(super) fn said(&self, cx: &App) -> String {
        let held = self.held(cx);
        format!("{} {:?}", held.kind as u8, held.values)
    }

    pub(super) fn held(&self, cx: &App) -> BrowserTargetHeld {
        BrowserTargetHeld {
            custom_role: self.custom_role.get(),
            kind: self.kind.get(),
            values: self
                .all_inputs()
                .map(|input| input.read(cx).value().to_owned()),
        }
    }

    pub(super) fn differs(&self, held: &BrowserTargetHeld, cx: &App) -> bool {
        self.kind.get() != held.kind
            || self
                .all_inputs()
                .into_iter()
                .zip(&held.values)
                .any(|(input, text)| input.read(cx).value() != text)
    }

    pub(super) fn restore(&self, held: &BrowserTargetHeld, w: &mut Window, cx: &mut App) {
        for (input, text) in self.all_inputs().into_iter().zip(&held.values) {
            input.update(cx, |input, cx| input.restore_value(text, w, cx));
        }
        self.kind.set(held.kind);
        self.custom_role.set(held.custom_role);
        self.close_strategy(w, cx);
        if let Some(reuse) = &self.reuse {
            reuse.reset(w, cx);
        }
        self.summarize_scope();
    }

    fn match_inputs(&self) -> Vec<(&Entity<TextInput>, Msg, &'static str)> {
        match self.kind.get() {
            LocatorKind::TestId => vec![(&self.value, TEST_ID, "browser-target-test-id")],
            LocatorKind::RoleName => vec![
                (&self.role, ROLE, "browser-target-role"),
                (&self.name, NAME, "browser-target-name"),
            ],
            LocatorKind::Text => vec![(&self.text, TEXT, "browser-target-text")],
        }
    }

    fn close_strategy(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.cursor.take().is_none() {
            return false;
        }
        if self.menu_focus.is_focused(window) && self.strategy.is_rendered(window) {
            window.focus(&self.strategy, cx);
        }
        true
    }

    fn strategy_focus(&self) -> &FocusHandle {
        if self.cursor.get().is_some() {
            &self.menu_focus
        } else {
            &self.strategy
        }
    }

    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        self.reuse
            .iter()
            .filter(|reuse| reuse.visible.get())
            .map(|reuse| reuse.active_focus().clone())
            .chain((!self.place_first).then(|| self.strategy_focus().clone()))
            .chain(
                (self.place_first && self.kind.get() == LocatorKind::RoleName)
                    .then(|| self.role_choice.clone()),
            )
            .chain(
                self.match_inputs()
                    .into_iter()
                    .filter(|(input, _, _)| {
                        !self.place_first || *input != &self.role || self.custom_role.get()
                    })
                    .map(|(input, _, _)| input.focus_handle(cx)),
            )
            .chain(std::iter::once(self.scope_focus.clone()))
            .chain(
                (self.place_first && self.scope_expanded(cx))
                    .then(|| self.strategy_focus().clone()),
            )
            .chain(
                (self.website_only.get() && !self.scope_expanded(cx))
                    .then(|| self.origin.focus_handle(cx)),
            )
            .chain(
                self.scope_expanded(cx)
                    .then(|| {
                        [&self.origin, &self.tab, &self.frame].map(|input| input.focus_handle(cx))
                    })
                    .into_iter()
                    .flatten(),
            )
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
        for (input, _, _) in self.match_inputs() {
            if input.read(cx).value().is_empty() {
                if self.place_first && input == &self.name {
                    return Some((
                        input,
                        Msg::Source(
                            "Enter the words to read on the page.",
                            "Nhập chữ cần đọc trên trang.",
                        ),
                    ));
                }
                return Some((
                    input,
                    Msg::Source(
                        "Enter the exact value to match.",
                        "Nhập giá trị chính xác cần tìm.",
                    ),
                ));
            }
        }
        self.scope_error(cx)
    }

    fn scope_error(&self, cx: &App) -> Option<(&Entity<TextInput>, Msg)> {
        let (origin, tab, frame) = self.read_parts(cx);
        // Ask the model about the origin independently of the current match.
        if TargetRef::new(
            origin.to_owned(),
            "tab".into(),
            None,
            BrowserLocator::TestId("target".into()),
        )
        .is_none()
        {
            return Some((
                &self.origin,
                Msg::Source(
                    "Enter an HTTPS origin such as https://example.com.",
                    "Nhập nguồn HTTPS, ví dụ https://example.com.",
                ),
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
        if let Some((input, _)) = self.first_missing(cx) {
            if self.place_first && [&self.tab, &self.frame].contains(&input) {
                self.scope_expanded.set(Some(true));
            }
            return input.focus_handle(cx);
        }
        if self.parse(cx).is_err() {
            return self.match_inputs()[0].0.focus_handle(cx);
        }
        self.strategy.clone()
    }

    pub(super) fn parse(&self, cx: &App) -> Result<Input, Msg> {
        if let Some((_, message)) = self.first_missing(cx) {
            return Err(message);
        }
        let (origin, tab, frame) = self.read_parts(cx);
        let locator = match self.kind.get() {
            LocatorKind::TestId => BrowserLocator::TestId(self.value.read(cx).value().to_owned()),
            LocatorKind::Text => BrowserLocator::Text(self.text.read(cx).value().to_owned()),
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
            "Check the exact match values.",
            "Kiểm tra các giá trị cần tìm chính xác.",
        ))
    }

    pub(super) fn render(
        &self,
        studio: &Studio,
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
        let expanded = self.scope_expanded(cx);
        let page = self.place_first;
        let reuse = self.reuse.as_ref().and_then(|reuse| {
            let caption = if page {
                Some(reuse.caption(studio, form, self, locale, cx)?)
            } else {
                None
            };
            Some(reuse.render(caption, form, index, parts, locale, cx))
        });
        let match_width = match self.kind.get() {
            LocatorKind::RoleName => ROLE_WIDTH + NAME_WIDTH + 8.,
            _ => 192.,
        };
        div()
            .debug_selector(|| "browser-target-structured-controls".into())
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .children(reuse)
            .when_else(
                page,
                |group| group.child(self.place(form, index, parts, locale, cx)),
                |group| {
                    group.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap_2()
                            .child(
                                self.strategy_field(form, index, parts, locale, cx)
                                    .flex_basis(px(164.))
                                    .min_w(px(144.))
                                    .flex_grow_1(),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .flex_basis(px(match_width))
                                    .min_w(px(144.))
                                    .flex_grow(2.)
                                    .children(self.match_inputs().into_iter().map(
                                        |(input, caption, selector)| {
                                            let control = field(input, caption, selector);
                                            match selector {
                                                "browser-target-role" => {
                                                    control.flex_basis(px(ROLE_WIDTH)).flex_grow_1()
                                                }
                                                "browser-target-name" => {
                                                    control.flex_basis(px(NAME_WIDTH)).flex_grow_1()
                                                }
                                                _ => control.flex_1().min_w(px(112.)),
                                            }
                                        },
                                    )),
                            ),
                    )
                },
            )
            .when(!page, |group| {
                group.child(
                    div()
                        .id("browser-target-scope")
                        .role(Role::Group)
                        .aria_label(locale.label(PAGE_SCOPE))
                        .debug_selector(|| "browser-target-scope".into())
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .pt_1()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(self.scope_control(form, index, parts, locale, expanded, cx))
                        .when(expanded, |scope| {
                            scope
                                .gap_2()
                                .child(field(
                                    &self.origin,
                                    if page {
                                        Msg::Source("Website", "Trang web")
                                    } else {
                                        ORIGIN
                                    },
                                    "browser-target-origin",
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(
                                            field(
                                                &self.tab,
                                                if page {
                                                    Msg::Source("Tab name", "Tên tab")
                                                } else {
                                                    TAB
                                                },
                                                "browser-target-tab",
                                            )
                                            .flex_1()
                                            .min_w(px(112.)),
                                        )
                                        .child(
                                            field(&self.frame, FRAME, "browser-target-frame")
                                                .flex_1()
                                                .min_w(px(112.)),
                                        ),
                                )
                        }),
                )
            })
    }

    fn scope_control(
        &self,
        form: &BindingForm,
        index: usize,
        parts: Parts<'_>,
        locale: Locale,
        expanded: bool,
        cx: &Context<Studio>,
    ) -> Div {
        const SELECTOR: &str = "browser-target-scope-disclosure";
        let (origin, tab, frame) = self.read_parts(cx);
        let page = self.place_first;
        let label = locale.label(if page {
            Msg::Source("Page details", "Chi tiết trang")
        } else {
            PAGE_SCOPE
        });
        let origin = origin.to_owned();
        let scope = if frame.is_empty() {
            locale.label(TOP_LEVEL).to_owned()
        } else {
            format!("{} {frame}", locale.label(FRAME_ID))
        };
        let tab = format!("{} {tab}", locale.label(TAB));
        let description = format!("{} {origin}. {tab}. {scope}.", locale.label(ORIGIN));
        let focus = &self.scope_focus;
        let click = focus.clone();
        let key = focus.clone();
        let expand = focus.clone();
        let collapse = focus.clone();
        let weak = cx.entity().downgrade();
        let weak_collapse = weak.clone();
        let control = if page {
            parts
                .row(SELECTOR, label, true)
                .px_0()
                .aria_expanded(expanded)
                .child(div().flex_none().child(label))
        } else {
            parts.disclosure(SELECTOR, label, expanded)
        }
        .debug_selector(|| SELECTOR.into())
        .track_focus(focus)
        .when(!expanded, |control| {
            control
                .aria_description(description.clone())
                .tooltip(commands::tip(parts.theme, &description))
                .child(
                    div()
                        .debug_selector(|| "browser-target-scope-details".into())
                        .flex()
                        .flex_wrap()
                        .flex_1()
                        .min_w_0()
                        .gap_x_2()
                        .justify_end()
                        .child(parts.caption(origin).min_w_0().truncate())
                        .when(!page, |el| {
                            el.child(
                                parts
                                    .caption(format!("{tab} · {scope}"))
                                    .min_w_0()
                                    .truncate(),
                            )
                        }),
                )
        })
        .when(page, |el| {
            el.justify_between().child(
                if expanded {
                    Icon::Expanded
                } else {
                    Icon::Collapsed
                }
                .glyph(parts.theme.muted),
            )
        })
        .key_context("ActivateChoice")
        .on_click(cx.listener(move |s, _, w, c| {
            s.set_browser_scope(index, &click, !expanded, w, c);
        }))
        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
            c.stop_propagation();
            s.set_browser_scope(index, &key, !expanded, w, c);
        }))
        .on_a11y_action(AccessibleAction::Expand, move |_, w, c| {
            let _ = weak.update(c, |s, c| s.set_browser_scope(index, &expand, true, w, c));
        })
        .on_a11y_action(AccessibleAction::Collapse, move |_, w, c| {
            let _ = weak_collapse.update(c, |s, c| {
                s.set_browser_scope(index, &collapse, false, w, c);
            });
        });
        div()
            .relative()
            .min_w_0()
            .children(form.exact_control_reveal(focus))
            .child(control)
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
        let label = locale.label(if self.place_first {
            Msg::Source("How to find it", "Cách tìm")
        } else {
            FIND_BY
        });
        let selected = self.kind.get();
        let cursor = self.cursor.get();
        let focus = &self.strategy;
        let keyboard = focus.clone();
        let activate = focus.clone();
        let tab_out = focus.clone();
        let backtab_out = focus.clone();
        let click = focus.clone();
        let expand = focus.clone();
        let collapse = focus.clone();
        let studio = cx.entity().downgrade();
        let dismiss = studio.clone();
        let outside = focus.clone();
        let trigger = parts
            .choice_field(
                SELECT,
                label,
                locale.label(selected.label()),
                cursor.is_some(),
            )
            .debug_selector(|| SELECT.into())
            .h(px(36.))
            .track_focus(focus)
            .on_click(cx.listener(move |s, _, w, c| {
                s.set_browser_strategy(index, &click, StrategyAction::Toggle, w, c);
            }))
            .on_a11y_action(AccessibleAction::Expand, move |_, w, c| {
                let _ = studio.update(c, |s, c| {
                    s.set_browser_strategy(index, &expand, StrategyAction::Open, w, c);
                });
            })
            .on_a11y_action(AccessibleAction::Collapse, move |_, w, c| {
                let _ = dismiss.update(c, |s, c| {
                    s.set_browser_strategy(index, &collapse, StrategyAction::Close, w, c);
                });
            });
        div()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .children(form.control_reveal(self.strategy_focus(), None, px(4.)))
            .key_context("ActivateChoice")
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                let action = s
                    .current_browser_target(index)
                    .and_then(|(_, target)| target.cursor.get())
                    .map_or(StrategyAction::Open, StrategyAction::Pick);
                s.set_browser_strategy(index, &activate, action, w, c);
            }))
            .capture_key_down(cx.listener(move |s, event, w, c| {
                s.browser_strategy_key(index, &keyboard, event, w, c);
            }))
            .on_action(cx.listener(move |s, _: &Tab, w, c| {
                s.set_browser_strategy(index, &tab_out, StrategyAction::Close, w, c);
                c.propagate();
            }))
            .on_action(cx.listener(move |s, _: &BackTab, w, c| {
                s.set_browser_strategy(index, &backtab_out, StrategyAction::Close, w, c);
                c.propagate();
            }))
            .map(|group| {
                if self.place_first {
                    group.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(parts.caption(label))
                            .child(trigger.border_0().h(px(28.)).w(px(200.))),
                    )
                } else {
                    group
                        .child(div().text_size(px(metrics::CAPTION)).child(label))
                        .child(trigger)
                }
            })
            .when_some(cursor, |group, current| {
                group.child(
                    parts
                        .surface("browser-target-options", Surface::Menu, label)
                        .role(Role::ListBox)
                        .track_focus(&self.menu_focus)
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
                // Closing on press would move nearby controls before the click completes.
                group.on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, c| {
                        s.set_browser_strategy(index, &outside, StrategyAction::Close, w, c);
                    }),
                )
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
    pub(in crate::studio) fn browser_strategy_menu(&self) -> Option<(usize, &FocusHandle)> {
        let Phase::Bindings(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        form.rows.iter().enumerate().find_map(|(index, row)| {
            let target = row.browser_target.as_ref()?;
            target
                .cursor
                .get()
                .is_some()
                .then_some((index, &target.strategy))
                .or_else(|| {
                    let reuse = target.reuse.as_ref()?;
                    reuse.is_open().then_some((index, &reuse.trigger))
                })
        })
    }

    pub(in crate::studio) fn dismiss_browser_strategy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((index, focus)) = self.browser_strategy_menu() else {
            return false;
        };
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
        else {
            return false;
        };
        let Some(target) = form
            .rows
            .get(index)
            .and_then(|row| row.browser_target.as_ref())
        else {
            return false;
        };
        if form.composing(cx) {
            return false;
        }
        let closed = if &target.strategy == focus {
            target.close_strategy(window, cx)
        } else {
            target
                .reuse
                .as_ref()
                .is_some_and(|reuse| &reuse.trigger == focus && reuse.close(window, cx))
        };
        if closed {
            cx.notify();
        }
        closed
    }

    fn current_browser_target(&self, index: usize) -> Option<(&BindingForm, &BrowserTargetDraft)> {
        let Phase::Bindings(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        (!self.file_busy).then_some((form, form.rows.get(index)?.browser_target.as_ref()?))
    }

    fn set_browser_scope(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((form, target)) = self.current_browser_target(index) else {
            return;
        };
        if target.scope_focus != *focus || !focus.is_rendered(window) || form.composing(cx) {
            return;
        }
        if !expanded && let Some((invalid, _)) = target.scope_error(cx) {
            window.focus(&invalid.focus_handle(cx), cx);
            form.reveal_focus(window, cx);
        } else {
            target.scope_expanded.set(Some(expanded));
            target.website_only.set(false);
            window.focus(focus, cx);
        }
        cx.notify();
    }

    fn set_browser_strategy(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        action: StrategyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((form, target)) = self.current_browser_target(index) else {
            return;
        };
        if target.strategy != *focus || !focus.is_rendered(window) {
            return;
        }
        let current = target.cursor.get();
        if matches!(action, StrategyAction::Close)
            || matches!(action, StrategyAction::Toggle) && current.is_some()
        {
            if target.close_strategy(window, cx) {
                cx.notify();
            }
            return;
        }
        let next = match action {
            StrategyAction::Move(kind) if current.is_some() => Some(kind),
            StrategyAction::Pick(kind) if current.is_some() && !form.composing(cx) => {
                target.kind.set(kind);
                None
            }
            StrategyAction::Open | StrategyAction::Toggle if !form.composing(cx) => {
                Some(current.unwrap_or_else(|| target.kind.get()))
            }
            _ => return,
        };
        if current != next {
            if next.is_none() {
                target.close_strategy(window, cx);
            } else {
                target.cursor.set(next);
            }
            if current.is_none() {
                if let Some(reuse) = &target.reuse {
                    reuse.close(window, cx);
                }
                let active = target.strategy_focus();
                window.focus(active, cx);
                form.reveal_control.replace(Some(ControlRevealRequest {
                    focus: active.clone(),
                    token: Rc::new(()),
                }));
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
        if event.keystroke.modifiers != gpui::Modifiers::default() {
            return;
        }
        let Some((_, target)) = self.current_browser_target(index) else {
            return;
        };
        if target.strategy != *focus || !target.strategy_focus().is_focused(window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let action = match (target.cursor.get(), key) {
            (Some(kind), "up" | "down" | "home" | "end") => {
                StrategyAction::Move(kind.navigate(key))
            }
            (None, "up" | "down") => StrategyAction::Open,
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held || matches!(action, StrategyAction::Move(_)) {
            self.set_browser_strategy(index, focus, action, window, cx);
        }
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "browser_target_dismiss_test.rs"]
mod dismiss_test;

pub(super) fn page_form(entry: &Entry) -> bool {
    matches!(
        (entry.id, entry.version),
        (
            "browser.navigate"
                | "browser.get_text"
                | "browser.wait"
                | "browser.extract_table"
                | "browser.launch"
                | "browser.close",
            1
        )
    )
}

pub(super) fn prepare(
    form: &mut BindingForm,
    locale: Locale,
    window: &mut Window,
    cx: &mut Context<Studio>,
) {
    use crate::input::StageInk;
    let insert = !form.of_step();
    for row in &mut form.rows {
        if row.field.key == "url"
            && let Some(input) = &row.input
        {
            input.entity().update(cx, |input, _| {
                input.stage_ink(StageInk::WebAddress);
                input.say(
                    locale.label(Msg::Source("Address", "Địa chỉ")),
                    locale.label(Msg::Source("Enter a web address", "Nhập địa chỉ trang web")),
                );
            });
        }
        if let Some(target) = &mut row.browser_target {
            target.place_first = true;
            if insert {
                target.kind.set(LocatorKind::RoleName);
                target.custom_role.set(false);
                target.role.update(cx, |i, c| {
                    i.restore_value(
                        match form.entry.id {
                            "browser.extract_table" => "table",
                            "browser.wait" => "button",
                            _ => "heading",
                        },
                        window,
                        c,
                    )
                });
                target.website_only.set(false);
            }
            target
                .scope_expanded
                .set(Some(!insert && target.scope_error(cx).is_some()));
            for input in [&target.name, &target.value, &target.text] {
                input.update(cx, |input, _| input.stage_ink(StageInk::PageName));
            }
            target.tab.update(cx, |i, _| i.say("Tab", "Tab"));
            target.frame.update(cx, |i, _| {
                i.say(
                    locale.label(Msg::Source("Part of the page (frame)", "Khung trong trang")),
                    locale.label(Msg::Source("Whole page", "Cả trang")),
                )
            });
            target.role.update(cx, |input, _| {
                input.say(
                    locale.label(Msg::Source("Kind", "Loại")),
                    locale.label(Msg::Source(
                        "Kind · heading, link, button…",
                        "Loại · heading, link, button…",
                    )),
                );
                input.stage_ink(StageInk::Plain);
            });
            target.name.update(cx, |input, _| {
                input.say(
                    locale.label(NAME),
                    locale.label(Msg::Source("Words on the page", "Chữ trên trang")),
                )
            });
            if let Some(reuse) = &target.reuse {
                reuse.visible.set(false);
            }
        }
    }
}

pub(super) fn session(
    studio: &Studio,
    form: &BindingForm,
    index: usize,
    (locale, theme): (Locale, Theme),
    offered: Vec<(one_field::Picked, SharedString)>,
    cx: &Context<Studio>,
) -> Div {
    let row = &form.rows[index];
    let label = locale.label(Msg::Source("Browser", "Trình duyệt"));
    let value = stages::selected_label(studio, row).unwrap_or_else(|| {
        locale
            .label(Msg::Source("Choose a browser", "Chọn trình duyệt"))
            .to_owned()
    });
    let trigger = button_base(theme, ("web-window", index))
        .debug_selector(move || format!("r4-config-choice-{index}"))
        .track_focus(&row.focus)
        .aria_label(format!("{label} · {value}"))
        .border_0()
        .h_auto()
        .min_h(px(30.))
        .min_w_0()
        .gap_1()
        .child(field_anatomy::held(
            value,
            row.selected().map(|_| Scalar::BrowserSession),
            theme,
        ))
        .child(Icon::Expanded.glyph(theme.muted));
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .debug_selector(|| "web-window-row".into())
        .child(
            div()
                .text_color(rgb(theme.muted))
                .child(locale.label(Msg::Source("In", "Trong"))),
        )
        .child(
            div()
                .min_w_0()
                .child(studio.field_list(form, index, trigger, offered, cx)),
        )
}

impl BrowserTargetDraft {
    fn place(
        &self,
        form: &BindingForm,
        index: usize,
        parts: Parts<'_>,
        locale: Locale,
        cx: &Context<Studio>,
    ) -> Div {
        let theme = parts.theme;
        let hint = locale.label(Msg::Source(
            "Checked on the page when the workflow runs.",
            "Kiểm tra trên trang khi chạy quy trình.",
        ));
        let card = div()
            .flex()
            .flex_col()
            .rounded(px(metrics::CARD_RADIUS))
            .p_1()
            .min_w_0()
            .bg(rgb(theme.panel))
            .debug_selector(|| "web-place".into())
            .when_else(
                self.kind.get() == LocatorKind::RoleName,
                |card| card.child(self.role_card(index, locale, theme, cx)),
                |card| {
                    card.children(self.match_inputs().into_iter().map(|(input, _, selector)| {
                        div()
                            .relative()
                            .min_w_0()
                            .debug_selector(move || selector.into())
                            .children(form.exact_control_reveal(&input.focus_handle(cx)))
                            .child(input.clone())
                    }))
                },
            );
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(locale.label(match form.entry.id {
                        "browser.wait" => Msg::Source("What to wait for", "Đối tượng cần chờ"),
                        "browser.extract_table" => Msg::Source("Table to read", "Bảng cần đọc"),
                        _ => Msg::Source("What to read", "Nội dung cần đọc"),
                    }))
                    .child(
                        div()
                            .id("web-place-info")
                            .role(Role::Label)
                            .aria_label(hint)
                            .tooltip(commands::tip(theme, hint))
                            .child(Icon::Info.glyph(theme.muted).size(px(16.))),
                    ),
            )
            .child(card)
    }
}
