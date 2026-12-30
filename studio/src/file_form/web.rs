//! One typed edit for the HTTP GET profile. The connection field holds IDs only.
use super::*;
use lensweft_connections::{ConnectionId, Host, SavedConnection};
use lensweft_editor::{InsertionSlot, PriorTextTarget};

const ANONYMOUS: Msg = Msg::Source("No connection", "Không dùng kết nối");
const MANAGE: Msg = Msg::Source("Manage connections", "Quản lý kết nối");
const BAD_HOST: Msg = Msg::Source(
    "Enter a server name such as service.example.invalid.",
    "Nhập tên máy chủ, ví dụ service.example.invalid.",
);
const BAD_PATH: Msg = Msg::Source(
    "Enter a path beginning with / or choose preceding Text data.",
    "Nhập đường dẫn bắt đầu bằng / hoặc chọn dữ liệu Text có trước.",
);
const BAD_TIMEOUT: Msg = Msg::Source(
    "Enter a timeout from 1 to 300 whole seconds.",
    "Nhập thời gian chờ từ 1 đến 300 giây nguyên.",
);
const BAD_CONNECTION: Msg = Msg::Source(
    "Choose a saved connection for this server, or choose No connection.",
    "Chọn kết nối đã lưu cho máy chủ này hoặc chọn Không dùng kết nối.",
);

pub(super) fn field(field: &Field, key: &str) -> bool {
    field.key == key
        && crate::catalog::http_fields()
            .iter()
            .any(|f| std::ptr::eq(f, field))
}

pub(super) struct ConnectionField {
    saved: Vec<SavedConnection>,
    missing: Option<ConnectionId>,
    manage: Option<FocusHandle>,
}

impl ConnectionField {
    fn refresh(&mut self, selected: Option<ConnectionId>, saved: &[SavedConnection]) -> usize {
        self.saved = saved.to_vec();
        self.missing = None;
        let Some(id) = selected else { return 0 };
        if let Some(position) = self
            .saved
            .iter()
            .position(|entry| entry.connection().id() == &id)
        {
            position + 1
        } else {
            self.missing = Some(id);
            self.saved.len() + 1
        }
    }

    pub(super) fn selected(&self, index: usize) -> Option<&ConnectionId> {
        let pos = index.checked_sub(1)?;
        self.saved
            .get(pos)
            .map(|entry| entry.connection().id())
            .or(self.missing.as_ref())
    }

    fn label(&self, index: usize, locale: Locale) -> String {
        if index == 0 {
            locale.label(ANONYMOUS).into()
        } else if let Some(entry) = self.saved.get(index - 1) {
            format!("{} · {}", entry.name(), entry.connection().host())
        } else {
            locale
                .label(Msg::Source(
                    "Missing saved connection",
                    "Thiếu kết nối đã lưu",
                ))
                .into()
        }
    }

    pub(super) fn controls(&self, row: &Row) -> impl Iterator<Item = FocusHandle> {
        std::iter::once(row.focus.clone()).chain(self.manage.clone())
    }
}

pub(super) struct RowSettings<'a> {
    pub draft: &'a Draft,
    pub slot: &'a InsertionSlot,
    pub vars: &'a [Variable],
    pub current: Option<&'a Bindings>,
    pub can_manage: bool,
}

