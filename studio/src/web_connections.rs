//! Connection names and bindings come from Credential Manager. Secrets enter a
//! separate masked control and go straight to the store.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_connections::{
    Connection, ConnectionId, ConnectionStore, Host, MAX_SECRET_BYTES, Method, SavedConnection,
    Secret, StoreError,
};
use std::ops::Range;
use std::sync::Arc;
use zeroize::{Zeroize, Zeroizing};

const TITLE: Msg = Msg::Source("Saved connections", "Kết nối đã lưu");
const ADD: Msg = Msg::Source("Add connection", "Thêm kết nối");
const RENAME: Msg = Msg::Source("Rename", "Đổi tên");
const REPLACE: Msg = Msg::Source("Replace sign-in value", "Thay thông tin đăng nhập");
const REMOVE: Msg = Msg::Source("Remove", "Xóa");
const NAME: Msg = Msg::Source("Connection name", "Tên kết nối");
const SERVER: Msg = Msg::Source("HTTPS server", "Máy chủ HTTPS");
const SIGN_IN: Msg = Msg::Source("Sign-in value", "Thông tin đăng nhập");
const UNAVAILABLE: Msg = Msg::Source(
    "Credential Manager is unavailable. Try opening Saved connections again.",
    "Không truy cập được Trình quản lý thông tin xác thực. Hãy thử mở lại Kết nối đã lưu.",
);

pub(super) const LOADING: Msg = Msg::Source(
    "Checking saved connections…",
    "Đang kiểm tra kết nối đã lưu…",
);
const SAVING: Msg = Msg::Source(
    "Updating saved connections… Closing this window won’t cancel the change.",
    "Đang cập nhật kết nối đã lưu… Đóng cửa sổ này sẽ không hủy thay đổi.",
);
const REOPEN: Msg = Msg::Source(
    "This connection changed. Reopen Saved connections and try again.",
    "Kết nối đã thay đổi. Hãy mở lại Kết nối đã lưu và thử lại.",
);
const LEGACY: Msg = Msg::Source(
    "Choose Replace sign-in value and enter it again before using this connection.",
    "Hãy chọn Thay thông tin đăng nhập và nhập lại trước khi dùng kết nối này.",
);

pub(super) type Store = Arc<dyn ConnectionStore>;
pub(super) type Catalog = Result<Vec<SavedConnection>, StoreError>;

/// Properties and forms only display this cache. Consent always loads its own list.
#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) entries: Vec<SavedConnection>,
    pending: Option<Rc<()>>,
    unavailable: bool,
}

impl Snapshot {
    pub(super) fn status(&self) -> Option<Msg> {
        if self.pending.is_some() {
            Some(LOADING)
        } else {
            self.unavailable.then_some(UNAVAILABLE)
        }
    }
}

impl Studio {
    pub(super) fn web_store(&self) -> Option<Store> {
        #[cfg(test)]
        if let Some(fake) = &self.fake_web {
            return Some(fake.store.clone());
        }
        #[cfg(windows)]
        {
            Some(Arc::new(lensweft_connections::WindowsStore))
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub(super) fn refresh_web_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.web_store() else {
            return;
        };
        let ticket = Rc::new(());
        self.web_catalog.pending = Some(ticket.clone());
        let work = cx.background_spawn(async move { store.list() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |studio, cx| {
                if studio
                    .web_catalog
                    .pending
                    .as_ref()
                    .is_some_and(|p| Rc::ptr_eq(p, &ticket))
                {
                    studio.accept_web_catalog(result, cx);
                }
            });
        })
        .detach();
    }

    fn accept_web_catalog(&mut self, result: Catalog, cx: &mut Context<Self>) {
        let entries = result.as_ref().ok().map(Vec::as_slice).unwrap_or_default();
        self.refresh_web_connection_choices(entries);
        self.web_catalog = Snapshot {
            pending: None,
            unavailable: result.is_err(),
            entries: result.unwrap_or_default(),
        };
        cx.notify();
    }

