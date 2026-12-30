use std::rc::Rc;

use gpui::{Div, EntityInputHandler, KeyDownEvent, Stateful};
use lensweft_editor::workflow::column_identity::authoring_provider::{
    ColumnChange, ColumnId, ColumnSpec, MAX_SESSION_SCHEMA_COLUMNS, SESSION_SCHEMA_COLUMN_KINDS,
    SchemaChange, SchemaRevision,
};

use super::super::{
    ActivateChoice,
    tabular_authoring::define_columns::{
        DefineColumnsError, DefineColumnsRequest, DefineColumnsSeed,
    },
};
use super::*;

#[path = "schema_columns/from_file.rs"]
mod from_file;
pub(in crate::studio) use from_file::HeaderDialog;
use from_file::{FROM_FILE, FROM_FILE_HINT, FromFile};

pub(in crate::studio) const DEFINE_COLUMNS: Msg = Msg::Source("Define columns", "Định nghĩa cột");
const CAPTION: Msg = Msg::Source("Column name", "Tên cột");
const ADD: Msg = Msg::Source("Add column", "Thêm cột");
const REMOVE: Msg = Msg::Source("Remove column", "Xóa cột");
const UP: Msg = Msg::Source("Move column up", "Đưa cột lên");
const DOWN: Msg = Msg::Source("Move column down", "Đưa cột xuống");
const NULLABLE: Msg = Msg::Source("Allow null", "Cho phép null");
const RESET_FIELDS: Msg = Msg::Source("Reset fields", "Đặt lại thuộc tính");
const UNDO: Msg = Msg::Source("Undo column change", "Hoàn tác thay đổi cột");
pub(super) const SAVED_WITH_STEPS: Msg = Msg::Source(
    "Each step saves the names of the columns it uses. No rows are kept.",
    "Mỗi bước lưu tên các cột mà nó dùng. Không giữ hàng dữ liệu.",
);
const FROM_STEPS: Msg = Msg::Source(
    "These names come from the steps of this workflow, not from a file. The table can have more columns.",
    "Các tên này lấy từ các bước của quy trình này, không phải từ tệp. Bảng có thể còn cột khác.",
);
const KEEP_ONE_COLUMN: Msg = Msg::Source(
    "Keep at least one column. No rows are kept.",
    "Giữ ít nhất một cột. Không giữ hàng dữ liệu.",
);
const LONG_NAME: Msg = Msg::Source(
    "A name over 80 bytes is not saved with its steps. Define the columns again after reopening.",
    "Tên dài quá 80 byte không được lưu cùng bước. Sau khi mở lại, hãy khai báo lại cột.",
);

struct ColumnDraft {
    // A fresh UI token protects widgets across reorder and removal. Only the
    // authenticated seed may provide a real ColumnId; Add never issues one.
    token: Rc<()>,
    id: Option<ColumnId>,
    caption: Entity<TextInput>,
    _caption_changes: Subscription,
    row_focus: FocusHandle,
    kind: Scalar,
    nullable: bool,
    available: bool,
}

impl ColumnDraft {
    fn new(
        id: Option<ColumnId>,
        spec: ColumnSpec,
        theme: Theme,
        locale: crate::catalog::Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let caption =
            cx.new(|cx| TextInput::single_line(theme, &spec.caption, locale.label(CAPTION), cx));
        let caption_changes = TextInput::observe_committed_changes(&caption, cx, |studio, cx| {
            // Typing is an edit too: it drops the answer of an open file dialog.
            if let Some(editor) = studio
                .variables
                .as_mut()
                .and_then(|form| form.schema_columns.as_mut())
            {
                editor.from_file.edited();
            }
            cx.notify();
        });
        Self {
            token: Rc::new(()),
            id,
            caption,
            _caption_changes: caption_changes,
            row_focus: cx.focus_handle().tab_stop(true),
            kind: spec.kind,
            nullable: spec.nullable,
            available: spec.available,
        }
    }

    fn spec(&self, cx: &gpui::App) -> ColumnSpec {
        ColumnSpec {
            caption: self.caption.read(cx).value().to_owned(),
            kind: self.kind,
            nullable: self.nullable,
            available: self.available,
        }
    }
}

pub(super) struct SchemaColumns {
    token: Rc<()>,
    request: Rc<DefineColumnsRequest>,
    revision: Option<SchemaRevision>,
    original: Vec<(ColumnId, ColumnSpec)>,
    rows: Vec<ColumnDraft>,
    title: String,
    active: Option<usize>,
    kinds: [FocusHandle; SESSION_SCHEMA_COLUMN_KINDS.len()],
    nullable: FocusHandle,
    up: FocusHandle,
    down: FocusHandle,
    remove: FocusHandle,
    reset_fields: FocusHandle,
    add: FocusHandle,
    undo: FocusHandle,
    apply: FocusHandle,
    cancel: FocusHandle,
    header: Option<lensweft_runtime::runtime_v1::TableHeader>,
    from_file_focus: FocusHandle,
    from_file: FromFile,
    can_undo: bool,
    /// Only the steps of the workflow told these columns when this opened.
    recalled: bool,
    scroll: ScrollHandle,
    _bounds_watch: Subscription,
    error: Option<Msg>,
}

impl SchemaColumns {
    fn new(
        seed: DefineColumnsSeed,
        header: Option<lensweft_runtime::runtime_v1::TableHeader>,
        title: String,
        theme: Theme,
        locale: crate::catalog::Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        let rows: Vec<_> = seed
            .columns
            .iter()
            .cloned()
            .map(|(id, spec)| ColumnDraft::new(Some(id), spec, theme, locale, cx))
            .collect();
        let active = (!rows.is_empty()).then_some(0);
        let token = Rc::new(());
        let watched = Rc::clone(&token);
        let bounds_watch = cx.observe_window_bounds(window, move |this, window, cx| {
            if this.define_columns_visit().is_some()
                && let Some(editor) = this.schema_columns_current(&watched)
                && let Some(index) = editor.active
                && editor.rows[index].row_focus.is_focused(window)
            {
                // Queue the reveal in the new list aperture, not the previous
                // geometry. Never move focus out of an editor or footer field.
                editor.scroll.scroll_to_item(index);
                cx.notify();
            }
        });
        let focus = || cx.focus_handle().tab_stop(true);
        Self {
            token,
            request: Rc::new(seed.request),
            revision: seed.revision,
            original: seed.columns,
            rows,
            title,
            active,
            kinds: std::array::from_fn(|_| focus()),
            nullable: focus(),
            up: focus(),
            down: focus(),
            remove: focus(),
            reset_fields: focus(),
            add: focus(),
            undo: focus(),
            apply: focus(),
            cancel: focus(),
            header,
            from_file_focus: focus(),
            from_file: FromFile::Idle,
            can_undo: seed.can_undo,
            recalled: false,
            scroll: ScrollHandle::new(),
            _bounds_watch: bounds_watch,
            error: None,
        }
    }

    fn row(&self) -> Option<&ColumnDraft> {
        self.rows.get(self.active?)
    }

    fn may_remove_column(&self) -> bool {
        self.row().is_some() && (self.revision.is_none() || self.rows.len() > 1)
    }

    // Compare the exact column identity, not its index or caption. Reordering
    // is a separate edit and does not make these fields eligible for reset.
    fn field_reset(&self, cx: &gpui::App) -> Option<(&ColumnSpec, ColumnSpec)> {
        let row = self.row()?;
        let id = row.id.as_ref()?;
        let (_, original) = self
            .original
            .iter()
            .find(|(candidate, _)| candidate == id)?;
        let staged = row.spec(cx);
        (staged != *original).then_some((original, staged))
    }

    fn initial_focus(&self, cx: &gpui::App) -> FocusHandle {
        self.row()
            .map(|row| row.caption.focus_handle(cx))
            .unwrap_or_else(|| self.add.clone())
    }

    fn is_composing(&self, cx: &gpui::App) -> bool {
        self.rows
            .iter()
            .any(|row| row.caption.read(cx).is_composing())
    }

