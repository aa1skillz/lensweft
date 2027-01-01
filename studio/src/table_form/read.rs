//! Read CSV: which file, and how it is written. Choosing the file is what
//! allows Studio to open it; a path that was only typed is asked for beside
//! the settings.
use super::*;
use crate::{
    catalog::Msg,
    ui::parts::{Button, Parts},
};
use file_form::CsvReadOption;
use gpui::PathPromptOptions;
use lensweft_editor::{
    Input, PriorTextTarget,
    workflow::{DraftEditError, typed_table::RuleValue},
};
use lensweft_runtime::{
    ReadError, RememberedFile, SelectedFile,
    csv::{CsvPreview, EncodingReason, check_held, check_selected},
    limits::MAX_TABLE_FILE_BYTES,
};
use lensweft_wait::{Deadline, StopSignal};
use std::{collections::HashSet, sync::Arc};
use view::{Choices, Named, Pick, problem_line};

pub(super) const ID: &str = "csv.read";
pub(super) const NAME: Msg = Msg::Source("Read CSV", "Đọc CSV");
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the table", "Tên của bảng"),
    name: Msg::Source("Table", "Bảng"),
}];
const NO_FILE: Msg = Msg::Source(
    "Choose a file to see its rows here.",
    "Chọn một tệp để xem các hàng ở đây.",
);
const LOOKING: Msg = Msg::Source("Looking at the file…", "Đang xem tệp…");
const STILL_LOOKING: Msg = Msg::Source(
    "Studio is still looking at the file. Press Apply again in a moment.",
    "Studio vẫn đang xem tệp. Hãy nhấn Áp dụng lại sau giây lát.",
);
const PATH_NEEDED: Msg = Msg::Source("Choose the file to read.", "Hãy chọn tệp cần đọc.");
const NOT_WHOLE: Msg = Msg::Source(
    "Give the whole path, from the drive on, or use Browse.",
    "Hãy nhập đường dẫn đầy đủ, từ tên ổ đĩa, hoặc dùng Duyệt.",
);
const NOT_TEXT: Msg = Msg::Source(
    "That path cannot be stored as text. Choose another file.",
    "Không thể lưu đường dẫn đó dưới dạng văn bản. Hãy chọn tệp khác.",
);
const DIALOG_FAILED: Msg = Msg::Source(
    "The system dialog could not open. Enter the path instead.",
    "Không mở được hộp thoại hệ thống. Hãy nhập đường dẫn.",
);
const TOO_LARGE: Msg = Msg::Source(
    "The workflow would be too large to save. Take out some steps first.",
    "Quy trình sẽ quá lớn để lưu. Hãy bớt vài bước trước.",
);
const OPTIONS: [CsvReadOption; 2] = [CsvReadOption::Delimiter, CsvReadOption::Encoding];
const FILE: Msg = Msg::Source("File", "Tệp");

fn option_label(option: CsvReadOption) -> Msg {
    match option {
        CsvReadOption::Delimiter => Msg::Source("Separator", "Dấu phân cách"),
        CsvReadOption::Encoding => Msg::Source("Encoding", "Bảng mã"),
    }
}

/// A look at the start of the file, to find out how it is written.
struct Look {
    path: String,
    token: Rc<()>,
    stop: StopSignal,
    /// None while it is on the way.
    found: Option<Option<CsvPreview>>,
    /// A native choice can supersede a previous choice even if it cannot be remembered.
    from_picker: bool,
    picked: Option<RememberedFile>,
}

