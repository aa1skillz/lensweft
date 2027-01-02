//! Explicit export of a finished result. The workflow and its runtime never call this.
use super::Studio;
use crate::catalog::{Locale, Msg};
use gpui::{ClipboardItem, Context, PromptButton, PromptLevel, SharedString, Window};
use lensweft_publication::{Mode, PublicationError, publish};
use lensweft_runtime::{
    csv::{DataTable, Delimiter},
    limits::MAX_TABLE_FILE_BYTES,
    run_control::RunIdentity,
    runtime_v1::{RunReport, Value},
    table_file::{self, write_record},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::SystemTime,
};
use tempfile::NamedTempFile;

#[path = "result_workbook.rs"]
pub(super) mod workbook;

#[cfg(test)]
pub(super) struct ResultSaveTestPath(pub(super) PathBuf);

#[cfg(test)]
impl gpui::Global for ResultSaveTestPath {}

/// A snapshot of the visible columns and row order. Rows are read lazily so
/// a large selection still stops at the clipboard limit.
pub(super) struct View {
    names: Vec<String>,
    rows: Box<dyn ExactSizeIterator<Item = Vec<String>> + Send>,
}
impl View {
    pub(super) fn new(
        names: Vec<String>,
        rows: impl ExactSizeIterator<Item = Vec<String>> + Send + 'static,
    ) -> Self {
        Self {
            names,
            rows: Box::new(rows),
        }
    }

    fn write(
        self,
        delimiter: Delimiter,
        out: &mut impl Write,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<usize> {
        let mut formulas =
            write_record(self.names.iter().map(String::as_str), delimiter, out, check)?;
        for row in self.rows {
            formulas += write_record(row.iter().map(String::as_str), delimiter, out, check)?;
        }
        out.flush()?;
        Ok(formulas)
    }
}

pub(super) enum SaveAs {
    Csv(Delimiter),
    Visible(Delimiter, View),
    Workbook(workbook::Selection),
}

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
    workbook: bool,
    /// The table that `feedback` is about.
    about: Option<Source>,
    /// The table being saved, while `active` is set.
    saving: Option<Source>,
    /// The user chose to stop the save and close the window.
    closing: bool,
}

impl Job {
    pub(super) fn cancel_label(&self) -> Msg {
        if self.workbook {
            Msg::Source("Cancel Excel save", "Hủy lưu tệp Excel")
        } else {
            Msg::Source("Cancel CSV save", "Hủy lưu CSV")
        }
    }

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

    fn replacement_detail(&self, version: &FileVersion, locale: Locale) -> String {
        let changed = jiff::Timestamp::try_from(version.modified)
            .ok()
            .zip(jiff::tz::TimeZone::try_system().ok())
            .map(|(time, zone)| time.to_zoned(zone).strftime("%Y-%m-%d %H:%M").to_string());
        let mut detail = self.displayed.display().to_string();
        if let Some(changed) = changed {
            let when = label(locale, "Last modified", "Sửa lần cuối");
            detail.push_str(&format!("\n{when} · {changed}"));
        }
        let warning = label(
            locale,
            "Replacing this file permanently removes its current contents.",
            "Thay thế sẽ xóa vĩnh viễn nội dung hiện tại của tệp.",
        );
        detail.push_str(&format!("\n\n{warning}"));
        detail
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
    delimiter: Delimiter,
    destination: &Destination,
    cancel: &Cancellation,
) -> Result<ExportStats, SaveError> {
    save_with(
        destination,
        cancel,
        |stage| write_csv(table, delimiter, BufWriter::new(stage), cancel),
        publish,
    )
}

// The workbook writer can refuse its XML size before it touches this sink.
struct Stage<'a> {
    directory: &'a Path,
    file: Option<NamedTempFile>,
}

impl Stage<'_> {
    fn open(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            self.file = Some(NamedTempFile::new_in(self.directory)?);
        }
        Ok(self.file.as_mut().expect("stage was opened").as_file_mut())
    }
}

impl Write for Stage<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.open()?.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.open()?.flush()
    }
}

impl Seek for Stage<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.open()?.seek(to)
    }
}

fn save_with(
    destination: &Destination,
    cancel: &Cancellation,
    write: impl FnOnce(&mut File) -> io::Result<usize>,
    publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
) -> Result<ExportStats, SaveError> {
    save_staged(
        destination,
        cancel,
        |stage| write(stage.open()?),
        publish_stage,
    )
}