pub(super) fn configure(
    row: &mut Row,
    settings: RowSettings<'_>,
    catalog: Option<&[SavedConnection]>,
    cx: &mut Context<Studio>,
) {
    let RowSettings {
        draft,
        slot,
        vars,
        current,
        can_manage,
    } = settings;
    let value = current.and_then(|saved| saved.inputs.get(row.field.key));
    match row.field.key {
        "connection" => {
            row.choices.clear();
            row.input = None;
            let mut field = ConnectionField {
                saved: Vec::new(),
                missing: None,
                manage: can_manage.then(|| cx.focus_handle().tab_stop(true)),
            };
            let selected = match value {
                Some(Input::Text(id)) => ConnectionId::new(id),
                _ => None,
            };
            row.index = field.refresh(selected, catalog.unwrap_or_default());
            row.web_connection = Some(field);
        }
        "path" => {
            let target = if let Some(node) = current.and_then(|_| draft.selected_node()) {
                PriorTextTarget::Saved {
                    workflow: draft.document().id(),
                    revision: draft.document().revision(),
                    node: node.id(),
                }
            } else {
                PriorTextTarget::Insert(slot)
            };
            let sources = draft
                .editor()
                .prior_produced_text_sources(
                    target,
                    lensweft_catalog::HTTP_REQUEST_ID,
                    lensweft_catalog::HTTP_GET_VERSION,
                    row.field,
                    current.and_then(|saved| saved.outputs.get("text")),
                )
                .unwrap_or_default();
            row.choices.retain(|(id, _)| {
                sources.contains(&id)
                    || vars
                        .iter()
                        .any(|var| &var.id == id && var.scope == Scope::Input)
                    || matches!(value, Some(Input::Variable(incumbent)) if incumbent == id)
            });
            row.index = row
                .choices
                .iter()
                .position(
                    |(id, _)| matches!(value, Some(Input::Variable(incumbent)) if incumbent == id),
                )
                .map_or(0, |pos| pos + 1);
            ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
        }
        "text" => {}
        _ => {
            row.choices.clear();
            row.index = 0;
        }
    }
}

impl BindingForm {
    pub(super) fn apply_http(
        &self,
        draft: &mut Draft,
        target: &Target,
        session: &Rc<()>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        let stale = locale.label(Msg::FormStale);
        if self
            .inert_insert_pin
            .as_ref()
            .is_none_or(|pin| !pin.matches_draft(session, draft))
        {
            return Err(stale);
        }
        let [server, _, connection, _, output] = self.rows.as_slice() else {
            return Err(stale);
        };
        let mut bindings = Bindings::default();
        for (index, row) in self.rows.iter().enumerate() {
            let change = self
                .checked_change(index, locale, window, cx)
                .map_err(|err| match row.field.key {
                    "host" => locale.label(BAD_HOST),
                    "path" => locale.label(BAD_PATH),
                    "timeout" => locale.label(BAD_TIMEOUT),
                    _ => err,
                })?;
            let validate = |message, window: &mut Window, cx: &mut Context<Studio>| {
                self.focus_refused_row(index, window, cx);
                locale.label(message)
            };
            match change {
                Change::Input {
                    key,
                    value: Some(value),
                } => {
                    let value = match (row.field.key, value) {
                        ("host", Input::Text(value)) => Input::Text(
                            Host::read(value.trim())
                                .ok_or_else(|| validate(BAD_HOST, window, cx))?
                                .to_string(),
                        ),
                        ("path", Input::Text(value)) => {
                            let host = match bindings.inputs.get(server.field.key) {
                                Some(Input::Text(host)) => Host::read(host).ok_or(stale)?,
                                _ => return Err(stale),
                            };
                            lensweft_runtime::runtime_v1::web_address(&host, &value)
                                .ok_or_else(|| validate(BAD_PATH, window, cx))?;
                            Input::Text(value)
                        }
                        ("connection", Input::Text(value)) => {
                            let field = connection.web_connection.as_ref().ok_or(stale)?;
                            let host = bindings.inputs.get(server.field.key);
                            let matches = field.saved.iter().any(|saved| {
                                saved.connection().id().as_str() == value
                                    && matches!(host, Some(Input::Text(host)) if saved.connection().host().to_string() == *host)
                            });
                            // An imported credential ID can be inspected and retained on Linux.
                            if !matches && (cfg!(windows) || field.missing.is_none()) {
                                return Err(validate(BAD_CONNECTION, window, cx));
                            }
                            Input::Text(value)
                        }
                        ("timeout", Input::Integer(value)) if !(1..=300).contains(&value) => {
                            return Err(validate(BAD_TIMEOUT, window, cx));
                        }
                        (_, value) => value,
                    };
                    bindings.inputs.insert(key, value);
                }
                Change::Output {
                    key,
                    value: Some(value),
                } => {
                    bindings.outputs.insert(key, value);
                }
                _ => {}
            }
        }
        let action = Action::catalog(self.entry.id, self.entry.version, bindings)
            .map_err(|_| locale.label(Msg::BindingUnavailable))?;
        if let Some(edit) = &self.edit {
            let Action::Catalog(node) = action else {
                return Err(stale);
            };
            return draft
                .set_saved_step(edit, lensweft_editor::Binding::Catalog(node))
                .map_err(|msg| locale.label(msg));
        }
        if let Some(local) = output.active_local() {
            let variable = Variable {
                name: local.name.read(cx).value().trim().into(),
                ..local.declaration.clone()
            };
            draft
                .insert_action_with_local(target, action, variable)
                .map_err(|_| {
                    window.focus(&local.name.focus_handle(cx), cx);
                    self.reveal_focus(window, cx);
                    locale.label(Msg::BindingUnavailable)
                })?;
        } else {
            draft
                .insert_action(target, action)
                .map_err(|_| locale.label(Msg::BindingUnavailable))?;
        }
        Ok(true)
    }
}