impl Drop for Look {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

pub(super) struct Read {
    pub(super) path: ValueField,
    path_sources: Vec<PathSource>,
    browse: FocusHandle,
    /// The place of the separator and of the encoding in their lists, where the
    /// user chose one.
    options: [usize; 2],
    /// The user set it, so the look at the file does not.
    by_user: [bool; 2],
    /// Settings of a saved step are those of its file, not of the next one.
    of_file: Option<String>,
    option_focus: [FocusHandle; 2],
    look: Option<Look>,
    /// The name of the table as the form made it from the file.
    made: String,
}

struct PathSource {
    id: Id,
    ty: Scalar,
    name: String,
    origin: Msg,
}

/// The settings of a saved step, when the form can hold all of them.
struct Saved {
    path: RuleValue,
    /// None where the step leaves it to the runtime.
    options: [Option<usize>; 2],
}

impl Saved {
    fn of(action: &Action) -> Option<(&CatalogAction, Self)> {
        let Action::Catalog(node) = action else {
            return None;
        };
        if (action.id(), action.version()) != (ID, 1) {
            return None;
        }
        let bindings = node.bindings();
        let known =
            |name: &String| name == "path" || OPTIONS.iter().any(|option| option.key() == name);
        if !bindings.inputs.keys().all(known) || !bindings.outputs.contains_key("table") {
            return None;
        }
        let path = match bindings.inputs.get("path")? {
            Input::FilePath(path) => RuleValue::Literal(path.to_string()),
            Input::Variable(id) => RuleValue::Variable(id.clone()),
            _ => return None,
        };
        let mut options = [None; 2];
        for (at, option) in OPTIONS.into_iter().enumerate() {
            options[at] = match bindings.inputs.get(option.key()) {
                None => None,
                Some(Input::Text(id)) => {
                    let known = option.ids().iter().position(|one| *one == id.as_str());
                    Some(known?)
                }
                Some(_) => return None,
            };
        }
        Some((node, Self { path, options }))
    }
}

/// Whether the form of Read CSV can change this saved step.
pub(in crate::studio) fn holds_read(action: &Action) -> bool {
    Saved::of(action).is_some()
}

/// "orders_december.csv" gives "Orders december".
fn table_name(path: &str) -> Option<String> {
    let stem = std::path::Path::new(path).file_stem()?.to_str()?;
    let words = stem.replace(['_', '-'], " ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let first = words.chars().next().filter(|first| !first.is_control())?;
    let rest = &words[first.len_utf8()..];
    let mut name = first.to_uppercase().chain(rest.chars()).collect::<String>();
    name.truncate(name.floor_char_boundary(80));
    Some(name.trim_end().to_owned())
}

impl Read {
    fn new(
        locale: Locale,
        name: String,
        saved: Option<Saved>,
        path_sources: Vec<PathSource>,
        cx: &mut Context<Studio>,
    ) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        let (browse, first, second) = (stop(), stop(), stop());
        let hint = locale.label(Msg::Source(
            "Paste a path, or browse",
            "Dán đường dẫn, hoặc duyệt",
        ));
        let label = locale.label(Msg::Source("File", "Tệp"));
        Self {
            of_file: match &saved {
                Some(Saved {
                    path: RuleValue::Literal(path),
                    ..
                }) => Some(path.clone()),
                _ => None,
            },
            options: saved
                .as_ref()
                .map_or([0; 2], |saved| saved.options.map(Option::unwrap_or_default)),
            by_user: saved.as_ref().map_or([false; 2], |saved| {
                saved.options.map(|option| option.is_some())
            }),
            path: ValueField::file(saved.map(|saved| saved.path), hint, label, cx),
            path_sources,
            browse,
            option_focus: [first, second],
            look: None,
            made: name,
        }
    }

    /// The file, the separator, the encoding.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let mut file: Vec<_> = self.path.stops(cx).collect();
        file.push(self.browse.clone());
        let options = self.option_focus.iter().map(|focus| vec![focus.clone()]);
        [file].into_iter().chain(options).collect()
    }

    pub(super) fn part_focus(&self, place: Open) -> Option<FocusHandle> {
        match place {
            Open::File => Some(self.path.focus.clone()),
            Open::Option(at) => self.option_focus.get(at).cloned(),
            _ => None,
        }
    }

    pub(super) fn first_focus(&self, cx: &App) -> FocusHandle {
        match self.path.variable {
            Some(_) => self.path.focus.clone(),
            None => self.path.input.focus_handle(cx),
        }
    }

    pub(super) fn typed_path(&self, cx: &App) -> Option<String> {
        let typed = self.path.variable.is_none();
        typed.then(|| {
            let path = self.path.input.read(cx).value().trim();
            // "Copy as path" in Windows puts quotation marks around it.
            let bare = path.strip_prefix('"').and_then(|p| p.strip_suffix('"'));
            bare.unwrap_or(path).to_owned()
        })
    }

    /// The place of this option in its list: the choice of the user, or what
    /// was found in the file that the field names now.
    fn option(&self, at: usize, cx: &App) -> usize {
        if self.by_user[at] {
            return self.options[at];
        }
        self.seen(at, cx).unwrap_or_default()
    }

    pub(super) fn explicit_options(&self) -> [Option<usize>; 2] {
        std::array::from_fn(|at| self.by_user[at].then_some(self.options[at]))
    }

    /// What the file itself shows for this option.
    fn seen(&self, at: usize, cx: &App) -> Option<usize> {
        let sample = self.found(cx)?;
        let id = match OPTIONS[at] {
            CsvReadOption::Delimiter => sample.delimiter?.id(),
            CsvReadOption::Encoding => sample.encoding.id(),
        };
        OPTIONS[at].ids().iter().position(|one| *one == id)
    }

    /// Whether the file that the field names now is still looked at.
    fn looks(&self, cx: &App) -> bool {
        let path = self.typed_path(cx);
        let look = self.look.as_ref().filter(|look| look.found.is_none());
        look.is_some_and(|look| path.as_ref() == Some(&look.path))
    }

    /// The inputs of the step. What the runtime takes by itself is left out.
    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<Vec<(String, Input)>, Problem> {
        let wrong = |words: Msg| Problem {
            at: Spot::Item(0),
            words: locale.label(words),
        };
        let path = match (&self.path.variable, self.typed_path(cx)) {
            (Some(id), _) => Input::Variable(id.clone()),
            (None, Some(path)) if path.is_empty() => return Err(wrong(PATH_NEEDED)),
            (None, Some(path)) if !std::path::Path::new(&path).is_absolute() => {
                return Err(wrong(NOT_WHOLE));
            }
            (None, path) => Input::FilePath(path.unwrap_or_default()),
        };
        let mut inputs = vec![("path".to_owned(), path)];
        // A comma that the user chose is saved, too: the step then takes a file
        // with one column as it is.
        for (at, option) in OPTIONS.into_iter().enumerate() {
            let place = self.option(at, cx);
            if place > 0 || self.by_user[at] {
                let id = Input::Text(option.ids()[place].to_owned());
                inputs.push((option.key().to_owned(), id));
            }
        }
        Ok(inputs)
    }

