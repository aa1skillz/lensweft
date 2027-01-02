//! One typed edit for the HTTP GET profile. The connection field holds IDs only.
use super::*;
use lensweft_connections::{ConnectionId, Host, SavedConnection};
use lensweft_editor::{InsertionSlot, PriorTextTarget};

#[path = "web/table.rs"]
mod table;
pub(super) use table::Form as ProjectionForm;

const ANONYMOUS: Msg = Msg::Source("No connection", "Không dùng kết nối");
const MANAGE: Msg = Msg::Source("Manage connections", "Quản lý kết nối");
const BAD_HOST: Msg = Msg::Source(
    "Enter a server name such as api.example.com.",
    "Nhập tên máy chủ, ví dụ api.example.com.",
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
        && [
            lensweft_catalog::HTTP_GET_VERSION,
            lensweft_catalog::HTTP_TABLE_VERSION,
        ]
        .into_iter()
        .flat_map(crate::catalog::http_fields)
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
    pub entry: &'static Entry,
    pub theme: Theme,
    pub locale: Locale,
    pub can_manage: bool,
}

pub(super) fn configure(
    row: &mut Row,
    settings: RowSettings<'_>,
    catalog: &[SavedConnection],
    cx: &mut Context<Studio>,
) {
    let RowSettings {
        draft,
        slot,
        vars,
        current,
        entry,
        theme,
        locale,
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
            row.index = field.refresh(selected, catalog);
            row.web_connection = Some(field);
        }
        "host" => {
            row.choices.clear();
            row.index = 0;
            if let Some(input) = row.literal() {
                input.update(cx, |i, _| i.stage_ink(crate::input::StageInk::Plain));
            }
        }
        "path" => {
            if let Some(input) = row.literal() {
                input.update(cx, |i, _| i.stage_ink(crate::input::StageInk::PageName));
            }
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
                    entry.version,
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
        "text" | "table" => {}
        "projection" => {
            row.choices.clear();
            row.input = None;
            row.projection = Some(table::Form::new(value, theme, locale, cx));
        }
        _ => {
            row.choices.clear();
            row.index = 0;
        }
    }
}

impl BindingForm {
    pub(super) fn one_address(&self) -> bool {
        self.entry.http_get()
            && self
                .rows
                .iter()
                .any(|r| r.field.key == "path" && r.choices.is_empty() && r.literal().is_some())
    }

