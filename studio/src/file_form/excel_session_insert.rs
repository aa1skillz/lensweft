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

const NO_SESSION: Msg = Msg::Source(
    "Open an Excel workbook in an earlier step first.",
    "Hãy mở một tệp Excel ở bước phía trước.",
);
const SELECT_SESSION: Msg = Msg::Source(
    "Choose an earlier Excel session.",
    "Chọn một phiên Excel trước đó.",
);
const NO_TABLE: Msg = Msg::Source(
    "There is no value for a table yet",
    "Chưa có mục dữ liệu cho bảng",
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
    let known = draft.values();
    let vars = known.as_slice();
    for (index, row) in form.rows.iter().enumerate() {
        let role = RowKind::for_field(form.entry, row.field).ok_or(stale)?;
        let refocus =
            |message: Msg, focus: &FocusHandle, window: &mut Window, cx: &mut Context<Studio>| {
                window.focus(focus, cx);
                form.reveal_focus(window, cx);
                locale.label(message)
            };
        if let Some(own) = row.active_local() {
            let key = row.field.key.into();
            bindings.outputs.insert(key, own.declaration.id.clone());
            continue;
        }
        match role {
            RowKind::CreateLocal => return Err(stale),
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
    draft
        .insert_excel_session_action(target, action)
        .map_err(|error| locale.label(crate::model::bounded_authoring_error(error)))?;
    Ok(true)
}

/// A bounded schematic of ordinary A1 addresses. Other range expressions
/// stay editable and go through the existing authoring checks unchanged.
fn cell(address: &str) -> Option<(usize, usize)> {
    let a = address.strip_prefix('$').unwrap_or(address);
    let split = a.find(|c: char| !c.is_ascii_alphabetic())?;
    if !(1..=3).contains(&split) {
        return None;
    }
    let (letters, digits) = a.split_at(split);
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let col = letters.bytes().fold(0usize, |n, b| {
        n * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    let row = digits.parse::<usize>().ok()?;
    (col <= 16384 && row <= 1048576).then_some((col, row))
}

fn column_name(mut n: usize) -> String {
    let mut label = String::new();
    while n > 0 {
        n -= 1;
        label.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    label
}

pub(super) fn range_map(value: &str, locale: Locale, t: Theme) -> Option<(String, Div)> {
    let value = value.trim();
    let (a, b) = value.split_once(':').unwrap_or((value, value));
    let (x, y) = cell(a)?;
    let (end, bottom) = cell(b)?;
    if end < x || bottom < y {
        return None;
    }
    let cols = end - x + 1;
    let rows = bottom - y + 1;
    let title = locale.label(Msg::Source("Map of the cells", "Sơ đồ vùng ô"));
    let tone = t.tone(crate::style::Family::Table);
    let axis = |start: usize, last: usize, limit: usize| {
        let mut labels = Vec::new();
        if start > 1 {
            labels.push(start - 1)
        }
        if last - start > 3 {
            labels.extend([start, start + 1, 0, last]);
        } else {
            labels.extend(start..=last);
        }
        if last < limit {
            labels.push(last + 1)
        }
        labels
    };
    let letters = axis(x, end, 16384);
    let numbers = axis(y, bottom, 1048576);
    let size = match locale {
        Locale::En => format!(
            "{rows} {} × {cols} {}",
            if rows == 1 { "row" } else { "rows" },
            if cols == 1 { "column" } else { "columns" }
        ),
        Locale::Vi => format!("{rows} dòng × {cols} cột"),
    };
    let tile = |text: String, active: bool, header: bool| {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(26.))
            .border_r_1()
            .border_b_1()
            .border_color(rgb(t.border))
            .when(header, |e| e.bg(rgb(t.panel)))
            .when(active, |e| e.bg(rgb(tone.fill)).text_color(rgb(tone.ink)))
            .when(header && active, |e| {
                e.font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .child(text)
    };
    let mut map = div()
        .id("excel-range-map")
        .debug_selector(|| "excel-range-map".into())
        .role(Role::Group)
        .aria_label(format!("{title}, {size}"))
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .border_l_1()
        .border_t_1()
        .border_color(rgb(t.border))
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(t.muted))
        .child(
            div()
                .flex()
                .child(tile(String::new(), false, true).w(px(44.)))
                .children(letters.iter().map(|&col| {
                    tile(
                        if col == 0 {
                            "…".into()
                        } else {
                            column_name(col)
                        },
                        col == 0 || (x..=end).contains(&col),
                        true,
                    )
                    .flex_1()
                })),
        );
    for n in numbers {
        let marked = n == 0 || (y..=bottom).contains(&n);
        map = map.child(
            div()
                .flex()
                .child(
                    tile(
                        if n == 0 { "…".into() } else { n.to_string() },
                        marked,
                        true,
                    )
                    .w(px(44.)),
                )
                .children(letters.iter().map(|&col| {
                    tile(
                        String::new(),
                        marked && (col == 0 || (x..=end).contains(&col)),
                        false,
                    )
                    .flex_1()
                })),
        );
    }
    Some((size, div().flex_none().child(map)))
}

#[test]
fn map_handles_excel_limits_and_opaque_expressions() {
    assert_eq!(cell("$b$2"), Some((2, 2)));
    assert_eq!(cell("XFD1048576"), Some((16384, 1048576)));
    assert_eq!(column_name(16384), "XFD");
    for value in ["A0", "XFE1", "A1048577", "A1:B", "opaque", "1", ""] {
        assert_eq!(cell(value), None);
    }
}