    pub(super) fn refresh_document_connections(&mut self, cx: &mut Context<Self>) {
        if self
            .document
            .editable()
            .is_some_and(|draft| uses_connection(draft.document(), None))
        {
            self.refresh_web_catalog(cx);
        }
    }

    pub(super) fn manage_web_connections(
        &mut self,
        restore: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || !restore.is_rendered(window) {
            return;
        }
        let locale = self.locale;
        let theme = self.theme();
        let Some(store) = self.web_store() else {
            return;
        };
        self.web_catalog.pending = None;
        let studio = cx.entity().downgrade();
        let restore = restore.clone();
        let manager = cx.new(|cx| Manager {
            studio,
            restore,
            locale,
            theme,
            referenced: Vec::new(),
            store,
            pending: None,
            focus: cx.focus_handle().tab_stop(true),
            close: cx.focus_handle().tab_stop(true),
            add: cx.focus_handle().tab_stop(true),
            error: None,
            entries: Vec::new(),
            edit: None,
        });
        let close = manager.read(cx).close.clone();
        window.focus(&close, cx);
        self.file_busy = true;
        self.web_manager = Some(manager.clone());
        manager.update(cx, |m, cx| m.request(None, window, cx));
        cx.notify();
    }
}

fn uses_connection(
    document: &lensweft_editor::WorkflowDocument,
    id: Option<&ConnectionId>,
) -> bool {
    fn in_body(nodes: &[Node], id: Option<&ConnectionId>) -> bool {
        nodes.iter().any(|node| {
            match node {
                Node::Action { action: action @ Action::Catalog(node), .. }
                    if action.id() == lensweft_catalog::HTTP_REQUEST_ID && lensweft_catalog::is_http_get_version(action.version()) =>
                    matches!(node.bindings().inputs.get("connection"), Some(lensweft_editor::Input::Text(value)) if id.is_none_or(|id| value == id.as_str())),
                _ => node.arms().any(|(_, arm)| in_body(arm, id)),
            }
        })
    }
    in_body(document.body(), id)
        || document
            .subflows()
            .iter()
            .any(|sub| in_body(sub.document.body(), id))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Add,
    Rename,
    Replace,
    Remove,
}
impl Operation {
    fn label(self) -> Msg {
        match self {
            Self::Add => ADD,
            Self::Rename => RENAME,
            Self::Replace => REPLACE,
            Self::Remove => REMOVE,
        }
    }
}

struct EntryRow {
    saved: SavedConnection,
    buttons: [FocusHandle; 3],
}
fn entries(saved: Vec<SavedConnection>, cx: &mut Context<Manager>) -> Vec<EntryRow> {
    saved
        .into_iter()
        .map(|saved| EntryRow {
            saved,
            buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        })
        .collect()
}

struct Edit {
    operation: Operation,
    selected: Option<SavedConnection>,
    name: Option<Entity<TextInput>>,
    server: Option<Entity<TextInput>>,
    secret: Option<Entity<SecretField>>,
    cancel: FocusHandle,
    save: FocusHandle,
    return_to: FocusHandle,
}

enum Change {
    Save(SavedConnection, Option<Secret>),
    Remove(SavedConnection),
}

impl Change {
    fn apply(self, store: &dyn ConnectionStore) -> Result<(), StoreError> {
        match self {
            Self::Save(saved, secret) => store.save(&saved, secret.as_ref()),
            Self::Remove(saved) => store.remove_saved(&saved),
        }
    }
}

pub(super) struct Manager {
    store: Store,
    pending: Option<Rc<()>>,
    studio: gpui::WeakEntity<Studio>,
    restore: FocusHandle,
    locale: Locale,
    theme: Theme,
    referenced: Vec<ConnectionId>,
    focus: FocusHandle,
    close: FocusHandle,
    add: FocusHandle,
    entries: Vec<EntryRow>,
    error: Option<Msg>,
    edit: Option<Edit>,
}

