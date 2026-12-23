//! Column names from the header of a file that the user chooses for this. The
//! path in the read step is only a request, so it is never opened from here.
//! Names are staged like typed ones: Apply commits them, Cancel drops them.
use super::*;
use crate::studio::run_results;
use gpui::{PathPromptOptions, Pixels};
use lensweft_editor::workflow::column_identity::{
    MAX_SAVED_NAME_BYTES, authoring_provider::validate_schema_definition,
};
use lensweft_runtime::{ReadError, runtime_v1::table_header};
use lensweft_wait::{Deadline, StopSignal};
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};

pub(super) const FROM_FILE: Msg = Msg::Source("From file…", "Lấy từ tệp…");
pub(super) const FROM_FILE_HINT: Msg = Msg::Source(
    "Choose a file once to list its column names. No row is kept and the file is not remembered.",
    "Chọn tệp một lần để liệt kê tên cột. Không giữ hàng dữ liệu nào và không ghi nhớ tệp.",
);
const DIALOG_FAILED: Msg = Msg::Source(
    "The system dialog could not open. Try again.",
    "Không mở được hộp thoại hệ thống. Hãy thử lại.",
);
const STILL_OPEN: Msg = Msg::Source(
    "The earlier file dialog is still open. Close it, then try again.",
    "Hộp thoại chọn tệp trước đó vẫn đang mở. Hãy đóng nó rồi thử lại.",
);
const STILL_READING: Msg = Msg::Source(
    "The file chosen earlier is still being read. Try again in a moment.",
    "Tệp đã chọn trước đó vẫn đang được đọc. Hãy thử lại sau giây lát.",
);
const NOT_TEXT: Msg = Msg::Source(
    "That path cannot be used. Choose another one.",
    "Không dùng được đường dẫn đó. Hãy chọn đường dẫn khác.",
);
const UNUSABLE_NAMES: Msg = Msg::Source(
    "The header has a name that is too long or has a line break, a Tab or another control character, or there are too many columns. Correct the file, or type the columns.",
    "Dòng tiêu đề có tên quá dài hoặc có ngắt dòng, Tab hay ký tự điều khiển khác, hoặc có quá nhiều cột. Hãy sửa tệp hoặc nhập tên cột.",
);

/// One choice of a file, from the system dialog to the end of the reading.
pub(in crate::studio) struct HeaderDialog {
    ticket: Rc<()>,
    /// The system dialog is closed, and the chosen file is being read.
    reading: bool,
}

/// What became of the last choice of a file in this dialog.
#[derive(Default)]
pub(super) enum FromFile {
    #[default]
    Idle,
    /// The system dialog is open, or the chosen file is being read.
    Opening(Rc<()>),
    /// The system dialog of an earlier visit is still open, or its file is
    /// still being read.
    Waiting,
    /// The same as `Opening`, but an edit has won. Its answer only ends the wait: until
    /// then no second system dialog opens.
    Dropped(Rc<()>),
    Listed {
        file: String,
        columns: usize,
        removed: bool,
    },
    Refused(ReadError),
    Failed(Msg),
}

impl FromFile {
    /// The user went on editing, so an open question gets no answer.
    pub(super) fn edited(&mut self) {
        *self = match std::mem::take(self) {
            Self::Opening(ticket) | Self::Dropped(ticket) => Self::Dropped(ticket),
            _ => Self::Idle,
        };
    }
}

