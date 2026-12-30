//! The exact authored Excel session forms. No Office, file or runtime operation.
use super::*;
use crate::catalog::{
    EXCEL_SESSION_CLOSE_ID, EXCEL_SESSION_CREATE_ID, EXCEL_SESSION_READ_RANGE_ID,
    excel_session_v1_fields,
};
use lensweft_editor::workflow::excel_session_lifecycle::excel_sessions_before;

// Only the mounted Excel form can stage these canonical directed fields.
impl crate::catalog::action_factory::ActionPresentation {
    pub(super) fn excel_session_insert_fields(&self) -> Option<&'static [Field]> {
        if self.identity.version != 1
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let canonical = excel_session_v1_fields(self.identity.id)?;
        (canonical.len() == self.fields().len()
            && self
                .fields()
                .iter()
                .zip(canonical)
                .all(|(row, field)| std::ptr::eq(row.descriptor, field)))
        .then_some(canonical)
    }

    pub(super) fn prepare_excel_session_insertion(
        &self,
        submitted: &[&Field],
        bindings: Bindings,
    ) -> Option<Action> {
        let expected = self.excel_session_insert_fields()?;
        if submitted.len() != expected.len()
            || !submitted
                .iter()
                .zip(expected)
                .all(|(row, field)| std::ptr::eq(*row, field))
        {
            return None;
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }
}

pub(super) const NOTICE: Msg = Msg::Source(
    "Authoring only. Excel and workbook files are not opened.",
    "Chỉ soạn quy trình. Không mở Excel hoặc tệp sổ làm việc.",
);
const NO_SESSION: Msg = Msg::Source(
    "No earlier open Excel session is available at this insertion point.",
    "Không có phiên Excel đang mở nào trước vị trí chèn này.",
);
const SELECT_SESSION: Msg = Msg::Source(
    "Choose an earlier Excel session.",
    "Chọn một phiên Excel trước đó.",
);
const NO_TABLE: Msg = Msg::Source(
    "No writable DataTable destination",
    "Không có mục dữ liệu DataTable đích có thể ghi",
);
const NAME_REQUIRED: Msg = Msg::Source(
    "Enter a unique local Excel session name without control characters.",
    "Nhập tên phiên Excel cục bộ duy nhất và không chứa ký tự điều khiển.",
);
const EXPLICIT_CLOSE: Msg = Msg::Source("Select Close without saving.", "Chọn Đóng mà không lưu.");
pub(super) const CLOSE_WITHOUT_SAVING: Msg =
    Msg::Source("Close without saving", "Đóng mà không lưu");

#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum RowKind {
    CreateLocal,
    ReadSession,
    Sheet,
    Range,
    Table,
    CloseSession,
    ClosePolicy,
}

impl RowKind {
    pub(super) fn for_field(entry: &Entry, field: &Field) -> Option<Self> {
        if !entry.excel_session_insert() {
            return None;
        }
        let idx = excel_session_v1_fields(entry.id)?
            .iter()
            .position(|canonical| std::ptr::eq(canonical, field))?;
        Some(match (entry.id, idx) {
            (EXCEL_SESSION_CREATE_ID, 0) => Self::CreateLocal,
            (EXCEL_SESSION_READ_RANGE_ID, 0) => Self::ReadSession,
            (EXCEL_SESSION_READ_RANGE_ID, 1) => Self::Sheet,
            (EXCEL_SESSION_READ_RANGE_ID, 2) => Self::Range,
            (EXCEL_SESSION_READ_RANGE_ID, 3) => Self::Table,
            (EXCEL_SESSION_CLOSE_ID, 0) => Self::CloseSession,
            (EXCEL_SESSION_CLOSE_ID, 1) => Self::ClosePolicy,
            _ => return None,
        })
    }

    pub(super) fn selector(self) -> &'static str {
        match self {
            Self::CreateLocal => "excel-session-create-local-name",
            Self::ReadSession => "excel-session-read-range-session",
            Self::Sheet => "excel-session-read-range-sheet",
            Self::Range => "excel-session-read-range-range",
            Self::Table => "excel-session-read-range-table",
            Self::CloseSession => "excel-session-close-session",
            Self::ClosePolicy => "excel-session-close-save-false",
        }
    }
}

pub(super) fn choices(entry: &Entry, draft: &Draft, target: &Target) -> Result<Vec<Id>, Msg> {
    if !entry.excel_session_insert() {
        return Err(Msg::FormStale);
    }
    let choices = excel_sessions_before(draft.document(), &target.slot).map_err(|error| {
        crate::model::bounded_authoring_error(lensweft_editor::workflow::DraftEditError::Edit(
            error,
        ))
    })?;
    match entry.id {
        EXCEL_SESSION_CREATE_ID => Ok(Vec::new()),
        EXCEL_SESSION_READ_RANGE_ID | EXCEL_SESSION_CLOSE_ID => {
            let ids = if entry.id == EXCEL_SESSION_READ_RANGE_ID {
                choices.readable_session_ids()
            } else {
                choices.closable_session_ids()
            };
            if ids.is_empty() {
                return Err(NO_SESSION);
            }
            if entry.id == EXCEL_SESSION_READ_RANGE_ID {
                let [_, _, _, output] = excel_session_v1_fields(entry.id).ok_or(Msg::FormStale)?
                else {
                    return Err(Msg::FormStale);
                };
                if !draft
                    .document()
                    .variables()
                    .iter()
                    .any(|item| item.validate_reference(output).is_ok())
                {
                    return Err(NO_TABLE);
                }
            }
            Ok(ids.to_vec())
        }
        _ => Err(Msg::FormStale),
    }
}

