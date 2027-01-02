//! A role choice edits the existing role/name draft. Page suggestions come
//! solely from the document before this exact insertion gap.
use super::*;
use crate::ui::menu::{self, Choice};

const ROLES: &[(&str, Msg, Icon)] = &[
    ("heading", Msg::Source("Heading", "Tiêu đề"), Icon::Heading),
    ("link", Msg::Source("Link", "Liên kết"), Icon::Globe),
    (
        "button",
        Msg::Source("Button", "Nút"),
        Icon::ConfirmationMessage,
    ),
    ("table", Msg::Source("Table", "Bảng"), Icon::Table),
    (
        "textbox",
        Msg::Source("Field", "Ô nhập"),
        Icon::RequestInputForm,
    ),
    ("status", Msg::Source("Status", "Trạng thái"), Icon::Info),
    ("list", Msg::Source("List", "Danh sách"), Icon::List),
    ("", Msg::Source("Other", "Khác"), Icon::More),
];

pub(super) fn custom_role(current: &str) -> bool {
    current.is_empty() || !ROLES.iter().any(|(key, _, _)| *key == current)
}

impl BrowserTargetDraft {
    pub(in crate::studio::file_form) fn use_window(
        &self,
        draft: &Draft,
        slot: &lensweft_editor::InsertionSlot,
        session: &Id,
        w: &mut Window,
        c: &mut Context<Studio>,
    ) {
        let doc = draft.document();
        if !self.place_first
            || self.composing(c)
            || !slot.scope.is_empty()
            || slot.workflow != *doc.id()
            || slot.revision != doc.revision()
        {
            return;
        }
        let body = doc.body();
        let end = match &slot.left {
            None => 0,
            Some(left) => {
                let Some(i) = body.iter().position(|node| node.id() == left) else {
                    return;
                };
                i + 1
            }
        };
        if body.get(end).map(Node::id) != slot.right.as_ref() {
            return;
        }
        let mut website = "";
        let mut tab = session.as_str();
        for node in body[..end].iter().rev() {
            let Node::Action { action, .. } = node else {
                continue;
            };
            let Action::Catalog(a) = action else { continue };
            let inputs = &a.bindings().inputs;
            if !matches!(inputs.get("session"),Some(Input::Variable(id)) if id==session) {
                continue;
            }
            if action.id() == "browser.close" {
                break;
            }
            if action.id() == "browser.navigate"
                && let Some(Input::Text(url)) = inputs.get("url")
                && let Some(rest) = url.strip_prefix("https://")
            {
                website = &url[..8 + rest.split('/').next().unwrap_or_default().len()];
                break;
            }
            if let Some(Input::TargetRef(prior)) = inputs.get("target") {
                website = &prior.origin;
                tab = &prior.tab;
                break;
            }
        }
        let mut previous = self.suggestion.borrow_mut();
        for (input, old, new) in [
            (&self.origin, &previous.0, website),
            (&self.tab, &previous.1, tab),
        ] {
            if input.read(c).value() == old.as_str() {
                input.update(c, |i, c| i.restore_value(new, w, c));
            }
        }
        *previous = (website.into(), tab.into());
        self.website_only
            .set(self.origin.read(c).value().is_empty());
    }