impl Manager {
    fn start(
        &mut self,
        operation: Operation,
        row: Option<usize>,
        focus: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some() {
            return;
        }
        let selected = row
            .and_then(|row| self.entries.get(row))
            .map(|entry| entry.saved.clone());
        if operation != Operation::Add && selected.is_none() {
            return;
        }
        let make_input = |value: &str, title: Msg, cx: &mut Context<Self>| {
            cx.new(|cx| TextInput::single_line(self.theme, value, self.locale.label(title), cx))
        };
        let name = matches!(operation, Operation::Add | Operation::Rename).then(|| {
            make_input(
                selected.as_ref().map_or("", SavedConnection::name),
                NAME,
                cx,
            )
        });
        let server = (operation == Operation::Add).then(|| make_input("", SERVER, cx));
        let secret = matches!(operation, Operation::Add | Operation::Replace)
            .then(|| cx.new(|cx| SecretField::new(self.theme, self.locale, cx)));
        let cancel = cx.focus_handle().tab_stop(true);
        let first = name
            .as_ref()
            .map(|input| input.focus_handle(cx))
            .or_else(|| secret.as_ref().map(|input| input.read(cx).focus.clone()));
        w.focus(first.as_ref().unwrap_or(&cancel), cx);
        self.error = None;
        self.edit = Some(Edit {
            operation,
            selected,
            name,
            server,
            secret,
            cancel,
            save: cx.focus_handle().tab_stop(true),
            return_to: focus,
        });
        cx.notify();
    }

    fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_none()
            && let Some(edit) = self.edit.take()
        {
            self.error = None;
            w.focus(&edit.return_to, cx);
            cx.notify();
        } else {
            self.pending = None;
            let _ = self.studio.update(cx, |studio, cx| {
                studio.web_manager = None;
                studio.file_busy = false;
                studio.refresh_web_catalog(cx);
                w.focus(&self.restore, cx);
                cx.notify();
            });
        }
    }

    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let Some(edit) = &self.edit else { return };
        match edit.prepare(cx) {
            Ok(change) => self.request(Some(change), w, cx),
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    fn request(&mut self, change: Option<Change>, w: &mut Window, cx: &mut Context<Self>) {
        let ticket = Rc::new(());
        self.pending = Some(ticket.clone());
        self.error = None;
        w.focus(&self.close, cx);
        cx.notify();
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            if let Some(change) = change {
                change.apply(store.as_ref())?;
            }
            Ok::<_, StoreError>(store.list())
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |manager, w, cx| {
                if !manager
                    .pending
                    .as_ref()
                    .is_some_and(|p| Rc::ptr_eq(p, &ticket))
                {
                    return;
                }
                manager.pending = None;
                match result {
                    Ok(list) => {
                        manager.edit = None;
                        manager.error = list.is_err().then_some(UNAVAILABLE);
                        let saved = list.unwrap_or_default();
                        manager.referenced = manager
                            .studio
                            .upgrade()
                            .and_then(|studio| {
                                let draft = studio.read(cx).document.editable()?;
                                Some(
                                    saved
                                        .iter()
                                        .map(|entry| entry.connection().id())
                                        .filter(|id| uses_connection(draft.document(), Some(id)))
                                        .cloned()
                                        .collect(),
                                )
                            })
                            .unwrap_or_default();
                        manager.entries = entries(saved, cx);
                        w.focus(&manager.close, cx);
                    }
                    Err(error) => {
                        manager.error = Some(match error {
                            StoreError::Missing | StoreError::OtherConnection => REOPEN,
                            _ => UNAVAILABLE,
                        });
                        if let Some(edit) = &manager.edit {
                            w.focus(&edit.cancel, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        if self.pending.is_some() {
            return vec![self.close.clone()];
        }
        if let Some(edit) = &self.edit {
            return edit
                .name
                .iter()
                .chain(&edit.server)
                .map(|input| input.focus_handle(cx))
                .chain(edit.secret.iter().map(|field| field.read(cx).focus.clone()))
                .chain([edit.cancel.clone(), edit.save.clone()])
                .collect();
        }
        [self.close.clone(), self.add.clone()]
            .into_iter()
            .chain(self.entries.iter().flat_map(|entry| entry.buttons.clone()))
            .collect()
    }

    fn button(
        &self,
        id: impl Into<ElementId>,
        msg: Msg,
        kind: Button,
        focus: &FocusHandle,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let text = self.locale.label(msg);
        let action = run.clone();
        Parts::new(self.theme, Density::Compact)
            .action(id, kind, text)
            .track_focus(focus)
            .key_context("ActivateChoice")
            .child(text)
            .on_click(cx.listener(move |this, _, w, c| run(this, w, c)))
            .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| action(this, w, c)))
    }
}

impl Edit {
    fn prepare(&self, cx: &mut App) -> Result<Change, Msg> {
        let invalid_name = Msg::Source(
            "Enter a name for the connection. A very long one does not work.",
            "Nhập tên cho kết nối. Tên quá dài sẽ không dùng được.",
        );
        let invalid_value = Msg::Source(
            "Enter a valid sign-in value.",
            "Nhập thông tin đăng nhập hợp lệ.",
        );
        let Some(connection) = self
            .selected
            .as_ref()
            .map(SavedConnection::connection)
            .cloned()
            .or_else(|| {
                let input = self.server.as_ref()?.read(cx);
                let host = Host::read(input.value().trim())?;
                let id = ConnectionId::new(&format!("web-{}", uuid::Uuid::new_v4()))?;
                Connection::new(id, host, Method::Bearer)
            })
        else {
            return Err(Msg::Source(
                "Enter a server name such as api.example.com.",
                "Nhập tên máy chủ, ví dụ api.example.com.",
            ));
        };
        if self.operation == Operation::Remove {
            return Ok(Change::Remove(self.selected.clone().ok_or(REOPEN)?));
        }
        if self.operation == Operation::Rename && !connection.versioned() {
            return Err(LEGACY);
        }
        let name = self
            .name
            .as_ref()
            .map(|name| name.read(cx).value().to_owned())
            .or_else(|| self.selected.as_ref().map(|saved| saved.name().to_owned()))
            .ok_or(invalid_name)?;
        let saved = SavedConnection::new(connection, name).ok_or(invalid_name)?;
        let secret = if let Some(input) = &self.secret {
            let value = input.update(cx, |input, cx| {
                let value = input.take();
                cx.notify();
                value
            });
            let secret = Secret::new(value).ok_or(invalid_value)?;
            saved
                .connection()
                .header(&format!("https://{}/", saved.connection().host()), &secret)
                .map_err(|_| invalid_value)?;
            Some(secret)
        } else {
            None
        };
        Ok(Change::Save(saved, secret))
    }
}

impl Render for Manager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let locale = self.locale;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .id("connection-content")
            .overflow_y_scroll();
        let footer;
        if self.pending.is_some() {
            let writing = self.edit.is_some();
            let status = locale.label(if writing { SAVING } else { LOADING });
            body = body.child(
                div()
                    .id("connection-wait")
                    .role(Role::Status)
                    .aria_label(status)
                    .debug_selector(|| "connection-wait".into())
                    .text_color(rgb(theme.muted))
                    .child(status),
            );
            footer = ui::dialog::footer().child(self.button(
                "connections-close",
                if writing {
                    Msg::Source("Close", "Đóng")
                } else {
                    Msg::Cancel
                },
                Button::Secondary,
                &self.close,
                Self::back,
                cx,
            ));
        } else if let Some(edit) = &self.edit {
            body = body.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(edit.operation.label())),
            );
            if let Some(saved) = &edit.selected {
                body = body.child(format!("{} · {}", saved.name(), saved.connection().host()));
                if edit.operation == Operation::Remove {
                    let message = if self.referenced.contains(saved.connection().id()) {
                        Msg::Source(
                            "This workflow uses this connection. Its requests will stop until you choose another connection.",
                            "Quy trình này dùng kết nối này. Các yêu cầu sẽ dừng cho đến khi bạn chọn kết nối khác.",
                        )
                    } else {
                        Msg::Source(
                            "Other workflows that use this connection will also lose access.",
                            "Các quy trình khác dùng kết nối này cũng sẽ mất quyền truy cập.",
                        )
                    };
                    body = body.child(locale.label(message));
                }
            }
            for (msg, input) in [(NAME, edit.name.clone()), (SERVER, edit.server.clone())] {
                if let Some(input) = input {
                    body = body.child(div().child(locale.label(msg)).child(input));
                }
            }
            if let Some(secret) = &edit.secret {
                if edit.operation == Operation::Add {
                    body = body.child(locale.label(Msg::Source(
                        "Authentication · Bearer token",
                        "Xác thực · Bearer token",
                    )));
                }
                body = body.child(div().child(locale.label(SIGN_IN)).child(secret.clone()));
            }
            footer = ui::dialog::footer()
                .child(self.button(
                    "connection-edit-cancel",
                    Msg::Cancel,
                    Button::Secondary,
                    &edit.cancel,
                    Self::back,
                    cx,
                ))
                .child(self.button(
                    "connection-edit-save",
                    if edit.operation == Operation::Remove {
                        REMOVE
                    } else {
                        Msg::Source("Save", "Lưu")
                    },
                    Button::Primary,
                    &edit.save,
                    Self::submit,
                    cx,
                ));
        } else {
            if self.entries.is_empty() {
                body = body.child(locale.label(Msg::Source(
                    "No saved connections",
                    "Chưa có kết nối đã lưu",
                )));
            }
            for (index, row) in self.entries.iter().enumerate() {
                let mut actions = div().flex().flex_wrap().gap_2();
                for (slot, operation) in [Operation::Rename, Operation::Replace, Operation::Remove]
                    .into_iter()
                    .enumerate()
                {
                    let focus = row.buttons[slot].clone();
                    actions = actions.child(
                        self.button(
                            format!("connection-{index}-{slot}"),
                            operation.label(),
                            Button::Secondary,
                            &row.buttons[slot],
                            move |this, w, cx| {
                                this.start(operation, Some(index), focus.clone(), w, cx)
                            },
                            cx,
                        )
                        .aria_label(format!(
                            "{} · {}",
                            locale.label(operation.label()),
                            row.saved.name()
                        )),
                    );
                }
                body = body.child(
                    div()
                        .border_b_1()
                        .border_color(rgb(theme.button_edge))
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(row.saved.name().to_owned()),
                        )
                        .child(row.saved.connection().host().to_string())
                        .when(!row.saved.connection().versioned(), |row| {
                            row.child(locale.label(LEGACY))
                        })
                        .child(actions),
                );
            }
            let add = self.add.clone();
            footer = ui::dialog::footer()
                .child(self.button(
                    "connections-close",
                    Msg::Source("Close", "Đóng"),
                    Button::Secondary,
                    &self.close,
                    Self::back,
                    cx,
                ))
                .child(self.button(
                    "connections-add",
                    ADD,
                    Button::Primary,
                    &self.add,
                    move |this, w, cx| this.start(Operation::Add, None, add.clone(), w, cx),
                    cx,
                ));
        }
        div()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(crate::style::MODAL_BACKDROP))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .occlude()
            .child(
                div()
                    .id("web-connections")
                    .role(Role::Dialog)
                    .aria_label(locale.label(TITLE))
                    .track_focus(&self.focus)
                    .w(px(560.))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme.button_edge))
                    .bg(rgb(theme.panel))
                    .text_color(rgb(theme.ink))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                this.back(w, cx);
                                cx.stop_propagation();
                            }
                            "tab" => {
                                let controls = this.controls(cx);
                                let pos = controls.iter().position(|focus| focus.is_focused(w));
                                let index = match (pos, event.keystroke.modifiers.shift) {
                                    (Some(i), true) => (i + controls.len() - 1) % controls.len(),
                                    (Some(i), false) => (i + 1) % controls.len(),
                                    (None, true) => controls.len() - 1,
                                    (None, false) => 0,
                                };
                                w.focus(&controls[index], cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(locale.label(TITLE)),
                    )
                    .child(body)
                    .when_some(self.error, |view, message| {
                        view.child(
                            div()
                                .id("connection-error")
                                .role(Role::Alert)
                                .child(locale.label(message)),
                        )
                    })
                    .child(footer),
            )
    }
}