    /// Why there are no rows to ask for yet.
    pub(super) fn waits(&self, cx: &App) -> Option<Msg> {
        let empty = self.typed_path(cx).is_some_and(|path| path.is_empty());
        match (empty, self.looks(cx)) {
            (true, _) => Some(NO_FILE),
            (false, true) => Some(LOOKING),
            (false, false) => None,
        }
    }

    /// What was found in the file that the field names now.
    fn found(&self, cx: &App) -> Option<&CsvPreview> {
        let look = self.look.as_ref()?;
        let same = self.typed_path(cx).as_ref() == Some(&look.path);
        look.found.as_ref()?.as_ref().filter(|_| same)
    }

    pub(super) fn path_menu_labels(&self, locale: Locale) -> Vec<SharedString> {
        self.path_sources
            .iter()
            .map(|source| {
                let name = file_form::field_anatomy::bare(&source.name);
                format!("{name} · {}", locale.label(source.origin)).into()
            })
            .collect()
    }
}

fn path_sources(draft: &Draft, target: PriorTextTarget<'_>) -> Vec<PathSource> {
    let Some(field) = crate::catalog::registered_entry(ID, 1).and_then(|entry| {
        entry
            .fields()
            .find(|field| field.key == "path" && field.role == lensweft_catalog::Role::Input)
    }) else {
        return Vec::new();
    };
    let computed: HashSet<_> = draft
        .editor()
        .prior_produced_text_sources(target, ID, 1, field, None)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let all = draft.document().variables();
    let names = file_form::name_counts(all);
    all.iter()
        .filter_map(|one| {
            let origin = if one.validate_reference(field).is_ok() {
                Msg::Source("Workflow input", "Đầu vào quy trình")
            } else if computed.contains(&one.id) {
                Msg::Source("Earlier step result", "Kết quả bước trước")
            } else {
                return None;
            };
            Some(PathSource {
                id: one.id.clone(),
                ty: one.ty,
                name: file_form::variable_label(one, &names),
                origin,
            })
        })
        .collect()
}