    pub(super) fn prepare_address(
        &mut self,
        locale: Locale,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        if !self.entry.http_get() {
            return;
        }
        for projection in self.rows.iter_mut().filter_map(|r| r.projection.as_mut()) {
            projection.track_sample(w, cx);
        }
        let path = self
            .rows
            .iter()
            .find(|r| r.field.key == "path")
            .and_then(Row::literal);
        for row in &self.rows {
            let Some(input) = row.literal() else { continue };
            if row.field.key == "host" && self.one_address() {
                let host = input.read(cx).value();
                let address = format!("https://{host}{}", path.map_or("", |p| p.read(cx).value()));
                let saved = !host.is_empty();
                input.update(cx, |i, c| {
                    if saved {
                        i.restore_value(&address, w, c);
                    }
                    i.stage_ink(crate::input::StageInk::WebAddress);
                    i.say(
                        locale.label(Msg::Source("Address", "Địa chỉ")),
                        "https://orders.example/v1/orders",
                    );
                });
            } else if row.field.key == "timeout" {
                input.update(cx, |i, _| {
                    i.stage_ink(crate::input::StageInk::Plain);
                    i.say(
                        locale.label(Msg::Source("Give up after (seconds)", "Dừng sau (giây)")),
                        "30",
                    );
                });
            }
        }
    }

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
        let server = self
            .rows
            .iter()
            .find(|r| r.field.key == "host")
            .ok_or(stale)?;
        let connection = self
            .rows
            .iter()
            .find(|r| r.field.key == "connection")
            .ok_or(stale)?;
        let mut bindings = Bindings::default();
        for (index, row) in self.rows.iter().enumerate() {
            let joined = self.one_address() && matches!(row.field.key, "host" | "path");
            let change = if joined {
                let raw = server.literal().ok_or(stale)?.read(cx).value().trim();
                let Some((host, path)) =
                    raw.strip_prefix("https://").and_then(|s| s.split_once('/'))
                else {
                    self.focus_refused_row(0, window, cx);
                    return Err(locale.label(Msg::Source(
                        "Enter a full address, such as https://orders.example/v1/orders.",
                        "Nhập địa chỉ đầy đủ, ví dụ https://orders.example/v1/orders.",
                    )));
                };
                let text = if row.field.key == "host" {
                    host.to_owned()
                } else {
                    format!("/{path}")
                };
                Change::Input {
                    key: row.field.key.into(),
                    value: Some(Input::Text(text)),
                }
            } else {
                self.checked_change(index, locale, window, cx)
                    .map_err(|err| match row.field.key {
                        "host" => locale.label(BAD_HOST),
                        "path" => locale.label(BAD_PATH),
                        "timeout" => locale.label(BAD_TIMEOUT),
                        _ => err,
                    })?
            };
            let validate = |message, window: &mut Window, cx: &mut Context<Studio>| {
                self.focus_refused_row(if joined { 0 } else { index }, window, cx);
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
        if let Some(projection) =
            lensweft_editor::web_table::Projection::from_input(bindings.inputs.get("projection"))
            && let Some(pages) = projection.pages
            && let Some(Input::Text(path)) = bindings.inputs.get("path")
            && pages.widest_path(path).is_none()
        {
            let index = self
                .rows
                .iter()
                .position(|row| row.field.key == "path")
                .ok_or(stale)?;
            self.focus_refused_row(index, window, cx);
            return Err(locale.label(Msg::Source(
                "Remove the paging parameter from the path. The step adds it to each request.",
                "Bỏ tham số phân trang khỏi đường dẫn. Bước sẽ tự thêm vào từng yêu cầu.",
            )));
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
        // A new value for the result comes with the step.
        draft
            .insert_action(target, action)
            .map_err(|_| locale.label(Msg::BindingUnavailable))?;
        Ok(true)
    }
}

impl Studio {
    pub(super) fn web_connection_summary(&self, bindings: &Bindings) -> String {
        let Some(Input::Text(id)) = bindings.inputs.get("connection") else {
            return self.locale.label(ANONYMOUS).into();
        };
        if let Some(message) = self.web_catalog.status() {
            return self.locale.label(message).into();
        }
        self.web_catalog
            .entries
            .iter()
            .find(|entry| entry.connection().id().as_str() == id)
            .map(|entry| entry.name().to_owned())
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
        cx: &Context<Self>,
    ) -> AnyElement {
        use crate::ui::parts::{Button, Density, Parts};
        let parts = Parts::new(theme, Density::Comfortable);
        let title = self
            .locale
            .label(Msg::Source("Sign in with", "Đăng nhập bằng"));
        let caption = if row.index == 0 {
            self.locale
                .label(Msg::Source("Nobody", "Không ai"))
                .to_owned()
        } else {
            field.label(row.index, self.locale).to_string()
        };
        let choose = row.focus.clone();
        let choose_click = choose.clone();
        let mut controls = div().flex().flex_wrap().gap_2().items_center().child(
            parts
                .row("http-connection-choice", format!("{title} {caption}"), true)
                .px_0()
                .flex_1()
                .child(div().flex_1().child(title))
                .child(if row.index == 0 {
                    div().text_color(rgb(theme.muted)).child(caption)
                } else {
                    field_anatomy::held(caption, Some(Scalar::BrowserSession), theme)
                })
                .child(Icon::Expanded.glyph(theme.muted))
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
            .child(controls)
            .when_some(self.web_catalog.status(), |view, msg| {
                view.child(parts.caption(self.locale.label(msg)))
            })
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

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    #[gpui::test]
    fn http_form_adds_and_edits_as_single_undoable_changes(app: &mut gpui::TestAppContext) {
        app.update(|cx| {
            crate::ui::init_studio_kit(cx);
            bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let entry = crate::catalog::registered_entry(
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_GET_VERSION,
        )
        .unwrap();
        let response = Id::new("response").unwrap();
        let workflow = WorkflowDocument::with_variables(
            Id::new("web_form").unwrap(),
            0,
            vec![],
            vec![Variable {
                id: response.clone(),
                name: "Response".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            }],
        )
        .unwrap();
        let draft = Draft::new(WorkflowDraft::new(
            "HTTP form",
            EditorSession::new(workflow),
        ));
        let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, cx| {
            s.replace_document(Document::Editable(Box::new(draft)), "", w, cx);
            w.activate_window();
            let target = s.document.editable().unwrap().target_after_selection();
            s.open_picker(target, None, true, w, cx);
            s.configure_bindings(entry, FormMode::Insert, w, cx);
        });
        let focus = |index: usize, literal: bool, test: &mut gpui::VisualTestContext| {
            studio.update_in(test, |s, w, cx| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("HTTP form missing")
                };
                form.reveal_row(index);
                let row = &form.rows[index];
                let focus = if literal {
                    row.literal().unwrap().focus_handle(cx)
                } else {
                    row.focus.clone()
                };
                w.focus(&focus, cx);
                cx.notify();
            });
            test.run_until_parked();
            test.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
        };
        focus(0, true, test);
        test.simulate_input("https://orders.example.invalid/orders?limit=20");
        focus(3, true, test);
        test.simulate_input("45");
        // The value that is there already is one press from the new one.
        studio.update_in(test, |s, w, cx| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("the form of the request")
            };
            let own = form.rows.last().unwrap().active_local().unwrap();
            w.focus(&own.name.focus_handle(cx), cx);
        });
        test.run_until_parked();
        test.simulate_keystrokes("tab space");
        studio.update_in(test, |s, w, cx| s.submit(w, cx));
        let (node, after_insert) = studio.read_with(test, |s, _| {
            assert!(s.no_open_form(), "{:?}", s.picker.as_ref().map(|p| p.error));
            let draft = s.document.editable().unwrap();
            let Some(Node::Action {
                id,
                action: Action::Catalog(node),
            }) = draft.selected_node()
            else {
                panic!("HTTP step missing")
            };
            assert_eq!(
                node.bindings().inputs.get("timeout"),
                Some(&Input::Integer(45))
            );
            assert_eq!(node.bindings().outputs.get("text"), Some(&response));
            (id.clone(), node.bindings().clone())
        });
        studio.update_in(test, |s, w, cx| {
            let restore = s.focus.clone();
            s.edit_every_field(entry, restore, w, cx);
        });
        focus(0, true, test);
        assert!(test.debug_bounds("r4-config-support-notice").is_some());
        test.update(|w, c| {
            let tree = w.debug_a11y_tree_json().unwrap();
            let locale = studio.read(c).locale;
            let expected = if cfg!(windows) {
                Msg::Source(
                    "You see each request before a run sends it.",
                    "Bạn xem từng yêu cầu trước khi lượt chạy gửi đi.",
                )
            } else {
                crate::studio::web_run::WINDOWS_ONLY
            };
            assert!(tree.contains(locale.label(expected)));
        });
        test.simulate_keystrokes("ctrl-a");
        test.simulate_input("https://orders.example.invalid/orders?limit=50");
        studio.update_in(test, |s, w, cx| {
            s.submit(w, cx);
            assert!(s.no_open_form(), "{:?}", s.picker.as_ref().map(|p| p.error));
            let draft = s.document.editable_mut().unwrap();
            let Some(Node::Action {
                id,
                action: Action::Catalog(edited),
            }) = draft.selected_node()
            else {
                panic!("HTTP step missing")
            };
            assert_eq!(id, &node);
            assert_eq!(
                edited.bindings().inputs.get("path"),
                Some(&Input::Text("/orders?limit=50".into()))
            );
            draft.undo().unwrap();
            let Some(Node::Action {
                id,
                action: Action::Catalog(restored),
            }) = draft.document().body().first()
            else {
                panic!("HTTP step missing after Undo")
            };
            assert_eq!(id, &node);
            assert_eq!(restored.bindings(), &after_insert);
            draft.undo().unwrap();
            assert!(draft.document().body().is_empty());
        });
    }
}