    /// Every control that is shown, in the order of Tab.
    fn tab_order(&self, cx: &gpui::App) -> Vec<FocusHandle> {
        let mut controls: Vec<_> = self.rows.iter().map(|row| row.row_focus.clone()).collect();
        if let Some(i) = self.active {
            controls.push(self.rows[i].caption.focus_handle(cx));
            controls.extend(self.kinds.iter().cloned());
            controls.push(self.nullable.clone());
            if i > 0 {
                controls.push(self.up.clone());
            }
            if i + 1 < self.rows.len() {
                controls.push(self.down.clone());
            }
            if self.may_remove_column() {
                controls.push(self.remove.clone());
            }
            if self.field_reset(cx).is_some() {
                controls.push(self.reset_fields.clone());
            }
        }
        if self.rows.len() < MAX_SESSION_SCHEMA_COLUMNS {
            controls.push(self.add.clone());
        }
        if self.header.is_some() {
            controls.push(self.from_file_focus.clone());
        }
        if self.can_undo && !self.dirty(cx) {
            controls.push(self.undo.clone());
        }
        controls.extend([self.cancel.clone(), self.apply.clone()]);
        controls
    }

    fn dirty(&self, cx: &gpui::App) -> bool {
        self.rows.len() != self.original.len()
            || self
                .rows
                .iter()
                .zip(&self.original)
                .any(|(row, (id, spec))| row.id.as_ref() != Some(id) || row.spec(cx) != *spec)
    }

    fn proposal(&self, cx: &gpui::App) -> Option<SchemaChange> {
        if !self.dirty(cx) {
            return None;
        }
        match &self.revision {
            None => Some(SchemaChange::Define(
                self.rows.iter().map(|row| row.spec(cx)).collect(),
            )),
            Some(expected) => Some(SchemaChange::Replace {
                expected: expected.clone(),
                columns: self
                    .rows
                    .iter()
                    .map(|row| {
                        let spec = row.spec(cx);
                        match &row.id {
                            Some(id) => ColumnChange::Keep {
                                id: id.clone(),
                                spec,
                            },
                            None => ColumnChange::New(spec),
                        }
                    })
                    .collect(),
            }),
        }
    }
}

#[derive(Clone)]
enum SchemaAction {
    Select(Rc<()>),
    Kind(Rc<()>, Scalar),
    Nullable(Rc<()>),
    Up(Rc<()>),
    Down(Rc<()>),
    Remove(Rc<()>),
    ResetFields(Rc<()>, ColumnSpec),
    Add,
    FromFile,
    Undo,
    Apply,
    Cancel,
}

impl Studio {
    pub(super) fn open_schema_columns(
        &mut self,
        index: usize,
        table: &Id,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let valid = self.variables.as_ref().is_some_and(|form| {
            &form.schema_trigger == painted
                && form.format_record_review.is_none()
                && form.schema_columns.is_none()
                && !form.name.read(cx).is_composing()
                && self.variable_schema_target(form, index) == Some(table)
        });
        if self.file_busy || !valid {
            return;
        }
        let title = self.document.editable().and_then(|draft| {
            if self.variables.as_ref()?.picker_columns_return.is_some() {
                return super::super::predicate_picker::source_caption(draft, table);
            }
            draft
                .document()
                .variables()
                .iter()
                .find(|v| &v.id == table)
                .map(|variable| variable.name.clone())
        });
        let Some(title) = title else { return };
        let table = &table.clone();
        self.recall_columns(table, None);
        let seed = self.begin_define_columns(table);
        let recalled =
            seed.as_ref().is_ok_and(|seed| !seed.columns.is_empty()) && self.only_recalled([table]);
        let header = self.header_of(table);
        let theme = self.theme();
        let locale = self.locale;
        let form = self.variables.as_mut().expect("checked Variables");
        let seed = match seed {
            Ok(seed) => seed,
            Err(error) => {
                form.error = Some(locale.label(schema_error(error)));
                cx.notify();
                return;
            }
        };
        let mut editor = SchemaColumns::new(seed, header, title, theme, locale, window, cx);
        editor.recalled = recalled;
        form.selected = index;
        form.scroll.scroll_to_item(index);
        form.error = None;
        window.focus(&editor.initial_focus(cx), cx);
        form.schema_columns = Some(editor);
        cx.notify();
    }

