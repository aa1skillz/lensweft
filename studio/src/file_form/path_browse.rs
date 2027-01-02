//! The system file and folder dialogs beside a literal path editor. A choice
//! stages the path. Read CSV also checks a bounded sample of an explicitly
//! selected file. No Runtime file permission follows.
use super::*;
use gpui::PathPromptOptions;
use lensweft_editor::workflow::FilePathList;
use std::path::{Path, PathBuf};

#[path = "file_rows.rs"]
mod file_rows;
use file_rows::FileRows;
#[path = "path_sample.rs"]
pub(in crate::studio::file_form) mod path_sample;
#[path = "pdf_intake.rs"]
mod pdf_intake;

pub(super) fn counted(
    locale: Locale,
    count: usize,
    singular: &str,
    plural: &str,
    vi: &str,
) -> String {
    let unit = match locale {
        Locale::En if count == 1 => singular,
        Locale::En => plural,
        Locale::Vi => vi,
    };
    format!("{} {unit}", locale.quantity(count))
}

/// What a path field means to its Action, which decides the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Open(Option<&'static str>),
    OpenMany(Option<&'static str>),
    /// The destination of a new file, with the name to suggest.
    Save(&'static str),
    Folder,
}

impl Pick {
    fn for_field(entry: &Entry, field: &Field) -> Option<Self> {
        if field.role != FieldRole::Input {
            return None;
        }
        let extension = match entry.id {
            "file.unzip" => Some("zip"),
            "csv.read" => Some("csv"),
            id if id.starts_with("pdf.") => Some("pdf"),
            id if id.starts_with("excel.") => Some("xlsx"),
            _ => None,
        };
        match (entry.id, field.key, &field.ty) {
            (_, _, FieldType::FolderPath) => Some(Self::Folder),
            ("file.zip" | "pdf.merge", "files", FieldType::List) => Some(Self::OpenMany(extension)),
            ("file.zip", "destination", FieldType::FilePath) => Some(Self::Save("archive.zip")),
            ("pdf.extract_pages", "destination", FieldType::FilePath) => {
                Some(Self::Save("pages.pdf"))
            }
            ("pdf.merge", "path", FieldType::FilePath) => Some(Self::Save("merged.pdf")),
            ("excel.create_file", "path", FieldType::FilePath) => Some(Self::Save("workbook.xlsx")),
            ("csv.write", "path", FieldType::FilePath) => Some(Self::Save("output.csv")),
            ("file.write_text", "path", FieldType::FilePath) => Some(Self::Save("output.txt")),
            ("file.copy" | "file.move", "destination", FieldType::FilePath) => {
                Some(Self::Save("file"))
            }
            (_, _, FieldType::FilePath) => Some(Self::Open(extension)),
            _ => None,
        }
    }

    fn label(self) -> Msg {
        match self {
            Self::Open(_) => Msg::Source("Choose file", "Chọn tệp"),
            Self::OpenMany(_) => Msg::Source("Add files", "Thêm tệp"),
            Self::Save(_) => Msg::Source("Choose where to save", "Chọn nơi lưu"),
            Self::Folder => Msg::Source("Choose folder", "Chọn thư mục"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Folder => Icon::ChooseFolder,
            Self::Open(_) | Self::OpenMany(_) | Self::Save(_) => Icon::ChooseFile,
        }
    }

    fn extension(self) -> Option<&'static str> {
        match self {
            Self::Open(extension) | Self::OpenMany(extension) => extension,
            Self::Save(name) => Path::new(name).extension().and_then(|text| text.to_str()),
            Self::Folder => None,
        }
    }
}

const BROWSE: Msg = Msg::Source("Browse…", "Duyệt…");
const NOT_TEXT: Msg = Msg::Source(
    "That path cannot be stored as text. Choose another one.",
    "Không thể lưu đường dẫn đó dưới dạng văn bản. Hãy chọn đường dẫn khác.",
);
const LIST_INVALID: Msg = Msg::Source(
    "Fix or clear the current list before adding files.",
    "Sửa hoặc xóa danh sách hiện tại trước khi thêm tệp.",
);
const LIST_TOO_LONG: Msg = Msg::Source(
    "These files do not fit in one list. Add fewer files or use shorter paths.",
    "Các tệp này không vừa trong một danh sách. Hãy thêm ít tệp hơn hoặc dùng đường dẫn ngắn hơn.",
);
const CHANGED: Msg = Msg::Source(
    "The field changed while the dialog was open. Your text was kept.",
    "Trường đã thay đổi khi hộp thoại đang mở. Nội dung bạn nhập được giữ nguyên.",
);
const FAILED: Msg = Msg::Source(
    "The system dialog could not open. Enter the path instead.",
    "Không mở được hộp thoại hệ thống. Hãy nhập đường dẫn.",
);

struct Browse {
    pick: Pick,
    focus: FocusHandle,
    files: Option<FileRows>,
}

/// The dialogs one open form offers, by row.
pub(super) struct PathBrowse {
    rows: Vec<Option<Browse>>,
    note: Option<(usize, SharedString)>,
    observation: Option<path_sample::Observation>,
    pub(super) range_open: bool,
    range_watch: Option<gpui::Subscription>,
    range_sample: Option<gpui::Task<()>>,
    request: Option<Rc<()>>,
    /// The file that the last dialog gave, and its row.
    chosen: Option<(usize, String)>,
}

impl PathBrowse {
    pub(super) fn new(entry: &Entry, rows: &[Row], cx: &App) -> Self {
        Self {
            rows: rows
                .iter()
                .map(|row| {
                    let input = row.input.as_ref()?;
                    let pick = Pick::for_field(entry, row.field)?;
                    let files = matches!(pick, Pick::OpenMany(_)).then(|| {
                        let mut files = FileRows::default();
                        if one_field::lists()
                            && let Ok(paths) =
                                serde_json::from_str::<Vec<String>>(input.entity().read(cx).value())
                        {
                            files.resize(paths.len(), cx);
                        }
                        files
                    });
                    Some(Browse {
                        pick,
                        focus: cx.focus_handle().tab_stop(true),
                        files,
                    })
                })
                .collect(),
            note: None,
            observation: None,
            range_open: false,
            range_watch: None,
            range_sample: None,
            request: None,
            chosen: None,
        }
    }

    /// The control of a row, only while the row is on its literal.
    pub(super) fn focus(&self, index: usize, row: &Row) -> Option<&FocusHandle> {
        row.literal()?;
        Some(&self.rows.get(index)?.as_ref()?.focus)
    }

    /// The file of a row, only while the row still says what the dialog gave.
    fn chosen_file(&self, rows: &[Row], cx: &App) -> Option<String> {
        let (index, path) = self.chosen.as_ref()?;
        let text = rows.get(*index)?.literal()?.read(cx);
        (!text.is_composing() && text.value() == path).then(|| path.clone())
    }

    pub(super) fn note(&self, index: usize, theme: Theme) -> Option<impl IntoElement + use<>> {
        let (_, note) = self.note.as_ref().filter(|(row, _)| *row == index)?;
        Some(
            div()
                .id("path-browse-note")
                .debug_selector(|| "path-browse-note".into())
                .role(Role::Status)
                .aria_label(note.clone())
                .flex_none()
                .min_w_0()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(note.clone()),
        )
    }
}

/// The text to stage, or why the choice cannot be used.
fn staged(pick: Pick, current: &str, chosen: &[PathBuf]) -> Result<String, Msg> {
    let mut paths = Vec::with_capacity(chosen.len());
    for path in chosen {
        paths.push(path.to_str().ok_or(NOT_TEXT)?.to_owned());
    }
    if !matches!(pick, Pick::OpenMany(_)) {
        return paths.pop().ok_or(NOT_TEXT);
    }
    // The Editor owns the bounds of a file list.
    let mut list: Vec<String> = if current.trim().is_empty() {
        Vec::new()
    } else {
        let list: Vec<String> = serde_json::from_str(current).map_err(|_| LIST_INVALID)?;
        if !list.is_empty() {
            FilePathList::new(list.clone()).ok_or(LIST_INVALID)?;
        }
        list
    };
    for path in paths {
        if !list.contains(&path) {
            list.push(path);
        }
    }
    FilePathList::new(list.clone()).ok_or(LIST_TOO_LONG)?;
    serde_json::to_string_pretty(&list).map_err(|_| LIST_INVALID)
}

/// Said beside the field, and never a refusal: an Action may accept a file
/// whatever it is called.
fn unexpected_extension(pick: Pick, chosen: &[PathBuf], locale: Locale) -> Option<SharedString> {
    let expected = pick.extension()?;
    chosen
        .iter()
        .any(|path| {
            !path.extension().is_some_and(|found| {
                found.eq_ignore_ascii_case(expected)
                    || (pick == Pick::Open(Some("csv"))
                        && ["tsv", "txt"]
                            .iter()
                            .any(|extension| found.eq_ignore_ascii_case(extension)))
            })
        })
        .then(|| {
            match locale {
                Locale::En => format!("This Action normally uses a .{expected} file."),
                Locale::Vi => format!("Hành động này thường dùng tệp .{expected}."),
            }
            .into()
        })
}

impl BindingForm {
    /// The file that the user chose in this form for a step that reads a
    /// table: in the system dialog, or with Check file. A typed path alone is
    /// no choice, so nothing opens it.
    pub(in crate::studio) fn chosen_table_file(&self, cx: &App) -> Option<String> {
        if !matches!(self.entry.id, "csv.read" | "excel.read_file") {
            return None;
        }
        let checked = self.csv_check.as_ref();
        self.path_browse
            .chosen_file(&self.rows, cx)
            .or_else(|| checked?.checked_file(&self.rows, cx))
    }
}

impl Studio {
    pub(super) fn path_browse_button(
        &self,
        form: &BindingForm,
        index: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        self.path_browse_button_named(form, index, BROWSE, theme, cx)
    }

    pub(super) fn path_browse_button_named(
        &self,
        form: &BindingForm,
        index: usize,
        title: Msg,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let row = form.rows.get(index)?;
        let focus = form.path_browse.focus(index, row)?;
        let pick = form.path_browse.rows.get(index)?.as_ref()?.pick;
        let locale = self.locale;
        let browse = title == BROWSE;
        // Short beside the editor; the dialog and the accessible name say which.
        let title = locale.label(title);
        let purpose = locale.label(pick.label());
        let click = focus.clone();
        let keyboard = focus.clone();
        Some(
            div()
                .relative()
                .flex_none()
                .children(form.exact_control_reveal(focus))
                .child(
                    button(theme, focus)
                        .debug_selector(move || format!("path-browse-{index}"))
                        .track_focus(focus)
                        .key_context("ActivateChoice")
                        .aria_label(format!(
                            "{title} {purpose} · {}",
                            form_label(form.entry, row.field, locale)
                        ))
                        .px_2()
                        .when(browse, |button| button.child(pick.icon().glyph(theme.ink)))
                        .child(title)
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                            this.browse_path(index, &keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.browse_path(index, &click, w, c);
                        })),
                )
                .into_any_element(),
        )
    }

    pub(super) fn open_binding_form(&mut self) -> Option<&mut BindingForm> {
        match &mut self.picker.as_mut()?.phase {
            Phase::Bindings(form) => Some(form),
            _ => None,
        }
    }

    fn browse_path(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy
            || !painted.is_rendered(window)
            || self
                .picker
                .as_ref()
                .is_none_or(|picker| picker.is_composing(cx))
        {
            return;
        }
        let locale = self.locale;
        let workflow = self
            .document
            .editable()
            .and_then(|draft| draft.path())
            .and_then(Path::parent)
            .map(Path::to_owned);
        let Some(form) = self.open_binding_form() else {
            return;
        };
        let Some((pick, before)) = form.rows.get(index).and_then(|row| {
            (form.path_browse.focus(index, row)? == painted).then_some(())?;
            Some((
                form.path_browse.rows[index].as_ref()?.pick,
                row.literal()?.read(cx).value().to_owned(),
            ))
        }) else {
            return;
        };
        let request = Rc::new(());
        form.path_browse.note = None;
        form.path_browse.request = Some(request.clone());
        self.file_busy = true;
        cx.stop_active_drag(window);
        cx.notify();
        let prompt = |cx: &mut Context<Self>, files, multiple| {
            cx.prompt_for_paths(PathPromptOptions {
                files,
                directories: !files,
                multiple,
                prompt: Some(locale.label(pick.label()).into()),
            })
        };
        // Exactly one of the two dialogs opens.
        let (paths, new_path) = match pick {
            Pick::Open(_) => (Some(prompt(cx, true, false)), None),
            Pick::OpenMany(_) => (Some(prompt(cx, true, true)), None),
            Pick::Folder => (Some(prompt(cx, false, false)), None),
            Pick::Save(name) => {
                let typed = Path::new(&before);
                let directory = typed
                    .parent()
                    .filter(|parent| parent.is_absolute())
                    .map(Path::to_owned)
                    .or(workflow)
                    .unwrap_or_default();
                let name = typed.file_name().and_then(|n| n.to_str()).unwrap_or(name);
                (None, Some(cx.prompt_for_new_path(&directory, Some(name))))
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let reply = match (paths, new_path) {
                (Some(paths), _) => paths.await.ok().and_then(Result::ok),
                (_, Some(path)) => path
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(|path| path.map(|path| vec![path])),
                _ => None,
            };
            this.update_in(cx, |this, window, cx| {
                this.file_busy = false;
                this.receive_path(index, &request, &before, reply, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `None` is a dialog that failed, `Some(None)` one that was cancelled.
    fn receive_path(
        &mut self,
        index: usize,
        request: &Rc<()>,
        before: &str,
        reply: Option<Option<Vec<PathBuf>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = self.locale;
        let Some(form) = self.open_binding_form() else {
            return;
        };
        // A reply for a form that is gone, or for an earlier dialog, is dropped.
        if !form
            .path_browse
            .request
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, request))
        {
            return;
        }
        form.path_browse.request = None;
        let Some((browse, input)) = form.rows.get(index).and_then(|row| {
            Some((
                form.path_browse.rows[index].as_mut()?,
                row.literal()?.clone(),
            ))
        }) else {
            return;
        };
        let pick = browse.pick;
        let result = match reply {
            None if browse.files.is_some() && one_field::lists() => Err(Msg::Source(
                "Could not open the file picker. Try Browse again.",
                "Không mở được hộp chọn tệp. Hãy bấm Duyệt lại.",
            )),
            None => Err(FAILED),
            Some(None) => return,
            Some(Some(chosen)) if chosen.is_empty() => return,
            Some(Some(_)) if input.read(cx).is_composing() || input.read(cx).value() != before => {
                Err(CHANGED)
            }
            Some(Some(chosen)) => staged(pick, before, &chosen).map(|text| (text, chosen)),
        };
        match result {
            Err(reason) => {
                form.path_browse.note = Some((index, locale.label(reason).into()));
            }
            Ok((text, chosen)) => {
                form.path_browse.note =
                    unexpected_extension(pick, &chosen, locale).map(|note| (index, note));
                form.path_browse.observation = None;
                form.path_browse.chosen =
                    matches!(pick, Pick::Open(_)).then(|| (index, text.clone()));
                let mut ordered = None;
                let focus = match browse.files.as_mut().filter(|_| one_field::lists()) {
                    Some(files) => {
                        let paths: Vec<String> = serde_json::from_str(&text)
                            .expect("the file picker stages a validated list");
                        files.resize(paths.len(), cx);
                        ordered = Some(paths);
                        browse.focus.clone()
                    }
                    None => input.focus_handle(cx),
                };
                input.update(cx, |input, cx| input.restore_value(&text, window, cx));
                window.focus(&focus, cx);
                if let Some(form) = self.open_binding_form() {
                    form.reveal_focus(window, cx);
                }
                if let Some(picker) = &mut self.picker {
                    picker.error = None;
                }
                if let Some(ordered) = ordered {
                    self.inspect_merge_pdf_files(index, ordered, &chosen, window, cx);
                }
                self.start_csv_check(index, None, window, cx);
                self.sample_chosen_file(window, cx);
            }
        }
    }

    #[cfg(test)]
    pub(in crate::studio::file_form) fn receive_gallery_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.open_binding_form().expect("the file form is open");
        let request = form
            .path_browse
            .request
            .clone()
            .expect("Browse was requested");
        let before = form.rows[0].literal().unwrap().read(cx).value().to_owned();
        self.file_busy = false;
        self.receive_path(0, &request, &before, Some(Some(paths)), window, cx);
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "path_browse_test.rs"]
mod tests;
