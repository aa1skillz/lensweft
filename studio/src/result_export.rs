//! Explicit export of a finished result. The workflow and its runtime never call this.
use super::{ActivateChoice, Studio, button, rail};
use crate::{
    catalog::{Locale, Msg},
    style::Theme,
};
use gpui::{
    App, ClipboardItem, Context, Div, ElementId, FocusHandle, PromptButton, PromptLevel, Role,
    SharedString, Stateful, Window, div, prelude::*, rgb,
};
use lensweft_publication::{Mode, PublicationError, publish};
use lensweft_runtime::{
    csv::DataTable,
    limits::MAX_TABLE_FILE_BYTES,
    run_control::RunIdentity,
    runtime_v1::{RunReport, Value},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::SystemTime,
};
use tempfile::NamedTempFile;

const COPY_LIMIT: usize = 256 * 1024;
const WRITING: u8 = 0;
const CANCELLED: u8 = 1;
const PUBLISHING: u8 = 2;
static PUBLICATION_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub(super) struct Cancellation(AtomicU8);

impl Cancellation {
    fn transition(&self, next: u8) -> bool {
        self.0
            .compare_exchange(WRITING, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    fn check(&self) -> io::Result<()> {
        if self.0.load(Ordering::Relaxed) == CANCELLED {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    }
}

/// One result table of one run. A later run never takes over its messages.
pub(super) type Source = (RunIdentity, usize);

/// Owned by the window. If it closes while staging, the worker discards the stage.
#[derive(Default)]
pub(super) struct Job {
    pub(super) active: Option<Arc<Cancellation>>,
    pub(super) feedback: Option<(SharedString, bool)>,
    /// The table that `feedback` is about.
    about: Option<Source>,
    /// The table being saved, while `active` is set.
    saving: Option<Source>,
    /// The user chose to stop the save and close the window.
    closing: bool,
}

impl Job {
    pub(super) fn feedback_for(&self, table: Source) -> Option<(SharedString, bool)> {
        self.feedback.clone().filter(|_| self.about == Some(table))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(cancel) = &self.active {
            cancel.transition(CANCELLED);
        }
    }
}

fn label(l: Locale, en: &'static str, vi: &'static str) -> &'static str {
    l.label(Msg::Source(en, vi))
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Page {
    pub(super) output: usize,
    pub(super) rows: Range<usize>,
    pub(super) columns: Range<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Save,
    Cancel,
    Copy,
}

pub(super) type OnAction = Rc<dyn Fn(Action, &FocusHandle, &mut Window, &mut App)>;

pub(super) struct Toolbar {
    pub(super) busy: bool,
    pub(super) feedback: Option<(SharedString, bool)>,
    pub(super) on_action: OnAction,
}

impl Toolbar {
    pub(super) fn view(
        &self,
        save: &FocusHandle,
        copy: &FocusHandle,
        locale: Locale,
        theme: Theme,
    ) -> Div {
        let control = |selector: &'static str, title, focus: &FocusHandle, action| {
            let key = self.on_action.clone();
            let click = key.clone();
            let key_focus = focus.clone();
            let click_focus = key_focus.clone();
            button(theme, (ElementId::from(focus), selector))
                .debug_selector(move || selector.into())
                .track_focus(focus)
                .key_context("ActivateChoice")
                .aria_label(title)
                .px_2()
                .child(title)
                .on_action(move |_: &ActivateChoice, w, c| key(action, &key_focus, w, c))
                .on_click(move |_, w, c| click(action, &click_focus, w, c))
        };
        let save_button: Stateful<Div> = control(
            if self.busy {
                "run-export-cancel"
            } else {
                "run-export-save"
            },
            if self.busy {
                label(locale, "Cancel CSV save", "Hủy lưu CSV")
            } else {
                label(locale, "Save as CSV…", "Lưu thành CSV…")
            },
            save,
            if self.busy {
                Action::Cancel
            } else {
                Action::Save
            },
        );
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .gap_1()
            .px_2()
            .child(save_button.tooltip(rail::status_tip(
                theme,
                label(
                    locale,
                    "Save the whole table. Spreadsheet apps may run formula-like values.",
                    "Lưu toàn bộ bảng. Ứng dụng bảng tính có thể chạy giá trị giống công thức.",
                ),
            )))
            .child(control(
                "run-export-copy",
                label(
                    locale,
                    "Copy page (max 256 KiB)",
                    "Sao chép trang (tối đa 256 KiB)",
                ),
                copy,
                Action::Copy,
            ))
            .when_some(self.feedback.clone(), |row, (text, error)| {
                row.child(
                    div()
                        .id("run-export-status")
                        .debug_selector(|| "run-export-status".into())
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .w_full()
                        .truncate()
                        .text_color(rgb(if error { theme.danger } else { theme.muted }))
                        .tooltip(rail::status_tip(theme, &text))
                        .child(text),
                )
            })
    }
}

#[derive(Debug)]
enum SaveError {
    Io(io::Error),
    Conflict,
    NotFile,
    Uncertain {
        path: PathBuf,
        error: io::Error,
        stats: ExportStats,
    },
    Dialog(String),
    Cancelled,
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(PartialEq, Eq)]
struct FileVersion {
    modified: SystemTime,
    size: u64,
    digest: [u8; 32],
}

struct Destination {
    path: PathBuf,
    displayed: PathBuf,
    previous: Option<FileVersion>,
}

impl Destination {
    fn inspect(selected: PathBuf, cancel: &Cancellation) -> Result<Self, SaveError> {
        cancel.check()?;
        let displayed = if selected.is_absolute() {
            selected
        } else {
            std::env::current_dir()?.join(selected)
        };
        let (Some(parent), Some(name)) = (displayed.parent(), displayed.file_name()) else {
            return Err(SaveError::NotFile);
        };
        let path = fs::canonicalize(parent)?.join(name);
        let previous = file_version(&path, cancel)?;
        Ok(Self {
            path,
            displayed,
            previous,
        })
    }
}

// Compare the confirmed file's bytes before replacing it, as workflow Save does.
// A writer outside this process can still race the final check and rename.
fn file_version(path: &Path, cancel: &Cancellation) -> Result<Option<FileVersion>, SaveError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err(SaveError::NotFile),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    let mut size = 0;
    loop {
        cancel.check()?;
        let len = file.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        size += len as u64;
        if size > metadata.len() {
            return Err(SaveError::Conflict);
        }
        digest.update(&buffer[..len]);
    }
    let modified = metadata.modified()?;
    let current = fs::symlink_metadata(path)?;
    if !current.is_file()
        || current.modified()? != modified
        || size != metadata.len()
        || current.len() != size
    {
        return Err(SaveError::Conflict);
    }
    Ok(Some(FileVersion {
        modified,
        size,
        digest: digest.finalize().into(),
    }))
}

#[derive(Clone, Copy, Debug)]
struct ExportStats {
    formulas: usize,
    bytes: u64,
}

fn save(
    table: &DataTable,
    destination: &Destination,
    cancel: &Cancellation,
) -> Result<ExportStats, SaveError> {
    save_with(
        destination,
        cancel,
        |stage| write_csv(table, BufWriter::new(stage), cancel),
        publish,
    )
}

fn save_with(
    destination: &Destination,
    cancel: &Cancellation,
    write: impl FnOnce(&mut File) -> io::Result<usize>,
    publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
) -> Result<ExportStats, SaveError> {
    cancel.check()?;
    let mut stage = NamedTempFile::new_in(destination.path.parent().expect("resolved path"))?;
    let formulas = write(stage.as_file_mut())?;
    let stats = ExportStats {
        formulas,
        bytes: stage.as_file().metadata()?.len(),
    };
    let _guard = PUBLICATION_LOCK
        .lock()
        .map_err(|_| io::Error::other("CSV save lock poisoned"))?;
    cancel.check()?;
    let mode = if let Some(previous) = &destination.previous {
        if file_version(&destination.path, cancel)?.as_ref() != Some(previous) {
            return Err(SaveError::Conflict);
        }
        Mode::Replace
    } else {
        Mode::CreateNew
    };
    if !cancel.transition(PUBLISHING) {
        return Err(SaveError::Cancelled);
    }
    publish_stage(stage, &destination.path, mode).map_err(|error| match error {
        PublicationError::BeforePublication(error)
            if error.kind() == io::ErrorKind::AlreadyExists =>
        {
            SaveError::Conflict
        }
        PublicationError::BeforePublication(error) => SaveError::Io(error),
        PublicationError::VisibleDurabilityUncertain(error) => SaveError::Uncertain {
            path: destination.displayed.clone(),
            error,
            stats,
        },
    })?;
    Ok(stats)
}

fn formula_like(text: &str) -> bool {
    match text.strip_prefix(['+', '-']) {
        Some(rest) => !plain_number(rest),
        None => text.starts_with(['=', '@', '\t', '\r']),
    }
}

/// Digits with decimal or group marks and an optional exponent. No spreadsheet
/// can run that. A second sign or any other character makes it an expression.
fn plain_number(unsigned: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    mantissa.bytes().any(|byte| byte.is_ascii_digit())
        && mantissa
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b','))
        && exponent.is_none_or(|text| digits(text.strip_prefix(['+', '-']).unwrap_or(text)))
}