impl Studio {
    pub(super) fn web_connection_summary(&self, bindings: &Bindings) -> String {
        let Some(Input::Text(id)) = bindings.inputs.get("connection") else {
            return self.locale.label(ANONYMOUS).into();
        };
        self.saved_web_connections()
            .ok()
            .and_then(|saved| {
                saved
                    .into_iter()
                    .find(|entry| entry.connection().id().as_str() == id)
                    .map(|entry| entry.name().to_owned())
            })
            .unwrap_or_else(|| {
                self.locale
                    .label(Msg::Source(
                        "Missing saved connection",
                        "Thiếu kết nối đã lưu",
                    ))
                    .into()
            })
    }

    pub(super) fn web_connection_field(
        &self,
        index: usize,
        row: &Row,
        field: &ConnectionField,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::ui::parts::{Button, Density, Parts};
        let parts = Parts::new(theme, Density::Comfortable);
        let title = form_label(
            crate::catalog::registered_entry(
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_GET_VERSION,
            )
            .expect("HTTP GET registered"),
            row.field,
            self.locale,
        );
        let caption = field.label(row.index, self.locale);
        let choose = row.focus.clone();
        let choose_click = choose.clone();
        let mut controls = div().flex().flex_wrap().gap_2().items_center().child(
            parts
                .choice_field("http-connection-choice", title, caption, false)
                .track_focus(&choose)
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                    this.cycle_web_connection(index, &choose, w, c)
                }))
                .on_click(cx.listener(move |this, _, w, c| {
                    this.cycle_web_connection(index, &choose_click, w, c)
                })),
        );
        if let Some(focus) = &field.manage {
            let label = self.locale.label(MANAGE);
            let focus = focus.clone();
            let click = focus.clone();
            controls = controls.child(
                parts
                    .action("http-manage-connections", Button::Secondary, label)
                    .track_focus(&focus)
                    .key_context("ActivateChoice")
                    .child(label)
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                        this.manage_web_connections(&focus, w, c)
                    }))
                    .on_click(
                        cx.listener(move |this, _, w, c| this.manage_web_connections(&click, w, c)),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(title)
            .child(controls)
            .into_any_element()
    }

    fn cycle_web_connection(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || !focus.is_rendered(window) {
            return;
        }
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        let Some(row) = form.rows.get_mut(index).filter(|row| &row.focus == focus) else {
            return;
        };
        let Some(field) = &row.web_connection else {
            return;
        };
        row.index =
            (row.index + 1) % (1 + field.saved.len() + usize::from(field.missing.is_some()));
        picker.error = None;
        window.focus(focus, cx);
        cx.notify();
    }

    pub(in crate::studio) fn refresh_web_connection_choices(&mut self, saved: &[SavedConnection]) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        for row in &mut form.rows {
            if let Some(field) = &mut row.web_connection {
                let selected = field.selected(row.index).cloned();
                row.index = field.refresh(selected, saved);
            }
        }
    }
}