    pub(super) fn role_card(
        &self,
        index: usize,
        locale: Locale,
        t: Theme,
        cx: &Context<Studio>,
    ) -> Div {
        let current = if self.custom_role.get() {
            ""
        } else {
            self.role.read(cx).value()
        };
        let chosen = ROLES
            .iter()
            .position(|(key, _, _)| *key == current)
            .unwrap_or(ROLES.len() - 1);
        let (_, label, icon) = ROLES[chosen];
        let focus = &self.role_choice;
        let trigger = button_base(t, "web-role")
            .track_focus(focus)
            .border_0()
            .pl(px(13.))
            .bg(rgb(t.panel))
            .debug_selector(|| "web-role-menu".into())
            .aria_label(locale.label(label))
            .gap_1()
            .h(px(26.))
            .child(locale.label(label))
            .child(Icon::Expanded.glyph(t.muted));
        let items = ROLES
            .iter()
            .enumerate()
            .map(|(i, (role, label, _))| {
                Some(Choice {
                    key: (*role).into(),
                    label: locale.label(*label).into(),
                    checked: i == chosen,
                })
            })
            .collect();
        let weak = cx.entity().downgrade();
        let toggle = weak.clone();
        let pin = focus.clone();
        let press = pin.clone();
        let menu = menu::choices_with_icons(
            "web-role-picker",
            (trigger, focus),
            gpui::Anchor::TopLeft,
            self.role_open.get(),
            items,
            |key| ROLES.iter().find(|(k, _, _)| *k == key).map(|r| r.2),
            move |open, _, c| {
                let _ = toggle.update(c, |s, c| {
                    if let Some((form, target)) = s.current_browser_target(index)
                        && target.role_choice == pin
                        && (!*open || !form.composing(c))
                    {
                        target.role_open.set(*open);
                        c.notify();
                    }
                });
            },
            move |key, w, c| {
                let _ = weak.update(c, |s, c| {
                    if let Some((form, target)) = s.current_browser_target(index)
                        && target.role_choice == press
                        && target.kind.get() == LocatorKind::RoleName
                        && !form.composing(c)
                        && ROLES.iter().any(|(role, _, _)| *role == key)
                    {
                        target.role_open.set(false);
                        target.custom_role.set(key.is_empty());
                        target.role.update(c, |i, c| i.restore_value(key, w, c));
                        if key.is_empty() {
                            w.focus(&target.role.focus_handle(c), c);
                        }
                        c.notify();
                    }
                });
            },
        );
        div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .pl_2()
            .child(
                icon.glyph(t.tone(crate::style::Family::File).ink)
                    .size(px(33.))
                    .flex_none(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .key_context(crate::ui::KIT_SURFACE)
                    .child(menu)
                    .when(self.custom_role.get(), |el| el.child(self.role.clone()))
                    .child(
                        div()
                            .debug_selector(|| "browser-target-name".into())
                            .child(self.name.clone()),
                    ),
            )
    }

    pub(in crate::studio::file_form) fn details(
        &self,
        form: &BindingForm,
        index: usize,
        locale: Locale,
        t: Theme,
        cx: &Context<Studio>,
    ) -> Div {
        let parts = Parts::new(t, Density::Compact);
        let expanded = self.scope_expanded(cx);
        let hint = locale.label(Msg::Source(
            "Use the same tab name for the same tab. Leave the frame blank for the whole page.",
            "Dùng cùng tên cho cùng một tab. Để trống khung nếu đọc cả trang.",
        ));
        let field = |input: &Entity<TextInput>, name: Msg| {
            div()
                .flex_1()
                .min_w_0()
                .relative()
                .children(form.exact_control_reveal(&input.focus_handle(cx)))
                .child(parts.caption(locale.label(name)))
                .child(input.clone())
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.scope_control(form, index, parts, locale, expanded, cx))
            .when(expanded || self.website_only.get(), |el| {
                el.child(field(&self.origin, Msg::Source("Website", "Trang web")))
            })
            .when(expanded, |el| {
                el.child(self.strategy_field(form, index, parts, locale, cx))
            })
            .when(expanded, |el| {
                el.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(field(&self.tab, Msg::Source("Tab", "Tab")))
                        .child(field(
                            &self.frame,
                            Msg::Source("Part of page (frame)", "Khung trong trang"),
                        ))
                        .child(
                            div()
                                .id("web-scope-info")
                                .role(Role::Label)
                                .aria_label(hint)
                                .tooltip(commands::tip(t, hint))
                                .child(Icon::Info.glyph(t.muted).size(px(14.))),
                        ),
                )
            })
    }
}