fn record<'a>(
    out: &mut impl Write,
    fields: impl IntoIterator<Item = &'a str>,
    separator: u8,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<usize> {
    let mut formulas = 0;
    for (index, text) in fields.into_iter().enumerate() {
        check()?;
        formulas += usize::from(formula_like(text));
        if index > 0 {
            out.write_all(&[separator])?;
        }
        let bytes = text.as_bytes();
        // Quote empty fields too, so that a one-column empty row is not skipped
        // as a blank record by the CSV reader.
        let mut quoted = bytes.is_empty();
        for chunk in bytes.chunks(16 * 1024) {
            check()?;
            if chunk
                .iter()
                .any(|&byte| matches!(byte, b'"' | b'\r' | b'\n') || byte == separator)
            {
                quoted = true;
                break;
            }
        }
        if quoted {
            out.write_all(b"\"")?;
        }
        for chunk in bytes.chunks(16 * 1024) {
            check()?;
            if quoted {
                let mut parts = chunk.split(|byte| *byte == b'"');
                out.write_all(parts.next().expect("split always yields a part"))?;
                for part in parts {
                    out.write_all(b"\"\"")?;
                    out.write_all(part)?;
                }
            } else {
                out.write_all(chunk)?;
            }
        }
        if quoted {
            out.write_all(b"\"")?;
        }
    }
    out.write_all(b"\r\n")?;
    Ok(formulas)
}