struct SecretField {
    value: Zeroizing<String>,
    focus: FocusHandle,
    theme: Theme,
    locale: Locale,
    replace: bool,
}
impl SecretField {
    fn new(theme: Theme, locale: Locale, cx: &mut Context<Self>) -> Self {
        Self {
            value: Zeroizing::new(String::with_capacity(MAX_SECRET_BYTES)),
            focus: cx.focus_handle().tab_stop(true),
            theme,
            locale,
            replace: false,
        }
    }
    fn take(&mut self) -> Zeroizing<String> {
        self.replace = false;
        std::mem::replace(
            &mut self.value,
            Zeroizing::new(String::with_capacity(MAX_SECRET_BYTES)),
        )
    }
    fn enter(&mut self, text: &str) {
        let retained = if self.replace { 0 } else { self.value.len() };
        if text.is_empty()
            || text.chars().any(char::is_control)
            || text.len() > MAX_SECRET_BYTES - retained
        {
            return;
        }
        if self.replace {
            self.value.zeroize();
        }
        self.replace = false;
        self.value.push_str(text);
    }
    fn erase(&mut self) {
        if self.replace {
            self.value.zeroize();
        } else if let Some((i, _)) = self.value.char_indices().next_back() {
            let old = self.take();
            self.value.push_str(&old[..i]);
        }
        self.replace = false;
    }
}
impl Render for SecretField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let focus = self.focus.clone();
        let native_focus = focus.clone();
        let input = cx.entity();
        let placeholder = self.locale.label(Msg::Source(
            "Enter sign-in value",
            "Nhập thông tin đăng nhập",
        ));
        div()
            .id("web-sign-in-value")
            .role(Role::PasswordInput)
            .aria_label(self.locale.label(SIGN_IN))
            .track_focus(&focus)
            .cursor_text()
            .h(px(metrics::FIELD))
            .px_2()
            .flex()
            .items_center()
            .border_1()
            .border_color(rgb(theme.button_edge))
            .rounded_md()
            .focus_visible(move |style| theme.focus_ring(style))
            .child(if self.value.is_empty() {
                placeholder
            } else {
                "••••••••"
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), w, cx| {
                        w.handle_input(
                            &native_focus,
                            gpui::ElementInputHandler::new(bounds, input),
                            cx,
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_click(move |_, w, cx| w.focus(&focus, cx))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.platform {
                    match stroke.key.as_str() {
                        "a" => this.replace = true,
                        "v" => {
                            if let Some(text) =
                                cx.read_from_clipboard().and_then(|item| item.text())
                            {
                                this.enter(&Zeroizing::new(text));
                            }
                        }
                        "c" | "x" => {}
                        _ => return,
                    }
                } else if matches!(stroke.key.as_str(), "backspace" | "delete") {
                    this.erase();
                } else {
                    return;
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
    }
}

impl gpui::EntityInputHandler for SecretField {
    // Keep the platform's insertion path, without giving it a readable value.
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::UTF16Selection> {
        Some(gpui::UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter(text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn sign_in_uses_native_input_and_exposes_no_readable_value(app: &mut gpui::TestAppContext) {
        let (secret, test) =
            app.add_window_view(|_, cx| SecretField::new(Theme::LIGHT, Locale::En, cx));
        test.simulate_accessibility_activation();
        let placeholder = ["synthetic", "credential"].join("-");
        secret.update_in(test, |field, w, cx| {
            w.activate_window();
            w.focus(&field.focus, cx);
        });
        test.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        test.simulate_input(&placeholder);
        test.simulate_keystrokes("ctrl-a ctrl-c");
        test.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains("Sign-in value"));
            assert!(!tree.contains(&placeholder));
            assert!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .is_none_or(|text| text != placeholder)
            );
        });
        secret.update_in(test, |field, _, _| {
            assert!(field.value.as_str() == placeholder);
            assert!(field.take().as_str() == placeholder);
            assert!(field.value.is_empty());
        });
    }
}