impl SchemaColumns {
    /// Take the names of the file in its order. A column that already has
    /// exactly such a name keeps its identity and settings.
    fn take_names(
        &mut self,
        names: Vec<String>,
        file: String,
        theme: Theme,
        locale: crate::catalog::Locale,
        cx: &mut Context<Studio>,
    ) {
        let spec = |caption: String| ColumnSpec {
            caption,
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let specs: Vec<_> = names.into_iter().map(spec).collect();
        if validate_schema_definition(&specs).is_err() {
            self.from_file = FromFile::Failed(UNUSABLE_NAMES);
            return;
        }
        let columns = specs.len();
        let mut before: VecDeque<_> = std::mem::take(&mut self.rows).into();
        for spec in specs {
            let same = before
                .iter()
                .position(|row| row.caption.read(cx).value() == spec.caption);
            let row = same
                .and_then(|index| before.remove(index))
                .unwrap_or_else(|| ColumnDraft::new(None, spec, theme, locale, cx));
            self.rows.push(row);
        }
        let removed = before
            .iter()
            .any(|row| !row.caption.read(cx).value().trim().is_empty());
        self.active = Some(0);
        self.scroll.scroll_to_item(0);
        self.from_file = FromFile::Listed {
            file,
            columns,
            removed,
        };
    }

    pub(super) fn has_unsaved_name(&self, cx: &gpui::App) -> bool {
        self.rows
            .iter()
            .any(|row| row.caption.read(cx).value().len() > MAX_SAVED_NAME_BYTES)
    }
}

impl Studio {
    pub(super) fn choose_header_file(
        &mut self,
        token: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = self.locale;
        let Some(editor) = self.schema_columns_current(token) else {
            return;
        };
        if !window.is_window_active()
            || !editor.from_file_focus.is_rendered(window)
            || matches!(
                editor.from_file,
                FromFile::Opening(_) | FromFile::Dropped(_)
            )
            || !self.define_columns_request_is_current(&editor.request)
        {
            return;
        }
        let Some(header) = editor.header.clone() else {
            return;
        };
        let waiting = self.header_dialog.is_some();
        let ticket = Rc::new(());
        let editor = self
            .variables
            .as_mut()
            .and_then(|form| form.schema_columns.as_mut())
            .expect("checked schema draft");
        editor.error = None;
        // Cancel closes the Studio dialog, but only the user can close the
        // system one. Until then no second one opens.
        if waiting {
            editor.from_file = FromFile::Waiting;
            cx.notify();
            return;
        }
        editor.from_file = FromFile::Opening(Rc::clone(&ticket));
        self.header_dialog = Some(HeaderDialog {
            ticket: Rc::clone(&ticket),
            reading: false,
        });
        cx.stop_active_drag(window);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                locale
                    .label(Msg::Source(
                        "Choose the file with these columns",
                        "Chọn tệp có các cột này",
                    ))
                    .into(),
            ),
        });
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = match prompt.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                _ => Err(FromFile::Failed(DIALOG_FAILED)),
            };
            let chosen = matches!(picked, Ok(Some(_)));
            let _ = this.update(cx, |studio, cx| {
                if chosen
                    && let Some(open) = &mut studio.header_dialog
                    && Rc::ptr_eq(&open.ticket, &ticket)
                {
                    open.reading = true;
                    cx.notify();
                }
            });
            let outcome = match picked {
                Err(failed) => Err(failed),
                Ok(None) => Err(FromFile::Idle),
                Ok(Some(path)) => match path.to_str().map(str::to_owned) {
                    None => Err(FromFile::Failed(NOT_TEXT)),
                    Some(text) => executor
                        .spawn(async move {
                            let deadline = Deadline::after(Duration::from_secs(5))
                                .expect("valid fixed duration");
                            let control = Arc::new(StopSignal::default().control());
                            header.read(text, control, deadline)
                        })
                        .await
                        .map(|names| (names, path))
                        .map_err(FromFile::Refused),
                },
            };
            let _ = this.update_in(cx, |studio, window, cx| {
                studio.settle_header_file(&ticket, outcome, window, cx);
            });
        })
        .detach();
    }

    /// Only the dialog that asked, with no edit since, can take the answer.
    fn settle_header_file(
        &mut self,
        ticket: &Rc<()>,
        outcome: Result<(Vec<String>, PathBuf), FromFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (theme, locale) = (self.theme(), self.locale);
        self.header_dialog
            .take_if(|open| Rc::ptr_eq(&open.ticket, ticket));
        let mut editor = self
            .variables
            .as_mut()
            .and_then(|form| form.schema_columns.as_mut());
        if let Some(editor) = &mut editor
            && matches!(editor.from_file, FromFile::Waiting)
        {
            editor.from_file = FromFile::Idle;
            cx.notify();
        }
        let Some(editor) = editor.filter(|editor| {
            matches!(&editor.from_file, FromFile::Opening(open) | FromFile::Dropped(open)
                    if Rc::ptr_eq(open, ticket))
        }) else {
            return;
        };
        // Text that an input method still marks is typing too.
        let composing = editor
            .rows
            .iter()
            .any(|row| row.caption.read(cx).is_composing());
        let typed = composing || matches!(editor.from_file, FromFile::Dropped(_));
        match outcome {
            _ if typed => editor.from_file = FromFile::Idle,
            Err(state) => editor.from_file = state,
            Ok((names, path)) => {
                let file = path
                    .file_name()
                    .map(|name| run_results::readable(&name.to_string_lossy()))
                    .unwrap_or_default();
                editor.take_names(names, file, theme, locale, cx);
                // The keyboard goes on to the choice that is left to make,
                // also when the control it was on went with the old rows.
                if matches!(editor.from_file, FromFile::Listed { .. })
                    && (editor.from_file_focus.is_focused(window)
                        || !editor
                            .tab_order(cx)
                            .iter()
                            .any(|focus| focus.is_focused(window)))
                {
                    window.focus(&editor.apply.clone(), cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn header_file_state(
        &self,
        editor: &SchemaColumns,
        theme: Theme,
        max_height: Pixels,
    ) -> Option<Stateful<Div>> {
        let locale = self.locale;
        let (text, tone, role) = match &editor.from_file {
            FromFile::Idle | FromFile::Dropped(_) => return None,
            FromFile::Waiting => (
                locale
                    .label(if self.header_dialog.as_ref().is_some_and(|d| d.reading) {
                        STILL_READING
                    } else {
                        STILL_OPEN
                    })
                    .to_owned(),
                theme.warning,
                Role::Status,
            ),
            FromFile::Opening(_) => (
                locale.label(Msg::Source("Opening…", "Đang mở…")).to_owned(),
                theme.muted,
                Role::Status,
            ),
            FromFile::Listed {
                file,
                columns,
                removed,
            } => {
                let mut text = format!(
                    "{}: {file} · {}",
                    locale.label(Msg::Source("Columns from file", "Cột lấy từ tệp")),
                    locale.quantity(*columns)
                );
                if *removed {
                    text += locale.label(Msg::Source(
                        ". Columns that the file does not have were taken off this list.",
                        ". Đã bỏ khỏi danh sách các cột mà tệp không có.",
                    ));
                }
                (text, theme.success, Role::Status)
            }
            FromFile::Refused(error) => (
                run_results::file_message(*error, locale).to_owned(),
                theme.danger,
                Role::Alert,
            ),
            FromFile::Failed(reason) => {
                (locale.label(*reason).to_owned(), theme.danger, Role::Alert)
            }
        };
        Some(
            div()
                .id("schema-from-file-state")
                .debug_selector(|| "schema-from-file-state".into())
                .role(role)
                .aria_label(text.clone())
                .flex_none()
                .max_h(max_height)
                .overflow_y_scroll()
                .whitespace_normal()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(tone))
                .child(text),
        )
    }

    /// How the names in the file that a step reads into this table are found.
    pub(super) fn header_of(
        &self,
        table: &Id,
    ) -> Option<lensweft_runtime::runtime_v1::TableHeader> {
        table_header(self.document.editable()?.document(), table)
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "review6_test.rs"]
mod review6_test;