fn write_csv(table: &DataTable, mut out: impl Write, cancel: &Cancellation) -> io::Result<usize> {
    out.write_all(b"\xef\xbb\xbf")?;
    let check = || cancel.check();
    let mut formulas = record(&mut out, table.columns().map(|col| col.name), b',', check)?;
    for row in table.rows() {
        formulas += record(
            &mut out,
            row.cells().iter().map(String::as_str),
            b',',
            check,
        )?;
    }
    out.flush()?;
    Ok(formulas)
}

#[derive(Default)]
struct ClipboardBytes(Vec<u8>);

impl Write for ClipboardBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > COPY_LIMIT - self.0.len() {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        if bytes.contains(&0) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn copy_page(table: &DataTable, page: &Page) -> io::Result<(String, usize)> {
    let mut out = ClipboardBytes::default();
    let columns = page.columns.clone();
    let header = || table.columns().skip(columns.start).take(columns.len());
    let raw_bytes = header().map(|col| col.name.len()).sum::<usize>()
        + table.rows()[page.rows.clone()]
            .iter()
            .flat_map(|row| &row.cells()[columns.clone()])
            .map(String::len)
            .sum::<usize>();
    if raw_bytes > COPY_LIMIT {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    let mut formulas = record(&mut out, header().map(|col| col.name), b'\t', || Ok(()))?;
    for row in &table.rows()[page.rows.clone()] {
        formulas += record(
            &mut out,
            row.cells()[columns.clone()].iter().map(String::as_str),
            b'\t',
            || Ok(()),
        )?;
    }
    Ok((
        String::from_utf8(out.0).expect("exported UTF-8 text"),
        formulas,
    ))
}

fn formula_notice(locale: Locale, count: usize) -> String {
    if count == 0 {
        return String::new();
    }
    let count = locale.quantity(count);
    match locale {
        Locale::En => {
            format!(" {count} formula-like fields kept as written. Spreadsheet apps may run them.")
        }
        Locale::Vi => format!(
            " Đã giữ nguyên {count} trường giống công thức. Ứng dụng bảng tính có thể chạy chúng."
        ),
    }
}

impl ExportStats {
    fn notice(&self, locale: Locale) -> String {
        let mut notice = formula_notice(locale, self.formulas);
        if self.bytes > MAX_TABLE_FILE_BYTES as u64 {
            notice.push_str(label(
                locale,
                " This file exceeds the 32 MiB limit of Read CSV.",
                " Tệp này vượt giới hạn 32 MiB của bước Đọc CSV.",
            ));
        }
        notice
    }
}

fn io_reason(locale: Locale, error: &io::Error) -> String {
    use io::ErrorKind::*;
    let message = match error.kind() {
        _ if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => label(
            locale,
            "Another app has the file open. Close it in Excel or the other app and try again.",
            "Ứng dụng khác đang mở tệp. Đóng tệp trong Excel hoặc ứng dụng đó rồi thử lại.",
        ),
        // Windows gives the same answer when it may not replace an open file.
        PermissionDenied if cfg!(windows) => label(
            locale,
            "Windows refused access. The file may be open in another app such as Excel, or be read-only, or you may not have permission to save here. Close the file or choose another place.",
            "Windows từ chối truy cập. Tệp có thể đang mở trong ứng dụng khác như Excel, chỉ cho đọc, hoặc bạn không có quyền lưu ở đây. Hãy đóng tệp hoặc chọn nơi khác.",
        ),
        PermissionDenied => label(locale, "Permission denied.", "Không có quyền ghi."),
        StorageFull => label(locale, "The disk is full.", "Ổ đĩa đã đầy."),
        NotFound => label(
            locale,
            "The folder or file is missing.",
            "Không tìm thấy thư mục hoặc tệp.",
        ),
        _ => return error.to_string(),
    };
    message.to_owned()
}

impl Studio {
    pub(super) fn copy_result_page(
        &mut self,
        table: &DataTable,
        page: &Page,
        run: RunIdentity,
        cx: &mut Context<Self>,
    ) {
        self.result_export.about = Some((run, page.output));
        match copy_page(table, page) {
            Ok((text, formulas)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let saved = label(self.locale, "Table page copied.", "Đã sao chép trang bảng.");
                self.set_export_feedback(
                    format!("{saved}{}", formula_notice(self.locale, formulas)),
                    false,
                );
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => self.set_export_notice(
                Msg::Source(
                    "This page contains a NUL character. Use Save as CSV to preserve it.",
                    "Trang này chứa ký tự NUL. Dùng Lưu thành CSV để giữ nguyên ký tự đó.",
                ),
                true,
            ),
            Err(_) => self.set_export_notice(
                Msg::Source(
                    "This page exceeds 256 KiB. Use Save as CSV to keep the whole table.",
                    "Trang này vượt 256 KiB. Dùng Lưu thành CSV để giữ toàn bộ bảng.",
                ),
                true,
            ),
        }
        cx.notify();
    }

    pub(super) fn cancel_result_save(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.result_export.active
            && cancel.transition(CANCELLED)
        {
            self.result_export.about = self.result_export.saving;
            self.set_export_notice(
                Msg::Source("Cancelling CSV save…", "Đang hủy lưu CSV…"),
                false,
            );
            cx.notify();
        }
    }

    pub(super) fn save_result(
        &mut self,
        report: Arc<RunReport>,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || self.result_export.active.is_some() {
            return;
        }
        let output = source.1;
        let directory = self
            .document
            .path()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""));
        let selection = cx.prompt_for_new_path(directory, Some("results.csv"));
        let cancel = Arc::new(Cancellation::default());
        self.result_export.active = Some(cancel.clone());
        self.result_export.feedback = None;
        self.result_export.saving = Some(source);
        self.file_busy = true;
        cx.notify();

        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut owns_file_busy = true;
            let result = async {
                let path = selection
                    .await
                    .map_err(|error| SaveError::Dialog(error.to_string()))?
                    .map_err(|error| SaveError::Dialog(error.to_string()))?
                    .ok_or(SaveError::Cancelled)?;
                let probe_cancel = cancel.clone();
                let destination = executor
                    .spawn(async move { Destination::inspect(path, &probe_cancel) })
                    .await?;
                if destination.previous.is_some() {
                    let answer = this
                        .update_in(cx, |s, w, c| {
                            cancel.check()?;
                            Ok::<_, io::Error>(w.prompt(
                                PromptLevel::Warning,
                                label(s.locale, "Replace this CSV file?", "Thay thế tệp CSV này?"),
                                Some(&destination.displayed.to_string_lossy()),
                                &[
                                    PromptButton::cancel(s.locale.label(Msg::Cancel)),
                                    PromptButton::new(label(s.locale, "Replace", "Thay thế")),
                                ],
                                c,
                            ))
                        })
                        .map_err(|_| SaveError::Cancelled)??;
                    if answer.await.ok() != Some(1) {
                        return Err(SaveError::Cancelled);
                    }
                }
                this.update_in(cx, |s, _, c| {
                    s.file_busy = false;
                    s.result_export.about = Some(source);
                    s.set_export_notice(Msg::Source("Saving CSV…", "Đang lưu CSV…"), false);
                    c.notify();
                })
                .map_err(|_| SaveError::Cancelled)?;
                owns_file_busy = false;
                let worker_cancel = cancel.clone();
                executor
                    .spawn(async move {
                        let Value::Table(table) = &report.outputs[output].1 else {
                            return Err(SaveError::Cancelled);
                        };
                        let stats = save(table, &destination, &worker_cancel)?;
                        Ok((destination.displayed, stats))
                    })
                    .await
            }
            .await;
            let _ = this.update_in(cx, |s, w, c| {
                s.result_export.active = None;
                s.result_export.saving = None;
                if owns_file_busy {
                    s.file_busy = false;
                }
                // Stay open to show a failure the user did not ask for.
                let close = std::mem::take(&mut s.result_export.closing)
                    && match &result {
                        Ok(_) | Err(SaveError::Cancelled) => true,
                        Err(SaveError::Io(error)) => error.kind() == io::ErrorKind::Interrupted,
                        Err(_) => false,
                    };
                s.result_export.about = Some(source);
                s.show_result_export(result);
                if close && s.should_close(w, c) {
                    w.remove_window();
                }
                c.notify();
            });
        })
        .detach();
    }

    /// Whether closing must wait for the user, because a CSV save is running.
    pub(super) fn holds_close_for_save(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A second close, after Stop and close, does not wait for a stuck disk.
        if self.result_export.active.is_none() || self.result_export.closing {
            return false;
        }
        let l = self.locale;
        self.file_busy = true;
        cx.notify();
        let answer = window.prompt(
            PromptLevel::Warning,
            label(
                l,
                "A CSV file is still being saved",
                "Tệp CSV vẫn đang được lưu",
            ),
            Some(label(
                l,
                "If you stop now, the CSV file may not be saved.",
                "Nếu dừng bây giờ, tệp CSV có thể không được lưu.",
            )),
            &[
                PromptButton::cancel(label(l, "Keep saving", "Tiếp tục lưu")),
                PromptButton::new(label(l, "Stop and close", "Dừng và đóng")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let stop = answer.await.ok() == Some(1);
            let _ = this.update_in(cx, |s, w, c| {
                s.file_busy = false;
                if stop && s.result_export.active.is_some() {
                    // The worker removes its temporary file, then the window closes.
                    s.result_export.closing = true;
                    s.cancel_result_save(c);
                } else if stop && s.should_close(w, c) {
                    w.remove_window();
                }
                c.notify();
            });
        })
        .detach();
        true
    }

    fn set_export_feedback(&mut self, text: impl Into<SharedString>, error: bool) {
        let text = text.into();
        self.result_export.feedback = Some((text.clone(), error));
        self.set_status(text, error);
    }

    fn set_export_notice(&mut self, key: Msg, error: bool) {
        self.set_export_feedback(self.locale.label(key), error);
    }

    fn show_result_export(&mut self, result: Result<(PathBuf, ExportStats), SaveError>) {
        let l = self.locale;
        let reason = match result {
            Ok((path, stats)) => {
                let saved = label(l, "CSV saved to", "Đã lưu CSV vào");
                self.set_export_feedback(
                    format!("{saved} {}.{}", path.display(), stats.notice(l)),
                    false,
                );
                return;
            }
            Err(SaveError::Cancelled) => {
                self.set_export_notice(
                    Msg::Source("CSV save cancelled.", "Đã hủy lưu CSV."),
                    false,
                );
                return;
            }
            Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::Interrupted => {
                self.set_export_notice(
                    Msg::Source("CSV save cancelled.", "Đã hủy lưu CSV."),
                    false,
                );
                return;
            }
            Err(SaveError::Uncertain { path, error, stats }) => {
                let message = label(
                    l,
                    "CSV is visible, but durability could not be confirmed.",
                    "Tệp CSV đã xuất hiện, nhưng chưa xác nhận được lưu bền vững.",
                );
                self.set_export_feedback(
                    format!("{message} {} ({error}).{}", path.display(), stats.notice(l)),
                    true,
                );
                return;
            }
            Err(SaveError::Conflict) => label(
                l,
                "Another file is already there or it changed. Choose the destination again.",
                "Đã có tệp ở đó hoặc tệp đã thay đổi. Hãy chọn lại nơi lưu.",
            )
            .to_owned(),
            Err(SaveError::NotFile) => label(
                l,
                "Choose a regular file.",
                "Hãy chọn một tệp thông thường.",
            )
            .to_owned(),
            Err(SaveError::Io(error)) => io_reason(l, &error),
            Err(SaveError::Dialog(error)) => error,
        };
        let failed = label(l, "Could not save CSV.", "Không thể lưu CSV.");
        self.set_export_feedback(format!("{failed} {reason}"), true);
    }
}

#[cfg(test)]
#[path = "result_export_test.rs"]
pub(super) mod tests;