    /// Open "Define columns" for this table, as its button does.
    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(in crate::studio) fn define_columns_of(
        &mut self,
        table: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Rc<DefineColumnsRequest> {
        self.close_variables(window, cx);
        self.open_variables(window, cx);
        let variables = self.document.editable().unwrap().document().variables();
        let index = variables.iter().position(|v| &v.id == table).unwrap();
        let trigger = self.variables.as_ref().unwrap().schema_trigger.clone();
        self.open_schema_columns(index, table, &trigger, window, cx);
        let form = self.variables.as_ref().unwrap();
        Rc::clone(&form.schema_columns.as_ref().unwrap().request)
    }

    pub(in crate::studio) fn define_columns_request_is_current(
        &self,
        request: &DefineColumnsRequest,
    ) -> bool {
        self.variables
            .as_ref()
            .and_then(|form| form.schema_columns.as_ref())
            .is_some_and(|pane| std::ptr::eq(pane.request.as_ref(), request))
    }

    fn schema_columns_current(&self, token: &Rc<()>) -> Option<&SchemaColumns> {
        self.variables
            .as_ref()?
            .schema_columns
            .as_ref()
            .filter(|editor| Rc::ptr_eq(token, &editor.token))
    }

    fn close_schema_columns(
        &mut self,
        token: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .schema_columns_current(token)
            .is_some_and(|editor| !editor.is_composing(cx))
        {
            return;
        }
        let form = self.variables.as_mut().expect("checked Variables");
        form.schema_columns = None;
        let return_to_picker = form.picker_columns_return.is_some();
        self.forget_look();
        if return_to_picker {
            self.close_variables(window, cx);
            return;
        }
        let form = self.variables.as_ref().expect("checked Variables");
        let parent = form.schema_trigger.clone();
        let restore = if self.variable_schema_target(form, form.selected).is_some() {
            parent.clone()
        } else if form.scope == Scope::Output {
            form.list.clone()
        } else {
            form.name.focus_handle(cx)
        };
        window.focus(&restore, cx);
        cx.on_next_frame(window, move |this, window, cx| {
            if this
                .variables
                .as_ref()
                .is_some_and(|form| form.schema_columns.is_none() && form.schema_trigger == parent)
                && restore.is_rendered(window)
                && window.focused(cx).is_none_or(|current| current == restore)
            {
                window.focus(&restore, cx);
            }
        });
        cx.notify();
    }

    fn schema_action(
        &mut self,
        token: &Rc<()>,
        action: SchemaAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self
            .schema_columns_current(token)
            .filter(|editor| !editor.is_composing(cx))
        else {
            return;
        };
        if matches!(&action, SchemaAction::Remove(_)) && !editor.may_remove_column() {
            return;
        }
        let painted_row = match &action {
            SchemaAction::Kind(row, _)
            | SchemaAction::Nullable(row)
            | SchemaAction::Up(row)
            | SchemaAction::Down(row)
            | SchemaAction::Remove(row)
            | SchemaAction::ResetFields(row, _) => Some(row),
            _ => None,
        };
        if painted_row.is_some_and(|painted| {
            !editor
                .row()
                .is_some_and(|row| Rc::ptr_eq(&row.token, painted))
        }) {
            return;
        }
        let reset = if let SchemaAction::ResetFields(_, painted) = &action {
            let Some((original, staged)) = editor.field_reset(cx) else {
                return;
            };
            if &staged != painted
                || !window.is_window_active()
                || self.define_columns_visit().is_none()
            {
                return;
            }
            Some(original.clone())
        } else {
            None
        };
        match action {
            SchemaAction::Cancel => return self.close_schema_columns(token, window, cx),
            SchemaAction::FromFile => return self.choose_header_file(token, window, cx),
            SchemaAction::Apply | SchemaAction::Undo => {
                let request = Rc::clone(&editor.request);
                let result = match action {
                    SchemaAction::Apply => match editor.proposal(cx) {
                        Some(proposal) => self.apply_define_columns(&request, proposal, cx),
                        None => {
                            self.accept_define_columns(&request);
                            return self.close_schema_columns(token, window, cx);
                        }
                    },
                    SchemaAction::Undo if editor.can_undo && !editor.dirty(cx) => {
                        self.undo_define_columns(&request, cx)
                    }
                    _ => return,
                };
                if let Err(error) = result {
                    if let Some(editor) = self
                        .variables
                        .as_mut()
                        .and_then(|f| f.schema_columns.as_mut())
                        .filter(|editor| Rc::ptr_eq(token, &editor.token))
                    {
                        editor.error = Some(schema_error(error));
                        cx.notify();
                    }
                } else {
                    if matches!(action, SchemaAction::Apply)
                        && let Some(table) = self
                            .variables
                            .as_ref()
                            .and_then(|form| form.picker_columns_return.as_ref())
                            .and_then(|continuation| continuation.sort_source.as_ref())
                            .filter(|table| self.sort_source_ready(table))
                            .cloned()
                        && let Some(continuation) = self
                            .variables
                            .as_mut()
                            .and_then(|form| form.picker_columns_return.as_mut())
                    {
                        // The applied definition identifies the table to sort.
                        // Keep all other readable sources in the table switcher.
                        continuation.picker.table_choice = Some(table);
                    }
                    self.close_schema_columns(token, window, cx);
                }
                return;
            }
            _ => {}
        }
        let theme = self.theme();
        let locale = self.locale;
        let editor = self
            .variables
            .as_mut()
            .and_then(|f| f.schema_columns.as_mut())
            .expect("checked schema draft");
        editor.error = None;
        // An edit also drops the answer of a file dialog that is still open.
        editor.from_file.edited();
        match action {
            SchemaAction::Select(token) => {
                let Some(i) = editor
                    .rows
                    .iter()
                    .position(|row| Rc::ptr_eq(&row.token, &token))
                else {
                    return;
                };
                editor.active = Some(i);
                editor.scroll.scroll_to_item(i);
                window.focus(&editor.rows[i].caption.focus_handle(cx), cx);
            }
            SchemaAction::Add if editor.rows.len() < MAX_SESSION_SCHEMA_COLUMNS => {
                editor.rows.push(ColumnDraft::new(
                    None,
                    ColumnSpec {
                        caption: String::new(),
                        kind: SESSION_SCHEMA_COLUMN_KINDS[0],
                        nullable: false,
                        available: true,
                    },
                    theme,
                    locale,
                    cx,
                ));
                editor.active = Some(editor.rows.len() - 1);
                editor.scroll.scroll_to_item(editor.rows.len() - 1);
                window.focus(&editor.initial_focus(cx), cx);
            }
            SchemaAction::Kind(_, kind) if SESSION_SCHEMA_COLUMN_KINDS.contains(&kind) => {
                if let Some(i) = editor.active {
                    editor.rows[i].kind = kind;
                }
            }
            SchemaAction::Nullable(_) => {
                if let Some(i) = editor.active {
                    editor.rows[i].nullable = !editor.rows[i].nullable;
                }
            }
            SchemaAction::ResetFields(_, _) => {
                let (Some(i), Some(original)) = (editor.active, reset) else {
                    return;
                };
                let row = &mut editor.rows[i];
                row.kind = original.kind;
                row.nullable = original.nullable;
                let current = row.caption.read(cx).value();
                if current != original.caption {
                    let end = current.encode_utf16().count();
                    row.caption.update(cx, |input, cx| {
                        input.replace_text_in_range(Some(0..end), &original.caption, window, cx);
                    });
                }
                editor.scroll.scroll_to_item(i);
                window.focus(&row.caption.focus_handle(cx), cx);
            }
            SchemaAction::Up(_) | SchemaAction::Down(_) => {
                let Some(i) = editor.active else { return };
                let next = match action {
                    SchemaAction::Up(_) => i.checked_sub(1),
                    _ => i.checked_add(1).filter(|&next| next < editor.rows.len()),
                };
                if let Some(next) = next {
                    let keep_row_focus = editor.rows[i].row_focus.is_focused(window);
                    editor.rows.swap(i, next);
                    editor.active = Some(next);
                    editor.scroll.scroll_to_item(next);
                    let focus = if keep_row_focus {
                        editor.rows[next].row_focus.clone()
                    } else {
                        editor.initial_focus(cx)
                    };
                    window.focus(&focus, cx);
                }
            }
            SchemaAction::Remove(_) => {
                let Some(i) = editor.active else { return };
                let keep_row_focus = editor.rows[i].row_focus.is_focused(window);
                editor.rows.remove(i);
                editor.active = editor.rows.len().checked_sub(1).map(|last| last.min(i));
                let row_focus = editor.active.and_then(|next| {
                    editor.scroll.scroll_to_item(next);
                    keep_row_focus.then(|| editor.rows[next].row_focus.clone())
                });
                window.focus(&row_focus.unwrap_or_else(|| editor.initial_focus(cx)), cx);
            }
            _ => return,
        }
        cx.notify();
    }

    fn schema_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .variables
            .as_ref()
            .and_then(|f| f.schema_columns.as_ref())
            .filter(|form| !form.is_composing(cx))
        else {
            return;
        };
        let key = &event.keystroke;
        let move_row =
            key.modifiers == Modifiers::alt() && matches!(key.key.as_str(), "up" | "down");
        let remove_row = key.modifiers == Modifiers::default() && key.key == "delete";
        if key.key == "escape" && key.modifiers == Modifiers::default() {
            let token = Rc::clone(&form.token);
            self.close_schema_columns(&token, window, cx);
        } else if (move_row || remove_row)
            && let Some(row) = form.row()
            && row.row_focus.is_rendered(window)
            && row.row_focus.is_focused(window)
        {
            if !event.is_held && window.is_window_active() && self.define_columns_visit().is_some()
            {
                // Use the same painted-row gate as the staged buttons.
                // Delete only belongs to the list row, never its text input.
                let token = Rc::clone(&form.token);
                let painted = Rc::clone(&row.token);
                let action = match key.key.as_str() {
                    "up" => SchemaAction::Up(painted),
                    "down" => SchemaAction::Down(painted),
                    _ => SchemaAction::Remove(painted),
                };
                self.schema_action(&token, action, window, cx);
            }
        } else if key.modifiers == Modifiers::default()
            && matches!(key.key.as_str(), "up" | "down" | "home" | "end")
            && let Some(index) = form.rows.iter().position(|row| {
                row.row_focus.is_focused(window) && row.row_focus.is_rendered(window)
            })
        {
            let last = form.rows.len() - 1;
            let target = match key.key.as_str() {
                "home" => 0,
                "end" => last,
                "up" => index.saturating_sub(1),
                _ => index.saturating_add(1).min(last),
            };
            let focus = form.rows[target].row_focus.clone();
            form.scroll.scroll_to_item(target);
            self.variables
                .as_mut()
                .and_then(|variables| variables.schema_columns.as_mut())
                .expect("current schema visit")
                .active = Some(target);
            window.focus(&focus, cx);
            cx.notify();
        } else if key.key == "tab"
            && (key.modifiers == Modifiers::default() || key.modifiers == Modifiers::shift())
            && let Some(i) = form.active
            && let Some(row) = form.rows.get(i)
            && if key.modifiers.shift {
                row.caption.focus_handle(cx).is_focused(window)
            } else {
                row.row_focus.is_focused(window)
            }
        {
            // Edit and its exact list row are reciprocal even after a staged
            // rename or when any other column has the same display caption.
            form.scroll.scroll_to_item(i);
            let target = if key.modifiers.shift {
                row.row_focus.clone()
            } else {
                row.caption.focus_handle(cx)
            };
            window.focus(&target, cx);
            cx.notify();
        } else if key.key == "tab"
            && (key.modifiers == Modifiers::default() || key.modifiers == Modifiers::shift())
        {
            let controls = form.tab_order(cx);
            let index = controls.iter().position(|focus| focus.is_focused(window));
            let next = match (index, key.modifiers.shift) {
                (Some(i), false) => (i + 1) % controls.len(),
                (Some(i), true) => (i + controls.len() - 1) % controls.len(),
                (None, false) => 0,
                (None, true) => controls.len() - 1,
            };
            if let Some(i) = form
                .rows
                .iter()
                .position(|row| row.row_focus == controls[next])
            {
                form.scroll.scroll_to_item(i);
                // Traversing to a different exact column must update the
                // details and Tab destination just as arrow navigation does.
                self.variables
                    .as_mut()
                    .and_then(|variables| variables.schema_columns.as_mut())
                    .expect("current schema visit")
                    .active = Some(i);
                cx.notify();
            }
            window.focus(&controls[next], cx);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn schema_columns_view(
        &self,
        editor: &SchemaColumns,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let active = editor.active;
        let keep_one_column = editor.revision.is_some() && editor.rows.len() == 1;
        let rows = editor.rows.iter().enumerate().map(|(i, row)| {
            let caption = row.caption.read(cx).value();
            // Use the existing row/AX label to disclose authored type and
            // nullability before selecting the column. The ordinal and painted
            // row token still distinguish identical schema entries.
            let nullability = locale.label(if row.nullable {
                Msg::Source("Nullable", "Cho phép null")
            } else {
                Msg::Source("Non-null", "Không cho phép null")
            });
            let title = format!(
                "{}. {} · {} · {}",
                i + 1,
                if caption.is_empty() {
                    locale.label(Msg::Source("Unnamed column", "Cột chưa có tên"))
                } else {
                    caption
                },
                type_label(row.kind),
                nullability,
            );
            schema_button(
                theme,
                format!("schema-column-{i}"),
                &row.row_focus,
                title,
                &editor.token,
                SchemaAction::Select(Rc::clone(&row.token)),
                cx,
            )
            .aria_toggled(toggled(active == Some(i)))
            .aria_keyshortcuts(match (i > 0, i + 1 < editor.rows.len()) {
                (true, true) => "ArrowUp ArrowDown Home End Enter Alt+ArrowUp Alt+ArrowDown Delete",
                (true, false) => "ArrowUp ArrowDown Home End Enter Alt+ArrowUp Delete",
                (false, true) => "ArrowUp ArrowDown Home End Enter Alt+ArrowDown Delete",
                (false, false) if keep_one_column => "Enter",
                (false, false) => "Enter Delete",
            })
            .aria_description(locale.label(Msg::Source(
                "Use arrows, Home or End to choose a column. Enter edits its name. Alt with Up or Down moves it. Delete stages removal when available.",
                "Dùng phím mũi tên, Home hoặc End để chọn cột. Enter sửa tên. Alt cùng phím lên hoặc xuống để di chuyển. Delete đánh dấu xóa nếu được phép.",
            )))
            .when(active == Some(i), |button| button.bg(rgb(theme.selection)))
        });
        let footer = |key: &str, tag: Msg, focus: &FocusHandle, action: SchemaAction| {
            let button = schema_button(
                theme,
                key.into(),
                focus,
                locale.label(tag).to_owned(),
                &editor.token,
                action.clone(),
                cx,
            );
            match action {
                SchemaAction::Cancel => crate::ui::dialog::secondary(theme, button),
                SchemaAction::Apply => crate::ui::dialog::primary(theme, button),
                _ => button,
            }
        };
        let notice = locale.label(if editor.has_unsaved_name(cx) {
            LONG_NAME
        } else if editor.recalled && !editor.dirty(cx) {
            FROM_STEPS
        } else if keep_one_column {
            KEEP_ONE_COLUMN
        } else {
            SAVED_WITH_STEPS
        });
        let dialog = div()
            .id("define-columns-dialog")
            .debug_selector(|| "define-columns-dialog".into())
            .role(Role::Dialog)
            .aria_label(locale.label(DEFINE_COLUMNS))
            .on_key_down(cx.listener(Self::schema_keys))
            .w(px(480.))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(DEFINE_COLUMNS)),
            )
            .child(div().flex_none().truncate().child(editor.title.clone()))
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .id("schema-metadata-notice")
                    .role(Role::Note)
                    .aria_label(notice)
                    .when(keep_one_column, |notice| {
                        notice.debug_selector(|| "schema-keep-one-column".into())
                    })
                    .child(notice),
            )
            .child(
                div()
                    .id("define-columns-list")
                    .overflow_y_scroll()
                    .track_scroll(&editor.scroll)
                    .min_h_0()
                    .max_h(px(120.))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .when_some(editor.row(), |body, row| {
                let current_token = Rc::clone(&row.token);
                let kinds = SESSION_SCHEMA_COLUMN_KINDS
                    .into_iter()
                    .zip(&editor.kinds)
                    .enumerate()
                    .map(|(i, (kind, focus))| {
                        schema_button(
                            theme,
                            format!("schema-type-{i}"),
                            focus,
                            type_label(kind).to_owned(),
                            &editor.token,
                            SchemaAction::Kind(Rc::clone(&row.token), kind),
                            cx,
                        )
                        .aria_toggled(toggled(row.kind == kind))
                        .when(row.kind == kind, |button| button.bg(rgb(theme.selection)))
                    });
                body.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(row.caption.clone())
                        .child(div().flex().flex_wrap().gap_1().children(kinds))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    footer(
                                        "schema-nullable",
                                        NULLABLE,
                                        &editor.nullable,
                                        SchemaAction::Nullable(Rc::clone(&row.token)),
                                    )
                                    .aria_toggled(toggled(row.nullable))
                                    .when(row.nullable, |button| button.bg(rgb(theme.selection))),
                                )
                                .when(active.is_some_and(|i| i > 0), |row| {
                                    row.child(footer(
                                        "schema-up",
                                        UP,
                                        &editor.up,
                                        SchemaAction::Up(Rc::clone(&current_token)),
                                    ))
                                })
                                .when(active.is_some_and(|i| i + 1 < editor.rows.len()), |row| {
                                    row.child(footer(
                                        "schema-down",
                                        DOWN,
                                        &editor.down,
                                        SchemaAction::Down(Rc::clone(&current_token)),
                                    ))
                                })
                                .when(editor.may_remove_column(), |controls| {
                                    controls.child(footer(
                                        "schema-remove",
                                        REMOVE,
                                        &editor.remove,
                                        SchemaAction::Remove(Rc::clone(&row.token)),
                                    ))
                                })
                                .when_some(editor.field_reset(cx), |controls, (_, staged)| {
                                    controls.child(
                                        footer(
                                            "schema-reset-fields",
                                            RESET_FIELDS,
                                            &editor.reset_fields,
                                            SchemaAction::ResetFields(Rc::clone(&row.token), staged),
                                        )
                                        .aria_description(locale.label(Msg::Source(
                                            "Restore this column’s name, type and nullability since opening. Keep its position and edits to other columns.",
                                            "Khôi phục tên, kiểu và thiết lập null của cột này như lúc mở. Giữ vị trí cột và các chỉnh sửa ở cột khác.",
                                        ))),
                                    )
                                }),
                        ),
                )
            })
            .children(self.header_file_state(editor, theme, px(54.)))
            .when_some(editor.error, |body, error| {
                let error = locale.label(error);
                body.child(
                    div()
                        .id("schema-columns-error")
                        .role(Role::Alert)
                        .aria_label(error)
                        .text_color(rgb(theme.danger))
                        .child(error),
                )
            })
            .child(
                crate::ui::dialog::footer()
                    .when(editor.rows.len() < MAX_SESSION_SCHEMA_COLUMNS, |row| {
                        row.child(footer("schema-add", ADD, &editor.add, SchemaAction::Add))
                    })
                    .when(editor.header.is_some(), |row| {
                        row.child(
                            footer(
                                "schema-from-file",
                                FROM_FILE,
                                &editor.from_file_focus,
                                SchemaAction::FromFile,
                            )
                            .aria_description(locale.label(FROM_FILE_HINT)),
                        )
                    })
                    .when(editor.can_undo && !editor.dirty(cx), |row| {
                        row.child(footer(
                            "schema-undo",
                            UNDO,
                            &editor.undo,
                            SchemaAction::Undo,
                        ))
                    })
                    .child(footer(
                        "schema-cancel",
                        Msg::Cancel,
                        &editor.cancel,
                        SchemaAction::Cancel,
                    ))
                    .child(footer(
                        "schema-apply",
                        Msg::Apply,
                        &editor.apply,
                        SchemaAction::Apply,
                    )),
            );
        div()
            .size_full()
            .occlude()
            .p_1()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.ink))
            .font_family(super::super::adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(dialog)
    }
}