impl Studio {
    /// Open the form for a new step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_read_form(
        &mut self,
        saved: Option<&Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(pin), Some(picker), Some(draft)) = (
            DraftPin::current(self),
            &self.picker,
            self.document.editable(),
        ) else {
            return;
        };
        let place = Place {
            pin,
            slot: picker.target.slot.clone(),
            locale: picker.filter.locale,
            known: None,
        };
        let name = draft.free_name(place.locale.label(GIVES[0].name), &[]);
        let (node, saved) = match saved.map(Saved::of) {
            Some(Some((node, saved))) => (Some(node), Some(saved)),
            Some(None) => return,
            None => (None, None),
        };
        // The form pins the workflow revision and target. Resolve definite
        // assignment once, before rendering the picker.
        let target = match picker.saved_table.as_ref() {
            Some(step) => PriorTextTarget::Saved {
                workflow: &step.workflow,
                revision: step.revision,
                node: &step.node_id,
            },
            None => PriorTextTarget::Insert(&place.slot),
        };
        let read = Read::new(place.locale, name, saved, path_sources(draft, target), cx);
        self.show_table_form(place, Kind::Read(Box::new(read)), node, window, cx);
        self.look_at_read_file(cx);
    }

    /// The form of the chosen step. The keyboard goes back to `restore`.
    pub(in crate::studio) fn reopen_read_form(
        &mut self,
        pin: &DraftPin,
        step: &Id,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.may_open_form(window) || !pin.matches(self) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let selected = draft.selected.as_ref() == Some(step) && draft.additional_steps.is_empty();
        let Some(Node::Action { action, .. }) = draft.selected_node().filter(|_| selected) else {
            return;
        };
        let action = action.clone();
        if !holds_read(&action) {
            return;
        }
        let target =
            lensweft_editor::workflow::column_identity::authoring_provider::SavedTableTarget {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                node_id: step.clone(),
            };
        let after = draft.target_after_selection();
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.saved_table = Some(target);
            self.open_read_form(Some(&action), window, cx);
        }
    }

    /// The file, how it is written and the table, and the way to the form.
    pub(in crate::studio) fn saved_read_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (node, saved) = Saved::of(action)?;
        let locale = self.locale;
        let pin = DraftPin::current(self)?;
        let step = draft.selected.clone()?;
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let named = |id: &Id, gone: Msg| {
            let variable = variables.iter().find(|one| one.id == *id);
            variable.map_or_else(
                || locale.label(gone).to_owned(),
                |one| file_form::variable_label(one, &names),
            )
        };
        let row = |label, value: String, icon, tip: Option<String>| step_summary::Row {
            two_lines: false,
            table: None,
            ink: None,
            label,
            value: value.into(),
            icon,
            tip: tip.map(SharedString::from),
        };
        let mut rows = vec![match saved.path {
            RuleValue::Literal(path) => {
                let name = flowchart_node_output::file_name(&path).unwrap_or(&path);
                row(FILE, name.to_owned(), None, Some(path.clone()))
            }
            RuleValue::Variable(id) => row(
                FILE,
                named(
                    &id,
                    Msg::Source("Data item not found", "Không tìm thấy mục dữ liệu"),
                ),
                Some(Icon::Variable),
                None,
            ),
        }];
        for (at, option) in OPTIONS.into_iter().enumerate() {
            let words = option.choice_label(saved.options[at].unwrap_or_default() + 1, locale);
            rows.push(row(option_label(option), words.to_owned(), None, None));
        }
        let table = node.bindings().outputs.get("table")?;
        let table = named(table, Msg::Source("Table not found", "Không tìm thấy bảng"));
        let result = Msg::Source("Result", "Kết quả");
        rows.push(row(result, table, Some(Icon::Table), None));
        let of = step.clone();
        let open = Rc::new(
            move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let restore = studio.edit_all_focus.clone();
                studio.reopen_read_form(&pin, &of, restore, window, cx);
            },
        );
        let panel = div()
            .id("saved-read")
            .debug_selector(|| "saved-read".into())
            .flex()
            .flex_col()
            .min_w_0()
            .gap_3()
            .child(step_summary::rows(rows, locale, theme, cx))
            .child(self.edit_step_button("saved-read-edit", open, theme, cx))
            .child(self.step_rows(&step, theme, self.row_height()));
        // The one step of the shipped sample, which only tests can still try.
        #[cfg(all(test, target_os = "linux"))]
        let panel = panel.when(super::super::csv_step::eligible(draft), |panel| {
            panel.child(self.step_controls(draft, theme, cx))
        });
        Some(panel.into_any_element())
    }

    fn read_form(&mut self) -> Option<(&mut Read, &mut ValueField, Locale)> {
        let form = self.picker.as_mut()?.table_form.as_mut()?;
        let locale = form.place.locale;
        let Kind::Read(read) = &mut form.kind else {
            return None;
        };
        Some((read, form.result.first_mut()?, locale))
    }

    /// The system dialog. Its answer is a choice, so the file can be opened.
    fn browse_read_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.table_form_current(window, cx) {
            return;
        }
        let Some((read, _, locale)) = self.read_form() else {
            return;
        };
        let own = read.browse.clone();
        self.file_busy = true;
        cx.stop_active_drag(window);
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                locale
                    .label(Msg::Source("Choose the file to read", "Chọn tệp cần đọc"))
                    .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let reply = prompt.await;
            let _ = this.update_in(cx, |studio, window, cx| {
                studio.file_busy = false;
                cx.notify();
                // The answer to a form that is gone is dropped.
                if studio
                    .read_form()
                    .is_none_or(|(read, ..)| read.browse != own)
                {
                    return;
                }
                let chosen = match reply {
                    Ok(Ok(None)) => return,
                    Ok(Ok(Some(paths))) => match paths.first() {
                        Some(path) => path.to_str().map(str::to_owned).ok_or(NOT_TEXT),
                        None => return,
                    },
                    _ => Err(DIALOG_FAILED),
                };
                match chosen {
                    Ok(path) => studio.take_read_file(path, window, cx),
                    Err(words) => studio.show_read_problem(words, cx),
                }
            });
        })
        .detach();
    }

    fn show_read_problem(&mut self, words: Msg, cx: &mut Context<Self>) {
        let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
        if let Some(form) = form {
            form.problem = Some(Problem {
                at: Spot::Item(0),
                words: form.place.locale.label(words),
            });
            cx.notify();
        }
    }

    pub(in crate::studio) fn take_read_file(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((read, ..)) = self.read_form() else {
            return;
        };
        read.path.variable = None;
        if read.of_file.take_if(|saved| *saved != path).is_some() {
            read.by_user = [false; 2];
        }
        // The same file can be another one by now, or one that opens.
        read.look = None;
        let input = read.path.input.clone();
        input.update(cx, |input, cx| input.restore_value(&path, window, cx));
        window.focus(&read.browse, cx);
        self.given_columns.choose_file(path);
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.preview.files = None;
            form.preview.selection += 1;
        }
        self.name_read_table(window, cx);
        self.inspect_read_file(true, cx);
        self.table_form_changed(cx);
    }

    /// Name the table after the file that the user allowed, unless they gave a
    /// name.
    pub(super) fn name_read_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.read_form().and_then(|(read, ..)| read.typed_path(cx));
        let allowed = self.given_columns.chosen_files();
        let typed = typed.filter(|path| allowed.contains(path));
        // The name of an earlier file does not stay for another one.
        let locale = self.read_form().map(|(.., locale)| locale);
        let name = typed.and_then(|path| table_name(&path));
        let name = name.or(locale.map(|locale| locale.label(GIVES[0].name).to_owned()));
        let name = name.zip(self.document.editable());
        let name = name.map(|(name, draft)| draft.free_name(&name, &[]));
        if let Some((read, result, _)) = self.read_form()
            && let Some(name) = name
            && result.variable.is_none()
            && result.input.read(cx).value() == read.made
        {
            if name == read.made {
                return;
            }
            read.made = name.clone();
            result.input.clone().update(cx, |input, cx| {
                input.restore_value(&name, window, cx);
            });
        }
    }

    /// The user has allowed this path: find out how the file is written.
    pub(super) fn look_at_read_file(&mut self, cx: &mut Context<Self>) {
        self.inspect_read_file(false, cx);
    }

    fn inspect_read_file(&mut self, picked: bool, cx: &mut Context<Self>) {
        let allowed = self.given_columns.chosen_files().clone();
        let Some((read, ..)) = self.read_form() else {
            return;
        };
        let Some(path) = read.typed_path(cx).filter(|path| allowed.contains(path)) else {
            return;
        };
        // A file that could not be read is looked at again.
        let same = read.look.as_ref().filter(|look| look.path == path);
        if same.is_some_and(|look| look.picked.is_some() || !matches!(look.found, Some(None))) {
            return;
        }
        let from_picker = picked || same.is_some_and(|look| look.from_picker);
        let stop = StopSignal::default();
        let (token, control) = (Rc::new(()), Arc::new(stop.control()));
        read.look = Some(Look {
            path: path.clone(),
            token: token.clone(),
            stop,
            found: None,
            from_picker,
            picked: None,
        });
        let work = cx.background_spawn(async move {
            let deadline =
                Deadline::after(std::time::Duration::from_secs(5)).expect("valid fixed duration");
            if picked {
                let held = SelectedFile::hold_up_to(
                    path,
                    MAX_TABLE_FILE_BYTES as u64,
                    Arc::clone(&control),
                    deadline,
                )
                .ok();
                let found = held
                    .as_ref()
                    .and_then(|file| check_held(file, &control, deadline).ok());
                (found, held.and_then(SelectedFile::remember))
            } else {
                (check_selected(path, control, deadline).ok(), None)
            }
        });
        cx.spawn(async move |this, cx| {
            let (found, picked) = work.await;
            let _ = this.update(cx, |studio, cx| {
                let Some((read, ..)) = studio.read_form() else {
                    return;
                };
                let Some(look) = read.look.as_mut().filter(|l| Rc::ptr_eq(&l.token, &token)) else {
                    return;
                };
                look.found = Some(found);
                look.picked = picked;
                // The file that the step has already was chosen again: there is
                // nothing to apply, and the run need not ask for it either.
                if let Some(step) = studio.unchanged_step(cx) {
                    studio.remember_read_file(&step, cx);
                }
                studio.table_form_settled(cx);
            });
        })
        .detach();
    }

    fn remember_read_file(&mut self, step: &Id, cx: &App) {
        let Some((read, ..)) = self.read_form() else {
            return;
        };
        let path = read.typed_path(cx);
        let look = read
            .look
            .as_ref()
            .filter(|look| Some(look.path.as_str()) == path.as_deref());
        let picked = look.and_then(|look| look.picked.clone());
        if let Some(picked) = picked {
            self.read_file_choices.insert(step.clone(), picked);
        } else if look.is_some_and(|look| look.from_picker)
            || self
                .read_file_choices
                .get(step)
                .is_some_and(|file| Some(file.scope()) != path.as_deref())
        {
            self.read_file_choices.remove(step);
        }
    }

    /// The step in a workflow of its own, to see its rows. A path in the step
    /// needs nothing of the steps before it, so these are left out.
    pub(super) fn read_form_wire(
        &self,
        form: &TableForm,
        step: &Id,
        (action, table): (Action, Option<Variable>),
    ) -> Option<StagedWire> {
        use lensweft_editor::{
            Command,
            workflow::{OpenedWorkflow, column_identity::saved::decode_for_run},
        };
        let mut bytes = self.document.editable()?.workflow_draft().to_bytes().ok()?;
        let Action::Catalog(node) = &action else {
            return None;
        };
        let alone = matches!(node.bindings().inputs.get("path"), Some(Input::FilePath(_)));
        if alone {
            let mut wire: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
            let wire = wire.as_object_mut()?;
            let used = node.bindings().outputs.values().next()?.as_str();
            let variables = wire.get_mut("variables")?.as_array_mut()?;
            variables.retain(|one| one["id"] == used);
            let keep = [
                "schema_version",
                "workflow_id",
                "name",
                "revision",
                "variables",
            ];
            wire.retain(|key, _| keep.contains(&key.as_str()));
            wire.insert("resources".into(), serde_json::json!([]));
            wire.insert("subflows".into(), serde_json::json!([]));
            wire.insert("layout".into(), serde_json::json!({"positions": {}}));
            wire.insert("body".into(), serde_json::json!([]));
            bytes = serde_json::to_vec(wire).ok()?;
        }
        let Ok(OpenedWorkflow::Editable(mut copy)) = decode_for_run(&bytes) else {
            return None;
        };
        let (mut slot, node_id) = (form.place.slot.clone(), step.clone());
        if alone {
            (slot.scope, slot.left, slot.right) = (Vec::new(), None, None);
        }
        slot.revision = copy.editor().document().revision();
        let saved = self.picker.as_ref();
        let saved = saved.is_some_and(|picker| picker.saved_table.is_some());
        let command = match table {
            // The step is there: only its settings are other ones.
            None if saved && !alone => {
                let Action::Catalog(node) = action else {
                    return None;
                };
                Command::SetBinding {
                    workflow: copy.editor().document().id().clone(),
                    revision: slot.revision,
                    node_id,
                    binding: lensweft_editor::Binding::Catalog(node),
                }
            }
            Some(variable) => Command::InsertActionWithLocals {
                slot,
                node_id,
                action,
                variables: vec![variable],
            },
            None => Command::InsertAction {
                slot,
                node_id,
                action,
            },
        };
        copy.dispatch(command).ok()?;
        Some(StagedWire {
            revision: copy.editor().document().revision(),
            bytes: copy.to_bytes().ok()?,
        })
    }

    /// "Use this file" beside the settings is a choice of the path that was
    /// typed. Another file chosen there is only for the look at the rows.
    pub(super) fn allow_read_file(&mut self, cx: &mut Context<Self>) {
        let form = self.picker.as_ref().and_then(|p| p.table_form.as_ref());
        let Some((Kind::Read(read), files)) = form.map(|form| (&form.kind, &form.preview.files))
        else {
            return;
        };
        let typed = read.typed_path(cx).zip(files.as_ref());
        let Some((path, _)) = typed.filter(|(path, files)| files.allows(path)) else {
            return;
        };
        self.given_columns.choose_file(path);
        self.look_at_read_file(cx);
    }

    /// Whether Studio does not know yet how the allowed file is written. A look
    /// that could not read it is an end, too: the step can still be added.
    fn still_looks(&mut self, cx: &mut Context<Self>) -> bool {
        let form = self.picker.as_ref().and_then(|p| p.table_form.as_ref());
        let Some((Kind::Read(read), files)) = form.map(|form| (&form.kind, &form.preview.files))
        else {
            return false;
        };
        let Some(path) = read.typed_path(cx) else {
            return false;
        };
        if files.as_ref().is_some_and(|files| files.opens(&path)) {
            return true;
        }
        // The last look can be at another file.
        if read.look.as_ref().is_none_or(|look| look.path != path) {
            self.look_at_read_file(cx);
        }
        self.read_form().is_some_and(|(read, ..)| read.looks(cx))
    }

    pub(super) fn edit_with_read_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        self.name_read_table(window, cx);
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        if self.still_looks(cx) {
            return Err(Problem::form(STILL_LOOKING, locale));
        }
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let stale = || Problem::form(STALE, locale);
        let Config::Read(inputs) = form.kind.config(locale, cx)? else {
            return Err(stale());
        };
        let (tables, declare) = self.table_form_results(form, cx)?;
        let (action, table) = read_action(inputs, &tables, declare).ok_or_else(stale)?;
        let target = picker.target.clone();
        if picker.saved_table.is_some() {
            let (Action::Catalog(node), None) = (action, table) else {
                return Err(stale());
            };
            let draft = self.document.editable_mut().ok_or_else(stale)?;
            let step = draft.binding_target().ok_or_else(stale)?;
            let saved = draft.selected.clone();
            draft
                .set_saved_step(&step, lensweft_editor::Binding::Catalog(node))
                .map_err(|words| Problem::form(words, locale))?;
            if let Some(step) = &saved {
                self.remember_read_file(step, cx);
            }
            self.close_picker(window, cx);
            if let Some(step) = saved {
                self.learn_file_columns(&step, None, cx);
            }
            return Ok(());
        }
        let anchor = self.capture_insert_edit_point(&target, window);
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        match table {
            Some(table) => draft
                .insert_action_with_local(&target, action, table)
                .map_err(|error| match error {
                    DraftEditError::WireTooLarge => Problem::form(TOO_LARGE, locale),
                    DraftEditError::Edit(_) => stale(),
                }),
            None => draft.insert_action(&target, action).map_err(|_| stale()),
        }?;
        let step = draft.selected.clone();
        if let Some(step) = &step {
            self.remember_read_file(step, cx);
        }
        self.close_picker(window, cx);
        if let Some(step) = step {
            self.learn_file_columns(&step, None, cx);
        }
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The blocks of the settings, one for each of `Read::blocks`.
    pub(super) fn read_settings(
        &self,
        form: &TableForm,
        read: &Read,
        parts: Parts<'static>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(0));
        let mut kind = Scalar::FilePath;
        let items = read
            .path_sources
            .iter()
            .map(|source| {
                if read.path.variable.as_ref() == Some(&source.id) {
                    kind = source.ty;
                }
                (source.id.clone(), source.name.clone())
            })
            .collect();
        let field = self.typed_or_chosen(
            form,
            &read.path,
            Named {
                place: Open::File,
                id: "read-path".into(),
                label: say("File", "Tệp").into(),
                button: say("Use a data item", "Dùng mục dữ liệu"),
                gone: say("Data item not found", "Không tìm thấy mục dữ liệu"),
                icon: Icon::Variable,
                type_again: Some(say("Type a path", "Nhập đường dẫn")),
                kind,
                items,
            },
            |form| match &mut form.kind {
                Kind::Read(read) => Some(&mut read.path),
                _ => None,
            },
            parts,
            cx,
        );
        let shown = form
            .preview
            .shown
            .as_ref()
            .filter(|_| matches!(form.preview.state, preview::State::Shown));
        let focus = read.path.input.focus_handle(cx);
        let editing_path = focus.is_focused(window) || read.path.focus.is_focused(window);
        let file_tile = read
            .typed_path(cx)
            .zip(shown)
            .filter(|_| !editing_path)
            .map(|(path, rows)| {
                let focus_edit = focus.clone();
                div()
                    .id("read-file-tile")
                    .debug_selector(|| "read-file-tile".into())
                    .flex_1()
                    .min_w_0()
                    .role(Role::Button)
                    .aria_label(format!("{path} · {}", rows.total))
                    .track_focus(&focus)
                    .tooltip(commands::tip(theme, &path))
                    .on_click(move |_, window, cx| {
                        window.focus(&focus_edit, cx);
                        window.refresh();
                    })
                    .child(crate::ui::form_controls::file_stage::tile(
                        &path,
                        &rows.total,
                        theme,
                    ))
                    .into_any_element()
            });
        let empty = read.path.variable.is_none() && read.path.input.read(cx).value().is_empty();
        let mut recent: Vec<_> = self
            .given_columns
            .chosen_files()
            .iter()
            .filter(|name| {
                std::path::Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
            })
            .collect();
        recent.sort_unstable();
        let recent = empty
            .then_some(recent)
            .filter(|files| !files.is_empty())
            .map(|files| {
                div()
                    .id("read-recent-files")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(parts.caption(say(
                        "Earlier in this workflow",
                        "Tệp đã chọn trong quy trình",
                    )))
                    .children(files.into_iter().take(4).enumerate().map(|(at, path)| {
                        let path = path.to_owned();
                        let filename = path.rsplit(['\\', '/']).next().unwrap_or(&path);
                        let label = crate::ui::form_controls::file_stage::shorten(filename, 30);
                        parts
                            .button(
                                ("read-recent-file", at),
                                Button::Quiet,
                                label,
                                Some(Icon::File),
                            )
                            .self_start()
                            .aria_label(path.clone())
                            .tooltip(commands::tip(theme, &path))
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                if !studio.file_busy
                                    && studio.given_columns.chosen_files().contains(&path)
                                    && studio.table_form_current(window, cx)
                                {
                                    studio.take_read_file(path.clone(), window, cx);
                                }
                            }))
                    }))
            });
        let has_file_tile = file_tile.is_some();
        let browse = parts
            .button(
                "read-browse",
                Button::Quiet,
                if file_tile.is_some() {
                    say("Change", "Đổi")
                } else if empty {
                    say("Choose file", "Chọn tệp")
                } else {
                    say("Browse…", "Duyệt…")
                },
                None,
            )
            .debug_selector(|| "read-browse".into())
            .track_focus(&read.browse)
            .flex_none()
            .on_click(cx.listener(|studio, _, window, cx| studio.browse_read_file(window, cx)));
        let file = div()
            .id("read-file-input")
            .flex()
            .flex_col()
            .gap_1()
            .when(empty, |file| {
                file.drag_over::<gpui::ExternalPaths>(move |style, _, _, _| {
                    style.bg(rgb(theme.selection))
                })
                .on_drop(cx.listener(
                    move |studio, paths: &gpui::ExternalPaths, window, cx| {
                        if studio.file_busy || !studio.table_form_current(window, cx) {
                            return;
                        }
                        let [path] = paths.paths() else {
                            studio.show_read_problem(
                                Msg::Source("Choose one file.", "Chọn một tệp."),
                                cx,
                            );
                            return;
                        };
                        match path.to_str() {
                            Some(path) => studio.take_read_file(path.to_owned(), window, cx),
                            None => studio.show_read_problem(NOT_TEXT, cx),
                        }
                    },
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(file_tile.unwrap_or_else(|| {
                        div().flex_1().min_w_0().child(field).into_any_element()
                    }))
                    .child(browse),
            )
            .children(
                (empty && !Self::compact(window))
                    .then(|| parts.caption(say("Or drop a CSV file", "Hoặc thả tệp CSV"))),
            )
            .children(recent)
            .children(
                shown
                    .and_then(|shown| shown.every.as_ref())
                    .map(|rows| rows.sample(theme, cx)),
            )
            .children(problem.map(|problem| problem_line("read-problem", problem.words, theme)));
        let file = if has_file_tile {
            div()
                .id("read-file")
                .role(Role::Group)
                .aria_label(say("File", "Tệp"))
                .child(file)
        } else {
            parts.field_group("read-file", say("File", "Tệp"), file, None)
        };
        let compact = Self::compact(window);
        let mut options = div().flex().flex_none().gap_2().when_else(
            compact,
            |options| options.flex_wrap(),
            |options| options.flex_col(),
        );
        let found = read.found(cx);
        for (at, option) in OPTIONS.into_iter().enumerate() {
            let label = locale.label(option_label(option));
            let id = match option {
                CsvReadOption::Delimiter => "read-separator",
                CsvReadOption::Encoding => "read-encoding",
            };
            // The first entry of the option is "Default", which the list
            // here does not need.
            let words = |at: usize| SharedString::from(option.choice_label(at + 1, locale));
            let choices = Choices {
                place: Open::Option(at),
                id: id.into(),
                label: label.into(),
                words: words(read.option(at, cx)),
                chosen: Some(read.option(at, cx)),
                items: (0..option.ids().len()).map(words).collect(),
            };
            let pick: Pick = Rc::new(move |form, choice, _, _| {
                if let Kind::Read(read) = &mut form.kind {
                    read.options[at] = choice;
                    read.by_user[at] = true;
                    read.of_file = None;
                }
            });
            let list = self.choice(form, choices, &read.option_focus[at], parts, pick, cx);
            let note = found.filter(|_| !read.by_user[at]);
            let note = note.and_then(|sample| match option {
                CsvReadOption::Delimiter if sample.delimiter.is_none() => Some(say(
                    "The file does not show it clearly. Please check the columns in the rows.",
                    "Tệp không cho biết rõ. Hãy kiểm tra các cột trong phần xem hàng.",
                )),
                CsvReadOption::Delimiter => None,
                CsvReadOption::Encoding => match sample.encoding_reason {
                    EncodingReason::ByteOrderMark | EncodingReason::ValidUtf8 => None,
                    EncodingReason::VietnameseMarks | EncodingReason::WindowsEncoding => Some(say(
                        "Found by looking at the letters. Please check the words in the rows.",
                        "Đoán theo các chữ trong tệp. Hãy kiểm tra chữ trong phần xem hàng.",
                    )),
                },
            });
            // The choice of the user stays for the next file, but not in silence.
            let other = read.seen(at, cx).filter(|_| read.by_user[at]);
            let other = other.filter(|&seen| seen != read.options[at]).map(|seen| {
                let seen = words(seen);
                SharedString::from(match locale {
                    Locale::En => format!("You chose this. The file itself looks like {seen}."),
                    Locale::Vi => format!("Do bạn chọn. Bản thân tệp có vẻ dùng {seen}."),
                })
            });
            let note = note.map(SharedString::from).or(other);
            let note = note.map(|note| {
                parts
                    .caption(note.clone())
                    .id(("read-note", at))
                    .debug_selector(move || format!("read-note-{at}"))
                    .role(Role::Note)
                    .aria_label(note)
                    .whitespace_normal()
            });
            let group = SharedString::from(format!("{id}-group"));
            options = if compact {
                let field = div().flex().flex_col().gap_1().child(list).children(note);
                options.child(
                    parts
                        .field_group(group, label, field, None)
                        .flex_basis(px(122.))
                        .flex_grow(1.)
                        .min_w_0(),
                )
            } else {
                let field = div()
                    .flex()
                    .justify_between()
                    .gap_2()
                    .items_center()
                    .child(parts.caption(label))
                    .child(div().w(px(117.)).child(list));
                options.child(
                    div()
                        .id(group)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(field)
                        .children(note),
                )
            };
        }
        vec![
            file.flex_none().into_any_element(),
            options.into_any_element(),
        ]
    }
}

/// Why the file has no rows, in the words of this form.
pub(super) fn file_words(error: ReadError, locale: Locale) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
    match error {
        ReadError::CsvDelimiter(found) => {
            let found = file_form::csv_delimiter_label(found, locale);
            match locale {
                Locale::En => format!(
                    "With a comma this file has one column. Choose {found} as the separator. If one column is right, choose the comma in the list."
                ),
                Locale::Vi => format!(
                    "Với dấu phẩy, tệp này chỉ có một cột. Hãy chọn {found} làm dấu phân cách. Nếu một cột là đúng, hãy chọn dấu phẩy trong danh sách."
                ),
            }
        }
        ReadError::InvalidEncoding { .. } | ReadError::EncodingMark | ReadError::InvalidUtf8 => {
            say(
                "The text of the file does not fit this encoding. Choose another one.",
                "Chữ trong tệp không khớp với bảng mã này. Hãy chọn bảng mã khác.",
            )
        }
        error => run_results::file_message(error, locale),
    }
}

/// The step, and the table to declare with it when it is a new one.
pub(super) fn read_action(
    inputs: Vec<(String, Input)>,
    tables: &[Id],
    mut declare: Vec<Variable>,
) -> Option<(Action, Option<Variable>)> {
    let [table] = tables else { return None };
    let bindings = lensweft_editor::Bindings {
        inputs: inputs.into_iter().collect(),
        outputs: [("table".to_owned(), table.clone())].into(),
    };
    let action = Action::catalog(ID, 1, bindings).ok()?;
    Some((action, declare.pop()))
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn a_table_is_named_after_its_file() {
        assert_eq!(
            table_name("/a/orders_december.csv").unwrap(),
            "Orders december"
        );
        assert_eq!(table_name("/a/đơn-hàng.csv").unwrap(), "Đơn hàng");
        assert_eq!(table_name("/"), None);
        assert_eq!(table_name("/a/___.csv"), None);
    }
}