pub(super) fn read_range_literal_refusal(kind: RowKind, raw: &str) -> Option<Msg> {
    if !raw.trim().is_empty() {
        return None;
    }
    match kind {
        RowKind::Sheet => Some(Msg::Source("Enter a worksheet.", "Nhập tên trang tính.")),
        RowKind::Range => Some(Msg::Source("Enter a range.", "Nhập vùng ô.")),
        _ => None,
    }
}

pub(super) fn prepare(
    form: &BindingForm,
    draft: &mut Draft,
    target: &Target,
    locale: Locale,
    window: &mut Window,
    cx: &mut Context<Studio>,
) -> Result<bool, &'static str> {
    let stale = locale.label(Msg::FormStale);
    let selected = choices(form.entry, draft, target).map_err(|message| locale.label(message))?;
    let factory = present(ActionIdentity {
        id: form.entry.id,
        version: form.entry.version,
    })
    .map_err(|_| stale)?;
    let mut bindings = Bindings::default();
    let mut local = None;
    let vars = draft.document().variables();
    for (index, row) in form.rows.iter().enumerate() {
        let role = RowKind::for_field(form.entry, row.field).ok_or(stale)?;
        let refocus =
            |message: Msg, focus: &FocusHandle, window: &mut Window, cx: &mut Context<Studio>| {
                window.focus(focus, cx);
                form.reveal_focus(window, cx);
                locale.label(message)
            };
        match role {
            RowKind::CreateLocal => {
                let draft_local = row.active_local().ok_or(stale)?;
                if draft_local.declaration.scope != Scope::Local
                    || draft_local.declaration.ty != Scalar::ExcelSession
                    || !row.choices.is_empty()
                {
                    return Err(stale);
                }
                let name = draft_local.name.read(cx).value().trim();
                if name.is_empty() {
                    return Err(refocus(
                        NAME_REQUIRED,
                        &draft_local.name.focus_handle(cx),
                        window,
                        cx,
                    ));
                }
                bindings
                    .outputs
                    .insert(row.field.key.into(), draft_local.declaration.id.clone());
                local = Some(Variable {
                    name: name.to_owned(),
                    ..draft_local.declaration.clone()
                });
            }
            RowKind::ReadSession | RowKind::CloseSession => {
                let Some((id, _)) = row.selected().filter(|(id, _)| selected.contains(id)) else {
                    return Err(refocus(SELECT_SESSION, &row.focus, window, cx));
                };
                bindings
                    .inputs
                    .insert(row.field.key.into(), Input::Variable(id.clone()));
            }
            RowKind::Sheet | RowKind::Range => {
                let entity = row.literal().ok_or(stale)?;
                let raw = entity.read(cx).value();
                if let Some(message) = read_range_literal_refusal(role, raw) {
                    let reason = refocus(message, &entity.focus_handle(cx), window, cx);
                    if let Some(inline) = &form.inline_refusal {
                        inline.record(index, reason);
                    }
                    return Err(reason);
                }
                bindings
                    .inputs
                    .insert(row.field.key.into(), Input::Text(raw.to_owned()));
            }
            RowKind::Table => {
                let Some((id, _)) = row.selected().filter(|(id, _)| {
                    factory
                        .selected_writable_destination(row.field, vars, id)
                        .is_some()
                }) else {
                    return Err(refocus(Msg::SelectTable, &row.focus, window, cx));
                };
                bindings.outputs.insert(row.field.key.into(), id.clone());
            }
            RowKind::ClosePolicy => {
                if row.index != 1 {
                    return Err(refocus(EXPLICIT_CLOSE, &row.focus, window, cx));
                }
                bindings
                    .inputs
                    .insert(row.field.key.into(), Input::Boolean(false));
            }
        }
    }
    let submitted: Vec<_> = form.rows.iter().map(|row| row.field).collect();
    let action = factory
        .prepare_excel_session_insertion(&submitted, bindings)
        .ok_or(stale)?;
    if let Err(error) = draft.insert_excel_session_action(target, action, local) {
        if let Some(local) = form.rows.iter().find_map(Row::active_local) {
            window.focus(&local.name.focus_handle(cx), cx);
            form.reveal_focus(window, cx);
        }
        return Err(locale.label(crate::model::bounded_authoring_error(error)));
    }
    Ok(true)
}