fn schema_button(
    theme: Theme,
    key: String,
    focus: &FocusHandle,
    text: String,
    token: &Rc<()>,
    action: SchemaAction,
    cx: &Context<Studio>,
) -> Stateful<Div> {
    let key_selector = key.clone();
    let click_token = Rc::clone(token);
    let keyboard_token = Rc::clone(token);
    let click = action.clone();
    button_base(theme, key)
        .when(!matches!(action, SchemaAction::Apply), |item| {
            item.hover(move |d| d.bg(rgb(theme.hover)))
        })
        .debug_selector(move || key_selector.clone())
        .track_focus(focus)
        .key_context("ActivateChoice")
        .aria_label(text.clone())
        .px_2()
        .child(text)
        .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
            this.schema_action(&keyboard_token, action.clone(), w, c);
        }))
        .on_click(cx.listener(move |this, _, w, c| {
            this.schema_action(&click_token, click.clone(), w, c);
        }))
}

fn schema_error(error: DefineColumnsError) -> Msg {
    match error {
        DefineColumnsError::Busy | DefineColumnsError::StaleDraft => Msg::Source(
            "The input or schema changed. Close and reopen Define columns.",
            "Đầu vào hoặc lược đồ đã đổi. Hãy đóng rồi mở lại Định nghĩa cột.",
        ),
        DefineColumnsError::NoUndo => Msg::Source(
            "There is no column change to undo.",
            "Không có thay đổi cột để hoàn tác.",
        ),
        DefineColumnsError::UnsupportedSource | DefineColumnsError::Provider(_) => Msg::Source(
            "The column definition was not applied. Reopen it or check the column names and types.",
            "Không áp dụng được định nghĩa. Hãy mở lại hoặc kiểm tra tên và kiểu cột.",
        ),
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, VisualTestContext, size};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    #[gpui::test]
    fn columns_review_lists_type_and_nullability_for_equal_captions_before_selection(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"typed_column_review","name":"Typed column review",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        for (locale, width, required, optional) in [
            (Locale::En, 960., "Non-null", "Nullable"),
            (Locale::Vi, 420., "Không cho phép null", "Cho phép null"),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(570.)));
            cx.simulate_accessibility_activation();
            let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
                panic!("synthetic input fixture must be editable");
            };
            let before = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(draft))),
                    "Typed schema review",
                    w,
                    c,
                );
                w.activate_window();
                s.open_variables(w, c);
                s.document.editable().unwrap().workflow_bytes()
            });
            let settle = |cx: &mut VisualTestContext| {
                for _ in 0..3 {
                    cx.run_until_parked();
                    cx.update(|w, c| {
                        w.refresh();
                        w.draw(c).clear(c);
                        w.simulate_next_frame(c);
                    });
                }
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let hit = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("missing {selector}"));
                cx.simulate_click(hit.center(), Modifiers::default());
                settle(cx);
            };
            cx.simulate_keystrokes("alt-i");
            settle(cx);
            click(cx, "define-columns-rows");
            for _ in 0..2 {
                click(cx, "schema-add");
                cx.simulate_input("Order");
                settle(cx);
            }
            click(cx, "schema-type-1");
            click(cx, "schema-nullable");
            click(cx, "schema-apply");
            click(cx, "define-columns-rows");
            cx.update(|w, app| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let rows = tree["nodes"].as_object().unwrap();
                for caption in [
                    format!("1. Order · Text · {required}"),
                    format!("2. Order · Boolean · {optional}"),
                ] {
                    assert!(
                        rows.values().any(|node| node["aria"]["label"] == caption),
                        "SCHEMA_ROW_TYPE_NOT_DISCLOSED: {caption}"
                    );
                }
                let s = studio.read(app);
                let schema = s.begin_define_columns(&Id::new("rows").unwrap()).unwrap();
                assert_ne!(schema.columns[0].0, schema.columns[1].0);
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
            });
            click(cx, "schema-cancel");
            assert!(cx.debug_bounds("define-columns-dialog").is_none());
        }
    }

    #[gpui::test]
    fn workflow_input_schema_edits_only_authenticated_session_metadata(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(900.), px(640.)));
        let wire = json!({
            "schema_version":1,"workflow_id":"native_column_schema","name":"Synthetic DataTable",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[
                {"id":"rows","name":"Rows","type":"DataTable","scope":"input"},
                {"id":"source","name":"Text input","type":"Text","scope":"input"},
                {"id":"local_table","name":"Local rows","type":"DataTable","scope":"local"}
            ]
        });
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("valid declared Workflow Input DataTable");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                crate::model::Document::Editable(Box::new(crate::model::Draft::new(draft))),
                "Synthetic DataTable",
                w,
                c,
            );
            s.locale = Locale::Vi;
            s.open_variables(w, c);
        });
        cx.run_until_parked();
        let table = Id::new("rows").unwrap();
        let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let bounds = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            cx.simulate_click(bounds.center(), Modifiers::default());
            cx.run_until_parked();
        };
        assert!(cx.debug_bounds("define-columns-local_table").is_none());
        cx.simulate_input("Staged declaration");
        cx.simulate_keystrokes("alt-i");
        cx.run_until_parked();
        assert!(cx.debug_bounds("define-columns-source").is_none());
        assert!(
            cx.debug_bounds("define-columns-rows").is_some(),
            "an explicit Define columns control must be offered for the declared Workflow Input DataTable"
        );
        click(cx, "define-columns-rows");
        assert!(cx.debug_bounds("define-columns-dialog").is_some());
        click(cx, "schema-add");
        click(cx, "schema-cancel");
        assert!(studio.read_with(cx, |s, c| {
            let form = s.variables.as_ref().unwrap();
            form.name.read(c).value() == "Staged declaration"
                && s.begin_define_columns(&table).unwrap().columns.is_empty()
        }));

        click(cx, "define-columns-rows");
        click(cx, "schema-add");
        click(cx, "schema-apply"); // A blank candidate must not issue metadata.
        assert!(studio.read_with(cx, |s, _| {
            s.variables
                .as_ref()
                .unwrap()
                .schema_columns
                .as_ref()
                .unwrap()
                .error
                .is_some()
                && s.begin_define_columns(&table).unwrap().columns.is_empty()
        }));
        studio.update_in(cx, |s, w, c| {
            let editor = s
                .variables
                .as_ref()
                .unwrap()
                .schema_columns
                .as_ref()
                .unwrap();
            w.focus(&editor.initial_focus(c), c);
        });
        cx.simulate_input("Original");
        click(cx, "schema-apply");
        let first = studio.read_with(cx, |s, _| {
            let seed = s.begin_define_columns(&table).unwrap();
            assert!(seed.revision.is_some() && seed.can_undo);
            assert_eq!(seed.columns.len(), 1);
            assert_eq!(&seed.columns[0].1.caption, "Original");
            seed.columns[0].0.clone()
        });

        click(cx, "define-columns-rows");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Renamed");
        click(cx, "schema-add");
        cx.simulate_input("Flag");
        click(cx, "schema-type-1");
        click(cx, "schema-nullable");
        click(cx, "schema-up");
        click(cx, "schema-apply");
        let revision = studio.read_with(cx, |s, _| {
            let seed = s.begin_define_columns(&table).unwrap();
            assert_eq!(seed.columns.len(), 2);
            assert_eq!(seed.columns[0].1.kind, Scalar::Boolean);
            assert!(seed.columns[0].1.nullable);
            assert_eq!(seed.columns[1].0, first);
            assert_eq!(seed.columns[1].1.caption, "Renamed");
            seed.revision
        });
        click(cx, "define-columns-rows");
        click(cx, "schema-remove");
        click(cx, "schema-cancel");
        assert!(
            studio.read_with(cx, |s, _| s.begin_define_columns(&table).unwrap().revision
                == revision)
        );
        click(cx, "define-columns-rows");
        click(cx, "schema-undo");
        studio.read_with(cx, |s, _| {
            let seed = s.begin_define_columns(&table).unwrap();
            assert_eq!(seed.columns.len(), 1);
            assert_eq!(seed.columns[0].0, first);
            assert_eq!(seed.columns[0].1.caption, "Original");
            assert_ne!(
                seed.revision, revision,
                "Undo must publish a fresh revision"
            );
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }

    #[gpui::test]
    fn schema_column_keyboard_navigation_renames_one_exact_duplicate_caption_and_undoes(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"exact_keyboard_columns","name":"Input table",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"table","name":"Input table","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        for (locale, viewport, caption) in [
            (Locale::En, size(px(1100.), px(760.)), "Exact column"),
            (Locale::Vi, size(px(352.), px(520.)), "Cột đã chọn"),
        ] {
            let OpenedWorkflow::Editable(decoded) = decode(&wire).unwrap() else {
                panic!("valid synthetic Workflow Input DataTable");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(size(px(1100.), px(760.)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(decoded))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            test.simulate_keystrokes("alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-table");
            for _ in 0..8 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-apply");
            let initial = studio.read_with(test, |s, _| {
                let seed = s.begin_define_columns(&table).unwrap();
                assert_eq!(seed.columns.len(), 8);
                assert!(seed.columns.windows(2).all(|rows| rows[0].0 != rows[1].0));
                assert!(
                    seed.columns
                        .iter()
                        .all(|(_, spec)| spec.caption == "Same caption")
                );
                seed.columns
            });

            click(test, "define-columns-table");
            test.simulate_resize(viewport);
            settle(test);
            test.simulate_keystrokes("shift-tab");
            settle(test);
            test.update(|w, app| {
                let editor = studio
                    .read(app)
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                assert!(
                    editor.rows[0].row_focus.is_focused(w),
                    "Shift+Tab returns to the exact edited column, not the last equal caption"
                );
                assert_eq!(editor.row().unwrap().id.as_ref(), Some(&initial[0].0));
                assert!(editor.scroll.bounds().size.height > px(0.));
            });
            test.simulate_keystrokes("end");
            settle(test);
            let last = test.debug_bounds("schema-column-7").unwrap();
            test.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                let editor = form.schema_columns.as_ref().unwrap();
                assert_eq!(editor.active, Some(7));
                assert_eq!(editor.row().unwrap().id.as_ref(), Some(&initial[7].0));
                assert!(editor.rows[7].row_focus.is_focused(w));
                assert!(editor.scroll.bounds().contains(&last.center()));
            });
            test.simulate_keystrokes("up");
            settle(test);
            test.simulate_keystrokes("enter ctrl-a");
            test.simulate_input(caption);
            test.simulate_keystrokes("home end");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let editor = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                let row = editor.row().unwrap();
                assert_eq!(editor.active, Some(6));
                assert_eq!(row.id.as_ref(), Some(&initial[6].0));
                assert!(row.caption.focus_handle(app).is_focused(w));
                assert_eq!(row.caption.read(app).value(), caption);
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });
            test.simulate_keystrokes("shift-tab tab");
            settle(test);
            test.update(|w, app| {
                let editor = studio
                    .read(app)
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                assert!(
                    editor
                        .row()
                        .unwrap()
                        .caption
                        .focus_handle(app)
                        .is_focused(w)
                );
            });
            click(test, "schema-apply");
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                let result = s.begin_define_columns(&table).unwrap().columns;
                let mut exact = initial.clone();
                exact[6].1.caption = caption.into();
                assert_eq!(result, exact);
                assert_eq!(snapshot(s, app), before);
            });

            click(test, "define-columns-table");
            click(test, "schema-undo");
            studio.read_with(test, |s, app| {
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn schema_column_tab_keeps_details_and_editing_on_the_exact_focused_row(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"tab_exact_column","name":"Tab exact column",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("rows").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        for (locale, viewport, edited) in [
            (Locale::En, size(px(1100.), px(760.)), "Second column"),
            (Locale::Vi, size(px(352.), px(520.)), "Cột thứ hai"),
        ] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("editable Workflow Input DataTable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(size(px(1100.), px(760.)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                    "Column fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-rows");
            for _ in 0..3 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-type-1");
            click(test, "schema-apply");
            let initial = studio.read_with(test, |s, _| {
                let columns = s.begin_define_columns(&table).unwrap().columns;
                assert_eq!(columns.len(), 3);
                assert!(columns.windows(2).all(|pair| pair[0].0 != pair[1].0));
                assert_eq!(columns[1].1.caption, columns[2].1.caption);
                assert_ne!(columns[1].1.kind, columns[2].1.kind);
                columns
            });
            let edit_second = |test: &mut VisualTestContext| {
                test.simulate_resize(size(px(1100.), px(760.)));
                settle(test);
                click(test, "define-columns-rows");
                test.simulate_resize(viewport);
                settle(test);
                test.simulate_keystrokes("shift-tab end");
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let editor = s
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap();
                    assert!(editor.rows[2].row_focus.is_focused(w));
                    assert_eq!(editor.row().unwrap().id.as_ref(), Some(&initial[2].0));
                });

                test.simulate_keystrokes("shift-tab");
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let editor = s
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap();
                    assert!(editor.rows[1].row_focus.is_focused(w));
                    assert_eq!(
                        editor.row().unwrap().id.as_ref(),
                        Some(&initial[1].0),
                        "R3_SCHEMA_TAB_DETAILS_COLUMN_MISMATCH"
                    );
                });

                test.simulate_keystrokes("tab ctrl-a");
                test.simulate_input(edited);
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let editor = s
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap();
                    let row = editor.row().unwrap();
                    assert!(row.caption.focus_handle(app).is_focused(w));
                    assert_eq!(row.id.as_ref(), Some(&initial[1].0));
                    assert_eq!(row.caption.read(app).value(), edited);
                    assert_eq!(editor.rows[2].caption.read(app).value(), "Same caption");
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            let assert_return = |test: &mut VisualTestContext, expected| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                    assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, expected);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            edit_second(test);
            test.simulate_keystrokes("escape");
            settle(test);
            assert_return(test, initial.clone());

            edit_second(test);
            click(test, "schema-apply");
            let mut expected = initial.clone();
            expected[1].1.caption = edited.into();
            assert_return(test, expected);

            test.simulate_resize(size(px(1100.), px(760.)));
            settle(test);
            click(test, "define-columns-rows");
            click(test, "schema-undo");
            assert_return(test, initial.clone());
        }
    }

    #[gpui::test]
    fn schema_column_keyboard_reorder_keeps_exact_id_until_apply_and_undo(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"reorder_columns","name":"Reorder columns",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"table","name":"Input table","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        let wide = size(px(1100.), px(760.));
        for (locale, viewport) in [(Locale::En, wide), (Locale::Vi, size(px(352.), px(520.)))] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("editable Workflow Input DataTable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(wide);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                    "Exact schema reorder",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-table");
            for _ in 0..3 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-type-1");
            click(test, "schema-nullable");
            click(test, "schema-apply");
            let initial = studio.read_with(test, |s, _| {
                let columns = s.begin_define_columns(&table).unwrap().columns;
                assert_eq!(columns.len(), 3);
                assert_eq!(columns[1].1.caption, columns[2].1.caption);
                assert_ne!(columns[1].0, columns[2].0);
                assert_ne!(columns[1].1.kind, columns[2].1.kind);
                assert!(columns[2].1.nullable);
                columns
            });
            let open = |test: &mut VisualTestContext| {
                test.simulate_resize(wide);
                settle(test);
                click(test, "define-columns-table");
                test.simulate_resize(viewport);
                settle(test);
                test.simulate_keystrokes("shift-tab end");
                settle(test);
            };
            let assert_order = |test: &mut VisualTestContext, order: [usize; 3], active: usize| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    let editor = form.schema_columns.as_ref().unwrap();
                    let actual: Vec<_> = editor
                        .rows
                        .iter()
                        .map(|row| (row.id.clone().unwrap(), row.spec(app)))
                        .collect();
                    assert_eq!(
                        actual,
                        order.map(|i| initial[i].clone()),
                        "R3_SCHEMA_KEYBOARD_REORDER_MISSING"
                    );
                    assert_eq!(editor.active, Some(active));
                    assert!(editor.rows[active].row_focus.is_focused(w));
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            let press = |test: &mut VisualTestContext, key, is_held| {
                let keystroke = gpui::Keystroke::parse(key).unwrap();
                test.simulate_event(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                test.simulate_event(gpui::KeyUpEvent { keystroke });
                settle(test);
            };
            let assert_return = |test: &mut VisualTestContext, expected| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                    assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, expected);
                    assert_eq!(snapshot(s, app), before);
                });
            };

            open(test);
            assert_order(test, [0, 1, 2], 2);
            press(test, "alt-up", false);
            assert_order(test, [0, 2, 1], 1);
            press(test, "alt-up", true);
            assert_order(test, [0, 2, 1], 1);
            test.simulate_keystrokes("escape");
            settle(test);
            assert_return(test, initial.clone());

            open(test);
            press(test, "alt-up", false);
            press(test, "alt-up", false);
            assert_order(test, [2, 0, 1], 0);
            press(test, "alt-up", false);
            assert_order(test, [2, 0, 1], 0);
            press(test, "alt-down", false);
            assert_order(test, [0, 2, 1], 1);
            click(test, "schema-apply");
            assert_return(
                test,
                vec![initial[0].clone(), initial[2].clone(), initial[1].clone()],
            );

            open(test);
            click(test, "schema-undo");
            assert_return(test, initial.clone());
        }
    }

    #[gpui::test]
    fn schema_column_keyboard_delete_preserves_exact_survivor_and_stages_only(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"remove_column","name":"Remove column",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"table","name":"Input table","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        let press_delete = |test: &mut VisualTestContext, is_held| {
            let keystroke = gpui::Keystroke::parse("delete").unwrap();
            test.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            });
            test.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(test);
        };
        let wide = size(px(1100.), px(760.));
        for (locale, viewport) in [(Locale::En, wide), (Locale::Vi, size(px(352.), px(520.)))] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("editable Workflow Input DataTable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(wide);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                    "Exact column removal",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-table");
            for _ in 0..3 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-type-1");
            click(test, "schema-nullable");
            click(test, "schema-apply");
            let initial =
                studio.read_with(test, |s, _| s.begin_define_columns(&table).unwrap().columns);
            assert_eq!(initial.len(), 3);
            assert_eq!(initial[1].1.caption, initial[2].1.caption);
            assert_ne!(initial[1].0, initial[2].0);
            assert_ne!(initial[1].1.kind, initial[2].1.kind);

            let open_middle = |test: &mut VisualTestContext| {
                test.simulate_resize(wide);
                settle(test);
                click(test, "define-columns-table");
                test.simulate_resize(viewport);
                settle(test);
                test.simulate_keystrokes("shift-tab end up");
                settle(test);
            };
            let assert_staged = |test: &mut VisualTestContext, kept: &[usize], current| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let pane = s
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap();
                    let rows: Vec<_> = pane
                        .rows
                        .iter()
                        .map(|row| (row.id.clone().unwrap(), row.spec(app)))
                        .collect();
                    assert_eq!(
                        rows,
                        kept.iter()
                            .map(|&index| initial[index].clone())
                            .collect::<Vec<_>>(),
                        "R3_SCHEMA_KEYBOARD_DELETE_DID_NOT_STAGE_EXACT_COLUMN"
                    );
                    assert_eq!(pane.active, Some(current));
                    assert!(pane.rows[current].row_focus.is_focused(w));
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            let assert_return = |test: &mut VisualTestContext, expected| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                    assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, expected);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            open_middle(test);
            assert_staged(test, &[0, 1, 2], 1);
            press_delete(test, false);
            assert_staged(test, &[0, 2], 1);
            press_delete(test, true);
            assert_staged(test, &[0, 2], 1);
            press_delete(test, false);
            assert_staged(test, &[0], 0);
            press_delete(test, false);
            assert_staged(test, &[0], 0);
            test.simulate_keystrokes("tab home");
            settle(test);
            press_delete(test, false);
            test.update(|w, app| {
                let s = studio.read(app);
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                let row = pane.row().unwrap();
                assert!(row.caption.focus_handle(app).is_focused(w));
                assert_eq!(pane.rows.len(), 1);
                assert_eq!(row.caption.read(app).value(), "ame caption");
            });
            test.simulate_keystrokes("escape");
            settle(test);
            assert_return(test, initial.clone());

            open_middle(test);
            press_delete(test, false);
            assert_staged(test, &[0, 2], 1);
            click(test, "schema-apply");
            assert_return(test, vec![initial[0].clone(), initial[2].clone()]);
            let applied_revision = studio.read_with(test, |s, _| {
                s.begin_define_columns(&table).unwrap().revision
            });
            test.simulate_resize(wide);
            settle(test);
            click(test, "define-columns-table");
            click(test, "schema-undo");
            let restored = studio.read_with(test, |s, _| s.begin_define_columns(&table).unwrap());
            assert_ne!(restored.revision, applied_revision);
            assert_eq!(restored.columns.len(), initial.len());
            assert_eq!(restored.columns[0], initial[0]);
            assert_eq!(restored.columns[2], initial[2]);
            assert_eq!(restored.columns[1].1, initial[1].1);
            assert!(initial.iter().all(|(id, _)| id != &restored.columns[1].0));
            assert_return(test, restored.columns);
        }
    }

    #[gpui::test]
    fn schema_column_focused_survivor_stays_revealed_through_responsive_reflow(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"reflow_columns","name":"Reflow columns",
            "revision":7,"resources":[],"subflows":[], "layout":{"positions":{}}, "body":[],
            "variables":[{"id":"table","name":"Input table","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        let wide = size(px(1100.), px(760.));
        for (locale, compact_width) in [(Locale::En, px(520.)), (Locale::Vi, px(352.))] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("editable Workflow Input DataTable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(wide);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                    "Exact schema reflow",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-table");
            for _ in 0..10 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-apply");
            let initial =
                studio.read_with(test, |s, _| s.begin_define_columns(&table).unwrap().columns);
            assert_eq!(initial.len(), 10);
            assert_eq!(initial[8].1.caption, initial[9].1.caption);
            assert_ne!(initial[8].0, initial[9].0);
            click(test, "define-columns-table");

            let aperture = |test: &mut VisualTestContext| {
                studio.read_with(test, |s, _| {
                    s.variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap()
                        .scroll
                        .bounds()
                })
            };
            // Measure the actual wrapping at the narrow width, then choose a
            // target with positive room for the row but a much shorter list.
            test.simulate_resize(size(compact_width, wide.height));
            settle(test);
            let dialog = test.debug_bounds("define-columns-dialog").unwrap();
            let chrome_height = dialog.size.height - aperture(test).size.height;
            let row_height = test.debug_bounds("schema-column-0").unwrap().size.height;
            let compact = size(compact_width, chrome_height + row_height + px(26.));
            test.simulate_resize(wide);
            settle(test);
            test.simulate_keystrokes("shift-tab end up");
            settle(test);
            test.simulate_keystrokes("delete");
            settle(test);
            let stock_wide_row = test.debug_bounds("schema-column-8").unwrap();
            let wide_aperture = aperture(test);
            assert!(wide_aperture.contains(&stock_wide_row.center()));
            let assert_survivor = |test: &mut VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    let pane = form.schema_columns.as_ref().unwrap();
                    assert_eq!(pane.rows.len(), 9);
                    let row = pane.row().unwrap();
                    assert_eq!(row.id.as_ref(), Some(&initial[9].0));
                    assert!(row.row_focus.is_focused(w));
                    assert!(pane.dirty(app));
                    assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                    assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            assert_survivor(test);

            test.simulate_resize(compact);
            settle(test);
            assert_survivor(test);
            let resized_aperture = aperture(test);
            let survivor = test.debug_bounds("schema-column-8").unwrap();
            assert!(resized_aperture.size.height >= survivor.size.height);
            assert!(resized_aperture.size.height < wide_aperture.size.height);
            assert!(
                resized_aperture.contains(&survivor.center()),
                "R3_SCHEMA_FOCUSED_SURVIVOR_CLIPPED_AFTER_REFLOW: {resized_aperture:?}, row {survivor:?}"
            );

            // Reflow while editing a caption must not redirect input to the row
            // or implicitly apply the parked removal.
            test.simulate_keystrokes("tab ctrl-a");
            test.simulate_input("Exact surviving column");
            settle(test);
            test.simulate_resize(wide);
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                let row = pane.row().unwrap();
                assert_eq!(row.id.as_ref(), Some(&initial[9].0));
                assert!(row.caption.focus_handle(app).is_focused(w));
                assert_eq!(row.caption.read(app).value(), "Exact surviving column");
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn schema_column_reset_discards_only_the_exact_selected_field_edits(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"reset_column_fields","name":"Reset a column",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"table","name":"Input table","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        let wide = size(px(1100.), px(760.));
        for (locale, viewport, kept) in [
            (Locale::En, wide, "Keep this staged edit"),
            (Locale::Vi, size(px(352.), px(520.)), "Giữ thay đổi này"),
        ] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("editable Workflow Input DataTable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(wide);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                    "Exact column reset",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            test.simulate_input("Unfinished declaration");
            settle(test);
            click(test, "define-columns-table");
            for _ in 0..2 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            assert!(test.debug_bounds("schema-reset-fields").is_none());
            click(test, "schema-apply");
            let initial =
                studio.read_with(test, |s, _| s.begin_define_columns(&table).unwrap().columns);
            assert_eq!(initial.len(), 2);
            assert_eq!(initial[0].1, initial[1].1);
            assert_ne!(initial[0].0, initial[1].0);
            click(test, "define-columns-table");
            test.simulate_resize(viewport);
            settle(test);
            assert!(test.debug_bounds("schema-reset-fields").is_none());
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(kept);
            settle(test);
            assert!(
                test.debug_bounds("schema-reset-fields").is_some(),
                "R3_SCHEMA_RESET_FIELDS_NOT_OFFERED"
            );

            click(test, "schema-column-1");
            assert!(test.debug_bounds("schema-reset-fields").is_none());
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("Discard only this edit");
            settle(test);
            click(test, "schema-type-1");
            click(test, "schema-nullable");
            studio.read_with(test, |s, app| {
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                let row = pane.row().unwrap();
                assert_eq!(row.id.as_ref(), Some(&initial[1].0));
                assert_ne!(row.kind, initial[1].1.kind);
                assert_ne!(row.nullable, initial[1].1.nullable);
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });
            if locale == Locale::En {
                click(test, "schema-reset-fields");
            } else {
                click(test, "schema-column-1");
                for _ in 0..(SESSION_SCHEMA_COLUMN_KINDS.len() + 4) {
                    test.simulate_keystrokes("tab");
                }
                test.update(|w, app| {
                    let pane = studio
                        .read(app)
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_columns
                        .as_ref()
                        .unwrap();
                    assert!(pane.reset_fields.is_focused(w));
                });
                test.simulate_keystrokes("enter");
                settle(test);
            }
            assert!(test.debug_bounds("schema-reset-fields").is_none());
            test.update(|w, app| {
                let s = studio.read(app);
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                let row = pane.row().unwrap();
                assert_eq!(row.id.as_ref(), Some(&initial[1].0));
                assert!(row.caption.focus_handle(app).is_focused(w));
                assert_eq!(row.spec(app), initial[1].1);
                assert_eq!(pane.rows[0].caption.read(app).value(), kept);
                assert!(pane.dirty(app));
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });

            click(test, "schema-apply");
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.schema_columns.is_none() && form.schema_trigger.is_focused(w));
                assert_eq!(form.name.read(app).value(), "Unfinished declaration");
                let mut expected = initial.clone();
                expected[0].1.caption = kept.into();
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, expected);
                assert_eq!(snapshot(s, app), before);
            });
            test.simulate_resize(wide);
            settle(test);
            click(test, "define-columns-table");
            click(test, "schema-undo");
            studio.read_with(test, |s, app| {
                assert_eq!(s.begin_define_columns(&table).unwrap().columns, initial);
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn committed_schema_keeps_last_column_and_ignores_stale_remove(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"last_column_guard","name":"Synthetic table",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let bounds = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            cx.simulate_click(bounds.center(), Modifiers::default());
            cx.run_until_parked();
        };
        let table = Id::new("rows").unwrap();
        for (locale, width) in [(Locale::En, 900.), (Locale::Vi, 420.)] {
            cx.simulate_resize(size(px(width), px(640.)));
            let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
                panic!("synthetic Workflow Input DataTable");
            };
            studio.update_in(cx, |s, w, c| {
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(draft))),
                    "Fresh Variables visit",
                    w,
                    c,
                );
                s.locale = locale;
                s.open_variables(w, c);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("alt-i");
            cx.run_until_parked();
            let before =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());

            click(cx, "define-columns-rows");
            click(cx, "schema-add");
            click(cx, "schema-remove");
            assert!(cx.debug_bounds("schema-column-0").is_none());
            assert!(cx.debug_bounds("schema-keep-one-column").is_none());
            click(cx, "schema-add");
            cx.simulate_input("Original");
            click(cx, "schema-apply");
            let (column, revision) = studio.read_with(cx, |s, _| {
                let seed = s.begin_define_columns(&table).unwrap();
                (seed.columns[0].0.clone(), seed.revision.unwrap())
            });

            click(cx, "define-columns-rows");
            let hint = cx.debug_bounds("schema-keep-one-column").unwrap();
            let dialog = cx.debug_bounds("define-columns-dialog").unwrap();
            assert!(dialog.contains(&hint.center()));
            assert!(cx.debug_bounds("schema-remove").is_none());
            studio.update_in(cx, |s, w, c| {
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                w.focus(&pane.nullable, c);
            });
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                let pane = studio
                    .read(c)
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                assert!(pane.add.is_focused(w));
            });

            click(cx, "schema-add");
            // Capture the original row's eligible callback while there are two
            // rows, then let the painted Remove control delete the staged row.
            click(cx, "schema-column-0");
            assert!(cx.debug_bounds("schema-remove").is_some());
            let (pane_token, row_token) = studio.read_with(cx, |s, _| {
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                (
                    Rc::clone(&pane.token),
                    Rc::clone(&pane.row().unwrap().token),
                )
            });
            click(cx, "schema-column-1");
            click(cx, "schema-remove");
            assert!(cx.debug_bounds("schema-remove").is_none());
            studio.update_in(cx, |s, w, c| {
                s.schema_action(&pane_token, SchemaAction::Remove(row_token), w, c);
                let pane = s
                    .variables
                    .as_ref()
                    .unwrap()
                    .schema_columns
                    .as_ref()
                    .unwrap();
                assert_eq!(pane.rows.len(), 1);
                assert_eq!(pane.row().unwrap().id.as_ref(), Some(&column));
                assert!(!pane.dirty(c));
            });

            // Cancel a real draft edit. The schema and the workflow stay intact.
            click(cx, "schema-add");
            cx.simulate_input("Discarded");
            click(cx, "schema-cancel");
            studio.read_with(cx, |s, _| {
                let seed = s.begin_define_columns(&table).unwrap();
                assert_eq!(seed.revision.as_ref(), Some(&revision));
                assert_eq!(seed.columns.len(), 1);
                assert_eq!(seed.columns[0].0, column);
                assert_eq!(seed.columns[0].1.caption, "Original");
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod activation_tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, VisualTestContext, size};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    #[gpui::test]
    fn define_columns_keyboard_cannot_rebind_a_retired_variables_session_or_steal_new_focus(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"retired_define_columns","name":"Synthetic input",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"input"}]
        }))
        .unwrap();
        let replace = |cx: &mut VisualTestContext| {
            let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
                panic!("synthetic Workflow Input DataTable");
            };
            studio.update_in(cx, |s, w, c| {
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(draft))),
                    "Same bytes, new session",
                    w,
                    c,
                );
            });
            cx.run_until_parked();
        };
        for (locale, width) in [(Locale::En, 1320.), (Locale::Vi, 420.)] {
            replace(cx);
            cx.simulate_resize(size(px(width), px(640.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.open_variables(w, c);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("alt-i tab tab tab tab tab tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_trigger
                        .is_focused(w)
                )
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("define-columns-dialog").is_some());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .variables
                        .as_ref()
                        .unwrap()
                        .schema_trigger
                        .is_focused(w)
                )
            });

            // External replacement keeps the Variables host open but creates
            // a different authoring session, even at identical wire and revision.
            replace(cx);
            assert!(cx.debug_bounds("local-variables").is_some());
            assert!(
                cx.debug_bounds("define-columns-rows").is_none(),
                "retired Variables must not offer a new schema request in a same-wire replacement"
            );
            studio.update_in(cx, |s, w, c| {
                let name = s.variables.as_ref().unwrap().name.focus_handle(c);
                w.focus(&name, c);
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(studio.read_with(cx, |s, _| s.variables.is_none()));

            studio.update_in(cx, |s, w, c| s.open_variables(w, c));
            cx.run_until_parked();
            cx.simulate_keystrokes("alt-i tab tab tab tab tab tab enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("define-columns-dialog").is_some());
            // Issue the real modal close, then move to another actual Variables
            // control before the deferred visual restore runs.
            studio.update_in(cx, |s, w, c| {
                let form = s.variables.as_ref().unwrap();
                let token = Rc::clone(&form.schema_columns.as_ref().unwrap().token);
                let name = form.name.focus_handle(c);
                s.close_schema_columns(&token, w, c);
                w.focus(&name, c);
            });
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                assert!(
                    form.name.focus_handle(c).is_focused(w),
                    "deferred restore must not steal newer Variables focus"
                );
                assert!(
                    s.begin_define_columns(&Id::new("rows").unwrap())
                        .unwrap()
                        .columns
                        .is_empty()
                );
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
    }
}