fn save_staged(
    destination: &Destination,
    cancel: &Cancellation,
    write: impl FnOnce(&mut Stage<'_>) -> io::Result<usize>,
    publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
) -> Result<ExportStats, SaveError> {
    cancel.check()?;
    let mut stage = Stage {
        directory: destination.path.parent().expect("resolved path"),
        file: None,
    };
    let formulas = write(&mut stage)?;
    let stage = stage
        .file
        .ok_or_else(|| io::Error::other("No result stage was written"))?;
    let stats = ExportStats {
        formulas,
        bytes: stage.as_file().metadata()?.len(),
    };
    let _guard = PUBLICATION_LOCK
        .lock()
        .map_err(|_| io::Error::other("Result save lock poisoned"))?;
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

fn write_csv(
    table: &DataTable,
    delimiter: Delimiter,
    mut out: impl Write,
    cancel: &Cancellation,
) -> io::Result<usize> {
    table_file::write_csv(table, delimiter, &mut out, &|| cancel.check())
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

/// Counted first, so that a large table is not written for nothing. It stops at
/// the limit. Text in quotes can still be too long after this.
pub(super) fn too_large_to_copy(table: &DataTable) -> bool {
    // One more for what stands after each value.
    let mut bytes = table
        .columns()
        .map(|column| column.name.len() + 1)
        .sum::<usize>();
    table.rows().iter().any(|row| {
        bytes += row.cells().iter().map(|cell| cell.len() + 1).sum::<usize>();
        bytes > COPY_LIMIT
    })
}

/// The whole table as text that a spreadsheet takes.
fn copy_text(table: &DataTable) -> io::Result<(String, usize)> {
    let mut out = ClipboardBytes::default();
    if too_large_to_copy(table) {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    let names = table.columns().map(|column| column.name);
    let mut formulas = write_record(names, Delimiter::Tab, &mut out, &|| Ok(()))?;
    for row in table.rows() {
        let cells = row.cells().iter().map(String::as_str);
        formulas += write_record(cells, Delimiter::Tab, &mut out, &|| Ok(()))?;
    }
    Ok((
        String::from_utf8(out.0).expect("exported UTF-8 text"),
        formulas,
    ))
}

/// A value that is not a table, within the same limits. It cannot be saved as
/// CSV, so the words do not offer that.
pub(super) fn copy_value(text: String) -> Result<String, Msg> {
    match ClipboardBytes::default().write(text.as_bytes()) {
        Ok(_) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Err(Msg::Source(
            "This value has a sign that cannot be copied.",
            "Giá trị này có ký tự không sao chép được.",
        )),
        Err(_) => Err(Msg::Source("Too large to copy.", "Quá lớn để sao chép.")),
    }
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
    pub(super) fn copy_result_table(
        &mut self,
        table: &DataTable,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        self.result_export.about = Some(source);
        self.publish_copy(copy_text(table), None, cx);
    }

    pub(super) fn copy_visible(
        &mut self,
        view: View,
        source: Option<Source>,
        cx: &mut Context<Self>,
    ) {
        self.result_export.about = source;
        let count = view.rows.len();
        let mut out = ClipboardBytes::default();
        let copied = view
            .write(Delimiter::Tab, &mut out, &|| Ok(()))
            .map(|n| (String::from_utf8(out.0).expect("UTF-8 cells"), n));
        self.publish_copy(copied, Some(count), cx);
    }

    fn publish_copy(
        &mut self,
        copied: io::Result<(String, usize)>,
        count: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        match copied {
            Ok((text, formulas)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let saved = match count {
                    Some(n) => {
                        let rows = super::results::row_words(n, self.locale);
                        match self.locale {
                            Locale::En => format!("{rows} copied."),
                            Locale::Vi => format!("Đã sao chép {rows}."),
                        }
                    }
                    None => label(self.locale, "Table copied.", "Đã sao chép bảng.").to_owned(),
                };
                self.set_export_feedback(
                    format!("{saved}{}", formula_notice(self.locale, formulas)),
                    false,
                );
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => self.set_export_notice(
                Msg::Source(
                    "A cell has a sign that cannot be copied. Save as CSV instead.",
                    "Một ô có ký tự không sao chép được. Hãy lưu thành CSV.",
                ),
                true,
            ),
            Err(_) => self.set_export_notice(
                Msg::Source(
                    "Too large to copy. Save as CSV instead.",
                    "Quá lớn để sao chép. Hãy lưu thành CSV.",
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
                if self.result_export.workbook {
                    Msg::Source("Cancelling Excel save…", "Đang hủy lưu tệp Excel…")
                } else {
                    Msg::Source("Cancelling CSV save…", "Đang hủy lưu CSV…")
                },
                false,
            );
            cx.notify();
        }
    }

    pub(super) fn save_result(
        &mut self,
        report: Arc<RunReport>,
        source: Source,
        format: SaveAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || self.result_export.active.is_some() {
            return;
        }
        let output = source.1;
        let excel = matches!(format, SaveAs::Workbook(_));
        let directory = self
            .document
            .path()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""));
        let rows = match &format {
            SaveAs::Visible(_, view) => view.rows.len(),
            _ => match &report.outputs[output].1 {
                Value::Table(t) => t.rows().len(),
                _ => return,
            },
        };
        let extension = if excel { "xlsx" } else { "csv" };
        let filename = format!(
            "results - {}.{extension}",
            super::results::row_words(rows, self.locale)
        );
        let selection = || cx.prompt_for_new_path(directory, Some(&filename));
        #[cfg(test)]
        let selection = if cx.has_global::<ResultSaveTestPath>() {
            // The headless renderer and the test window have separate file pickers.
            let path = cx.remove_global::<ResultSaveTestPath>().0;
            let (send, receive) = futures_channel::oneshot::channel();
            let _ = send.send(Ok(Some(path)));
            receive
        } else {
            selection()
        };
        #[cfg(not(test))]
        let selection = selection();
        let cancel = Arc::new(Cancellation::default());
        self.result_export.active = Some(cancel.clone());
        self.result_export.feedback = None;
        self.result_export.saving = Some(source);
        self.result_export.workbook = excel;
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
                if let Some(previous) = &destination.previous {
                    let answer = this
                        .update_in(cx, |s, w, c| {
                            cancel.check()?;
                            Ok::<_, io::Error>(w.prompt(
                                PromptLevel::Warning,
                                if excel {
                                    label(
                                        s.locale,
                                        "Replace this Excel file?",
                                        "Thay thế tệp Excel này?",
                                    )
                                } else {
                                    label(
                                        s.locale,
                                        "Replace this CSV file?",
                                        "Thay thế tệp CSV này?",
                                    )
                                },
                                Some(&destination.replacement_detail(previous, s.locale)),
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
                    let saving = if excel {
                        Msg::Source("Saving as Excel…", "Đang lưu thành Excel…")
                    } else {
                        Msg::Source("Saving CSV…", "Đang lưu CSV…")
                    };
                    s.set_export_notice(saving, false);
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
                        let stats = match format {
                            SaveAs::Csv(delimiter) => {
                                save(table, delimiter, &destination, &worker_cancel)
                            }
                            SaveAs::Visible(delimiter, view) => save_with(
                                &destination,
                                &worker_cancel,
                                |stage| {
                                    let mut out = BufWriter::new(stage);
                                    out.write_all(b"\xef\xbb\xbf")?;
                                    view.write(delimiter, &mut out, &|| worker_cancel.check())
                                },
                                publish,
                            ),
                            SaveAs::Workbook(selection) => save_staged(
                                &destination,
                                &worker_cancel,
                                |stage| {
                                    selection
                                        .write(&report, table, stage, &|| worker_cancel.check())
                                },
                                publish,
                            ),
                        }?;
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
                s.show_result_export(result, excel);
                if close && s.should_close(w, c) {
                    w.remove_window();
                }
                c.notify();
            });
        })
        .detach();
    }

    /// Whether closing must wait for the user, because a result save is running.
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
                "A result file is still being saved",
                "Tệp kết quả vẫn đang được lưu",
            ),
            Some(label(
                l,
                "If you stop now, the file may not be saved.",
                "Nếu dừng bây giờ, tệp có thể không được lưu.",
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

    fn show_result_export(
        &mut self,
        result: Result<(PathBuf, ExportStats), SaveError>,
        excel: bool,
    ) {
        let l = self.locale;
        let cancelled = if excel {
            Msg::Source("Excel save cancelled.", "Đã hủy lưu tệp Excel.")
        } else {
            Msg::Source("CSV save cancelled.", "Đã hủy lưu CSV.")
        };
        let notice = |stats: ExportStats| {
            if excel {
                String::new()
            } else {
                stats.notice(l)
            }
        };
        let reason = match result {
            Ok((path, stats)) => {
                let saved = if excel {
                    label(l, "Excel file saved to", "Đã lưu tệp Excel vào")
                } else {
                    label(l, "CSV saved to", "Đã lưu CSV vào")
                };
                self.set_export_feedback(
                    format!("{saved} {}.{}", path.display(), notice(stats)),
                    false,
                );
                return;
            }
            Err(SaveError::Cancelled) => {
                self.set_export_notice(cancelled, false);
                return;
            }
            Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::Interrupted => {
                self.set_export_notice(cancelled, false);
                return;
            }
            Err(SaveError::Uncertain { path, error, stats }) => {
                let message = label(
                    l,
                    "The file is visible, but durability could not be confirmed.",
                    "Tệp đã xuất hiện, nhưng chưa xác nhận được lưu bền vững.",
                );
                self.set_export_feedback(
                    format!("{message} {} ({error}).{}", path.display(), notice(stats)),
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
        let failed = if excel {
            label(
                l,
                "Could not save the Excel file.",
                "Không thể lưu tệp Excel.",
            )
        } else {
            label(l, "Could not save CSV.", "Không thể lưu CSV.")
        };
        self.set_export_feedback(format!("{failed} {reason}"), true);
    }
}

#[cfg(test)]
#[path = "result_export_test.rs"]
pub(super) mod tests;
