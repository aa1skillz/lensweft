//! Device-local workflow navigation. No scanning or secondary editor:
//! all replacements use the existing document, discard and Save As paths.
use super::{
    BackTab, ChooseSetting, DraftPin, ReplacementAbort, ReplacementRecovery, SaveRequest, Studio,
    Tab, button_base,
    commands::tip,
    onboarding::Example,
    preferences::{self, Access, PendingEdit, RecentEdit, RecentStore, Recents},
    settings::{Settings, TEMPLATE_DETAILS_KEY_CONTEXT, WorkspaceBackTarget, dialog_shell},
    ui_disk,
};
use crate::{
    catalog::{Locale, Msg, Pattern, fold_search},
    input::TextInput,
    model::{Document, Draft},
    style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};
use gpui::{
    Context, ElementId, Entity, FocusHandle, Focusable, FontWeight, KeyBinding, KeyDownEvent,
    Modifiers, NoAction, Subscription, Window, div, prelude::*, px, rgb,
};
use lensweft_editor::{Scalar, Scope, Variable};
use std::{
    cell::RefCell,
    path::{Component, Path, PathBuf},
    rc::Rc,
};

#[cfg(test)]
#[path = "workflow_manager_test.rs"]
mod tests;

pub(super) const RECENT_LIMIT: usize = 12;

#[derive(Clone, Copy)]
enum RecentAction {
    Remove,
    Clear,
    Locate,
    ShowInBrowse,
}

impl RecentAction {
    fn label(self) -> (Msg, &'static str, &'static str) {
        match self {
            Self::Remove => (Msg::Source("Remove", "Gỡ bỏ"), "Delete", "remove"),
            Self::Clear => (
                Msg::Source("Clear recents", "Xóa lịch sử mở"),
                "Control+Shift+Delete",
                "clear",
            ),
            Self::ShowInBrowse => (
                Msg::Source("Show in Browse", "Hiện khi duyệt"),
                "Control+Shift+L",
                "show",
            ),
            Self::Locate => (Msg::Source("Locate file", "Tìm lại tệp"), "Alt+L", "locate"),
        }
    }
}

#[derive(Default)]
pub(super) struct RecentHistory {
    store: Option<RecentStore>,
    pending: std::collections::VecDeque<PendingEdit>,
    loading: bool,
    writing: bool,
    disabled: bool,
    warning: Option<Access>,
    warned: bool,
    opened: std::collections::HashMap<PathBuf, u64>,
    missing: std::collections::HashSet<PathBuf>,
    check: Rc<()>,
}

impl RecentHistory {
    pub(super) fn elapsed_label(locale: Locale, stamp: u64, now: u64) -> String {
        let minutes = now.saturating_sub(stamp) / 60_000_000;
        match minutes {
            0 => locale.label(Msg::Source("Just now", "Vừa xong")).to_owned(),
            1..1440 => format!(
                "{minutes} {}",
                locale.label(Msg::Source("min ago", "phút trước"))
            ),
            1440..2880 => locale.label(Msg::Source("Yesterday", "Hôm qua")).to_owned(),
            2880..43200 => format!(
                "{} {}",
                minutes / 1440,
                locale.label(Msg::Source("days ago", "ngày trước"))
            ),
            _ => lensweft_editor::Date::new(1970, 1, 1)
                .and_then(|epoch| epoch.checked_add_days((stamp / 86_400_000_000) as i64))
                .expect("validated recent timestamp")
                .to_string(),
        }
    }

    fn caption(&self, path: &Path, locale: Locale) -> String {
        let label = |msg| locale.label(msg);
        let opened = label(Msg::Source("Last opened", "Lần mở gần nhất"));
        let time = match self.opened.get(path) {
            None => label(Msg::Source("Saved this session", "Đã lưu trong phiên này")).to_owned(),
            Some(stamp) => format!(
                "{opened} · {}",
                Self::elapsed_label(locale, *stamp, preferences::now())
            ),
        };
        if self.missing.contains(path) {
            format!(
                "{} · {time}",
                label(Msg::Source("File not found", "Không tìm thấy tệp"))
            )
        } else {
            time
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Manager,
    Templates,
    Welcome,
    Resources,
}

impl Page {
    fn title(self) -> Msg {
        match self {
            Self::Manager => Msg::Manager,
            Self::Templates => Msg::NavTemplates,
            Self::Welcome => Msg::Welcome,
            Self::Resources => Msg::Resources,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Intent {
    Open,
    Manager,
    Templates,
    Settings,
    ExecutionSettings,
    Welcome,
    Resources,
    Example(Example),
    About,
    Commands,
    Close,
    Recent(PathBuf),
    Search,
}

pub(super) fn duplicate_recent_folder(path: &Path, recents: &[PathBuf]) -> Option<String> {
    fn folder_components(path: &Path) -> Vec<String> {
        path.parent()
            .into_iter()
            .flat_map(Path::components)
            .filter(|component| !matches!(component, Component::RootDir))
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect()
    }

    let basename = fold_search(&path.file_name()?.to_string_lossy());
    let alternatives = recents
        .iter()
        .map(PathBuf::as_path)
        .filter(|other| {
            *other != path
                && other
                    .file_name()
                    .is_some_and(|name| fold_search(&name.to_string_lossy()) == basename)
        })
        .map(folder_components)
        .collect::<Vec<_>>();
    if alternatives.is_empty() {
        return None;
    }

    // Put the differing ancestor before the shared folder tail: a compact
    // row can trim its right edge without hiding the crucial distinction.
    // Full unmodified paths remain in the row tooltip and accessible name.
    let folders = folder_components(path);
    let suffix = (0..folders.len())
        .rev()
        .map(|start| &folders[start..])
        .find(|tail| alternatives.iter().all(|other| !other.ends_with(tail)));
    suffix
        .map(|tail| tail.join(" / "))
        .or_else(|| path.parent().map(|parent| parent.display().to_string()))
}

fn template_declaration_line(variable: &Variable, locale: super::Locale) -> String {
    let role = locale.label(match variable.scope {
        Scope::Input => Msg::Source("Input", "Đầu vào"),
        Scope::Local => Msg::Source("Local", "Mục dữ liệu cục bộ"),
        Scope::Output => Msg::Source("Output", "Đầu ra"),
    });
    let family = if variable.ty == Scalar::Json {
        "JSON".to_owned()
    } else {
        format!("{:?}", variable.ty)
    };
    format!(
        "{role}: {} ({}) · {family}",
        variable.name,
        variable.id.as_str()
    )
}

struct FindIdentity {
    authored_name: Option<String>,
    id: String,
}

impl FindIdentity {
    fn matches(&self, needle: &str) -> bool {
        fold_search(&self.id).contains(needle)
            || self
                .authored_name
                .as_ref()
                .is_some_and(|name| fold_search(name).contains(needle))
    }
}

pub(super) struct Item {
    label: String,
    detail: String,
    pub(super) intent: Intent,
    find_identity: Option<FindIdentity>,
    // The first row owns the page lifetime. No global queries or persisted paths.
    manager: Option<Box<ManagerView>>,
}

impl Item {
    pub(super) fn new(label: impl Into<String>, detail: impl Into<String>, intent: Intent) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            intent,
            find_identity: None,
            manager: None,
        }
    }
}

const TEMPLATE_DECLARATION_LIMIT: usize = 8;
const TEMPLATE_DETAILS: Msg = Msg::Source("Starter details", "Chi tiết quy trình mẫu");
const TEMPLATE_DETAILS_SHORT: Msg = Msg::Source("Details", "Chi tiết");
const TEMPLATE_DECLARED_INTERFACE: Msg = Msg::Source("Inputs and results", "Đầu vào và kết quả");
const RECENT_FOLDER: Msg = Msg::Source("Folder", "Thư mục");
const AUTHORED_WORKFLOW_NAME: Msg = Msg::Source("Workflow name", "Tên quy trình");
const WORKFLOW_ID: Msg = Msg::Source("Workflow ID", "Mã quy trình");
const FIND: Msg = Msg::Source("Find workflows", "Tìm quy trình");
const MANAGER_BROWSE_ALL: Msg = Msg::Source("Browse workflows", "Duyệt quy trình");
const MANAGER_BROWSE_SHORT: Msg = Msg::Source("Browse", "Duyệt");
const MANAGER_RESUME_FIND: Msg = Msg::Source("Resume Find", "Tiếp tục tìm");
const MANAGER_LOCATE_RECENT: Msg = Msg::Source(
    "Ctrl+Shift+L: locate in Browse",
    "Ctrl+Shift+L: định vị trong danh sách duyệt",
);
const MANAGER_RETURN_DESIGNER: Msg = Msg::Source("Return to Designer", "Về trình thiết kế");
const MANAGER_DESIGNER_SHORT: Msg = Msg::Source("Designer", "Thiết kế");
const NO_MATCH: Msg = Msg::Source("No matching workflows", "Không tìm thấy quy trình");
const FIND_OPEN: Msg = Msg::Source("Open another file", "Mở tệp khác");
const FAILED_RECENT: Msg = Msg::Source(
    "Could not open this recent workflow.",
    "Không thể mở quy trình gần đây này.",
);

struct ManagerView {
    history_warning: Option<Access>,
    session: Rc<()>,
    draft: Option<DraftPin>,
    current: Option<PathBuf>,
    recent: Vec<PathBuf>,
    search: Option<Search>,
    parked_find: Option<ParkedFind>,
    failed_recent: Option<PathBuf>,
    explicit_open_error: Option<usize>,
    find_open: Option<FocusHandle>,
    save_as_occupied: bool,
    find_save: Option<FocusHandle>,
    find_save_error: Option<gpui::SharedString>,
    find_save_as_uncertain: bool,
}

// View-local metadata only. Old row controls and authorizations do not survive.
struct ParkedFind {
    search: Search,
    target: Option<Intent>,
    locale: Locale,
    dark: bool,
}

#[derive(Clone, Copy)]
enum FindSwitch {
    Browse,
    Resume,
}

enum RecentReturn {
    Retained,
    LoadRefused,
    SaveAsOccupied,
}

enum BrowseOpenReturn {
    Editable { dirty: bool, load_refused: bool },
    ReadOnly { refused: bool },
}

struct Search {
    input: Entity<TextInput>,
    query: String,
    _changed: Subscription,
}

// Installed once per app, scoped only to the search text field. Otherwise
// the parent Appearance binding would treat a space as an activation.
struct SearchBindings;
impl gpui::Global for SearchBindings {}

fn manager_location_query(folded_query: &str) -> Option<String> {
    let path = folded_query
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(folded_query);
    // Only path-shaped queries get this extra display projection. Never
    // turn a name, ID, or untrusted query string into a path to open.
    path.contains(['/', '\\']).then(|| path.replace('\\', "/"))
}

fn manager_location_matches(path: &Path, location_query: &str) -> bool {
    fold_search(&path.to_string_lossy())
        .replace('\\', "/")
        .contains(location_query)
}

impl ManagerView {
    fn current(&self, studio: &Studio) -> bool {
        Rc::ptr_eq(&self.session, &studio.document_session)
            && self.current.as_deref() == studio.document.path()
            && self.recent == studio.recent_workflows
            && match &self.draft {
                Some(pin) => pin.matches(studio),
                None => studio.document.editable().is_none(),
            }
    }
}

impl Search {
    fn committed(&self, cx: &gpui::App) -> bool {
        let input = self.input.read(cx);
        !input.is_composing() && input.value() == self.query
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FindSave {
    InPlace,
    ChoosePath,
}

impl FindSave {
    fn for_path(existing: bool) -> Self {
        if existing {
            Self::InPlace
        } else {
            Self::ChoosePath
        }
    }
}

fn manager_find_can_save(nonempty: bool, active_match: bool, dirty: bool) -> bool {
    nonempty && active_match && dirty
}

// A draft pin alone cannot authorize a chooser reply after the initiating
// Find was closed or re-filtered. Bind the exact paint and caller as well.
pub(super) struct FindSaveAsOrigin {
    pin: DraftPin,
    painted: FocusHandle,
    caller: FocusHandle,
}

impl FindSaveAsOrigin {
    fn live_view<'a>(
        &self,
        studio: &'a Studio,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<&'a ManagerView> {
        if !self.pin.matches(studio)
            || studio.workspace_obscured()
            || studio.file_busy
            || studio.open_file_request.is_some()
            || studio.palette.is_some()
            || studio.menu.is_some()
            || studio.picker.is_some()
            || studio.property.is_some()
            || studio.typed_json_edit.is_some()
            || studio.library_search.is_composing(cx)
            || !self.painted.is_rendered(window)
            || !self.caller.is_rendered(window)
            || !self.caller.is_focused(window)
        {
            return None;
        }
        let state = studio.settings.as_ref()?;
        let row = state
            .rows
            .iter()
            .position(|row| row.intent == Intent::Close)?;
        if state.controls.first() != Some(&self.caller)
            && state.controls.get(row) != Some(&self.caller)
        {
            return None;
        }
        let view = state.manager_view()?;
        let search = view.search.as_ref()?;
        (view.current.is_none()
            && view.find_save.as_ref() == Some(&self.painted)
            && search.committed(cx)
            && !fold_search(search.query.trim()).is_empty())
        .then_some(view)
    }

    pub(super) fn may_publish(&self, studio: &Studio, window: &Window, cx: &gpui::App) -> bool {
        self.live_view(studio, window, cx)
            .is_some_and(|view| view.current(studio))
            && studio.document.path().is_none()
            && studio.document.editable().is_some_and(Draft::is_dirty)
    }

    fn view_mut<'a>(&self, studio: &'a mut Studio) -> Option<&'a mut ManagerView> {
        studio
            .settings
            .as_mut()?
            .rows
            .first_mut()?
            .manager
            .as_deref_mut()
            .filter(|view| view.find_save.as_ref() == Some(&self.painted))
    }

    pub(super) fn report_uncertain(
        &self,
        studio: &mut Studio,
        window: &Window,
        cx: &mut Context<Studio>,
    ) {
        if studio.document.path().is_none() || self.live_view(studio, window, cx).is_none() {
            return;
        }
        let message = studio.status_text();
        if let Some(view) = self.view_mut(studio) {
            view.find_save = None;
            view.find_save_as_uncertain = true;
            view.find_save_error = Some(message);
        }
    }
}

impl Settings {
    fn manager_view(&self) -> Option<&ManagerView> {
        self.rows.first()?.manager.as_deref()
    }

    fn manager_view_mut(&mut self) -> Option<&mut ManagerView> {
        self.rows.first_mut()?.manager.as_deref_mut()
    }

    fn editable_manager_browse_open_current(
        &self,
        studio: &Studio,
        index: usize,
        dirty: bool,
    ) -> bool {
        self.rows
            .get(index)
            .is_some_and(|row| row.intent == Intent::Open)
            && self
                .manager_view()
                .is_some_and(|view| view.search.is_none() && view.current(studio))
            && studio
                .document
                .editable()
                .is_some_and(|draft| draft.is_dirty() == dirty)
    }

    fn read_only_manager_browse_open_current(&self, studio: &Studio, index: usize) -> bool {
        studio.document.editable().is_none()
            && self
                .rows
                .get(index)
                .is_some_and(|row| row.intent == Intent::Open)
            && self
                .manager_view()
                .is_some_and(|view| view.search.is_none() && view.current(studio))
    }

    fn manager_find_switch_origin(
        &self,
        studio: &Studio,
        mode: FindSwitch,
        cx: &gpui::App,
    ) -> Option<&FocusHandle> {
        let view = self.manager_view().filter(|view| view.current(studio))?;
        match mode {
            FindSwitch::Browse => {
                let search = view.search.as_ref()?;
                // Completion/refusal evidence belongs to the current writer or
                // recovery route; this navigation must not clear that evidence.
                if !search.committed(cx)
                    || view.find_save_error.is_some()
                    || view.find_save_as_uncertain
                    || view.save_as_occupied
                    || view.failed_recent.is_some()
                {
                    return None;
                }
            }
            FindSwitch::Resume => {
                let parked = view.parked_find.as_ref()?;
                if view.search.is_some()
                    || parked.locale != studio.locale
                    || parked.dark != studio.dark
                    || parked.search.query.trim().is_empty()
                    || !parked.search.committed(cx)
                {
                    return None;
                }
            }
        }
        // Existing Close is painted in both modes and receives a new handle
        // on every change of projection, unlike the preserved Search input.
        self.controls.last()
    }

    fn manager_designer_origin(&self, studio: &Studio, cx: &gpui::App) -> Option<&FocusHandle> {
        let view = self.manager_view().filter(|view| view.current(studio))?;
        studio.document.editable()?;
        if !self.rows.iter().any(|row| row.intent == Intent::Close)
            || view
                .search
                .as_ref()
                .is_some_and(|search| !search.committed(cx))
        {
            return None;
        }
        // The Manager's current Close handle is a visit paint token, not
        // the final destination and not the ordinary active-row command.
        self.controls.last()
    }

    fn manager_browse_save_origin(&self, studio: &Studio) -> Option<&FocusHandle> {
        let view = self.manager_view().filter(|view| view.current(studio))?;
        if !self.is_manager_workspace()
            || view.search.is_some()
            || view.failed_recent.is_some()
            || view.explicit_open_error.is_some()
            || !self
                .rows
                .first()
                .is_some_and(|row| row.intent == Intent::Close)
            || studio.document.path().is_none()
            || studio
                .document
                .editable()
                .is_none_or(|draft| !draft.is_dirty())
        {
            return None;
        }
        // The freshly painted Close control identifies this exact Browse
        // visit; it is not repurposed as the Save action or focus target.
        self.controls.last()
    }

    fn manager_find_save_origin<'a>(
        &'a self,
        studio: &Studio,
        cx: &gpui::App,
    ) -> Option<(&'a FocusHandle, usize)> {
        self.manager_find_save_route(studio, FindSave::InPlace, cx)
    }

    fn manager_find_save_route<'a>(
        &'a self,
        studio: &Studio,
        mode: FindSave,
        cx: &gpui::App,
    ) -> Option<(&'a FocusHandle, usize)> {
        let view = self.manager_view().filter(|view| view.current(studio))?;
        let search = view.search.as_ref()?;
        let row = self
            .rows
            .iter()
            .position(|row| row.intent == Intent::Close)?;
        if !search.committed(cx)
            || mode != FindSave::for_path(view.current.is_some())
            || !manager_find_can_save(
                !fold_search(search.query.trim()).is_empty(),
                true,
                studio.document.editable().is_some_and(Draft::is_dirty),
            )
        {
            return None;
        }
        Some((view.find_save.as_ref()?, row))
    }

    fn manager_find_open_origin<'a>(
        &'a self,
        studio: &Studio,
        cx: &gpui::App,
    ) -> Option<(&'a FocusHandle, Option<&'a Path>)> {
        let view = self.manager_view().filter(|view| view.current(studio))?;
        let query = view.search.as_ref()?;
        if !query.committed(cx) || fold_search(query.query.trim()).is_empty() {
            return None;
        }
        let failed = view.failed_recent.as_deref().filter(|failed| {
            self.rows
                .iter()
                .any(|row| matches!(&row.intent, Intent::Recent(path) if path.as_path() == *failed))
        });
        // An unmatched query is metadata, never an Open target. Offer the
        // native chooser only through an explicit current Find control.
        if failed.is_none() && self.rows.len() != 1 {
            return None;
        }
        Some((view.find_open.as_ref()?, failed))
    }
}

// Select an adjacent measured row without assuming a fixed row height or
// treating utility controls between document rows as valid destinations.
fn workspace_page_row(
    scroll: &gpui::ScrollHandle,
    current: usize,
    rows: impl Iterator<Item = usize>,
    forward: bool,
) -> Option<usize> {
    let aperture = scroll.bounds().size.height;
    let anchor = scroll.bounds_for_item(current)?;
    if aperture <= px(0.) {
        return None;
    }
    let mut page = current;
    for next in rows {
        let Some(bounds) = scroll.bounds_for_item(next) else {
            break;
        };
        let travel = if forward {
            bounds.top() - anchor.top()
        } else {
            anchor.top() - bounds.top()
        };
        if travel <= px(0.) || (page != current && travel > aperture) {
            break;
        }
        // One row is still reachable if the next eligible document lies
        // outside an unusually short viewport.
        page = next;
        if travel >= aperture {
            break;
        }
    }
    Some(page)
}

impl Studio {
    // Mirror the full-screen views which precede Settings in Studio::render.
    // During a handoff an obsolete handle can still belong to the last frame.
    fn workspace_obscured(&self) -> bool {
        self.binding_lens.is_some()
            || self.variables.is_some()
            || self.live_presentation.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
    }

    pub(super) fn open_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace_obscured() {
            self.open_workspace(Page::Manager, window, cx);
        }
    }

    pub(super) fn open_templates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_workspace(Page::Templates, window, cx);
    }

    pub(super) fn remember_workflow(&mut self, cx: &mut Context<Self>) {
        self.keep_marks(cx);
        // Preserve the opening time across ordinary in-place saves.
        if self.document.path() != self.recent_workflows.first().map(PathBuf::as_path) {
            self.remember_opened(None, cx);
        }
    }

    pub(super) fn remember_opened(
        &mut self,
        relocated_from: Option<&Path>,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(PathBuf::from) else {
            return;
        };
        self.change_recents(
            RecentEdit::Visit(&path, preferences::now(), relocated_from),
            cx,
        );
    }

    #[cfg(test)]
    pub(super) fn attach_recents(&mut self, store: RecentStore) {
        self.recent_history.warning = (store.access != Access::Writable).then_some(store.access);
        self.install_recents(store.entries.clone());
        self.recent_history.store = Some(store);
    }

    fn install_recents(&mut self, entries: Recents) {
        self.recent_workflows = entries.iter().map(|(path, _)| path.clone()).collect();
        self.recent_history.opened = entries.into_iter().collect();
        self.recent_history
            .missing
            .retain(|path| self.recent_workflows.contains(path));
    }

    pub(super) fn begin_recent_history_load(&mut self) {
        self.recent_history.loading = true;
    }

    pub(super) fn finish_recent_history_load(
        &mut self,
        store: Option<RecentStore>,
        cx: &mut Context<Self>,
    ) {
        self.recent_history.loading = false;
        if self.recent_history.disabled {
            return;
        }
        if let Some(store) = store {
            self.recent_history.warning =
                (store.access != Access::Writable).then_some(store.access);
            let mut entries = store.entries.clone();
            for edit in &self.recent_history.pending {
                edit.borrow().apply(&mut entries);
            }
            self.install_recents(entries);
            self.recent_history.store = Some(store);
            self.write_recent_history(cx);
        } else {
            self.recent_history.warning = Some(Access::Unavailable);
            self.recent_history.pending.clear();
        }
    }

    pub(super) fn change_recents(&mut self, edit: RecentEdit<'_>, cx: &mut Context<Self>) {
        let mut entries = self
            .recent_workflows
            .iter()
            .map(|p| {
                (
                    p.clone(),
                    self.recent_history
                        .opened
                        .get(p)
                        .copied()
                        .unwrap_or_default(),
                )
            })
            .collect();
        edit.apply(&mut entries);
        self.install_recents(entries);

        let history = &mut self.recent_history;
        if history.loading || history.writing || history.store.is_some() {
            // A stuck writer cannot grow the queue indefinitely. Retain the
            // session list and stop publication if a complete replay is lost.
            if history.pending.len() == 32 {
                history.pending.clear();
                history.store = None;
                history.warning = Some(Access::Unavailable);
                history.disabled = true;
            }
            if !history.disabled {
                history.pending.push_back(edit.into());
                self.write_recent_history(cx);
            }
        }
    }

    fn write_recent_history(&mut self, cx: &mut Context<Self>) {
        let history = &mut self.recent_history;
        if history.disabled || history.store.is_none() || history.pending.is_empty() {
            return;
        }
        let mut store = history.store.take().unwrap();
        let edit = history.pending.pop_front().unwrap();
        history.writing = true;
        #[cfg(test)]
        let task = cx.background_spawn(async move {
            let result = store.edit(&edit.borrow());
            Some((store, edit, result))
        });
        #[cfg(not(test))]
        let task = {
            let (send, receive) = futures_channel::oneshot::channel();
            let _ = std::thread::Builder::new()
                .name("studio-recent-write".into())
                .spawn(move || {
                    let result = store.edit(&edit.borrow());
                    let _ = send.send((store, edit, result));
                });
            async move { receive.await.ok() }
        };
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, c| {
                let history = &mut s.recent_history;
                history.writing = false;
                if history.disabled {
                    return;
                }
                let Some((store, edit, result)) = result else {
                    history.warning = Some(Access::Unavailable);
                    history.pending.clear();
                    return;
                };
                if let Err(reason) = result {
                    history.warning = Some(reason);
                    if matches!(edit, PendingEdit::Forget(_)) {
                        history.warned = false;
                        if let Some(view) = s.settings.as_mut().and_then(Settings::manager_view_mut)
                        {
                            view.history_warning = Some(reason);
                            history.warned = true;
                            history.warning = None;
                        }
                    }
                }
                let mut entries = store.entries.clone();
                for edit in &history.pending {
                    edit.borrow().apply(&mut entries);
                }
                history.store = Some(store);
                s.install_recents(entries);
                s.write_recent_history(c);
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn refresh_loaded_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.settings.as_mut().and_then(Settings::manager_view_mut) else {
            return;
        };
        if view.recent != self.recent_workflows {
            if view.search.is_none() {
                self.restore_manager_browse(window, cx);
                return;
            }
            view.recent = self.recent_workflows.clone();
            self.filter_workflows(None, cx);
        }
        self.check_recents(window, cx);
    }

    pub(super) fn check_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.settings.as_mut().and_then(Settings::manager_view_mut) else {
            return;
        };
        if !self.recent_history.warned
            && let Some(reason) = self.recent_history.warning.take()
        {
            view.history_warning = Some(reason);
            self.recent_history.warned = true;
        }
        self.recent_history.check = Rc::new(());
        self.recent_history.missing.clear();
        let check = self.recent_history.check.clone();
        for path in self
            .recent_workflows
            .iter()
            .filter(|p| Some(p.as_path()) != self.document.path())
        {
            let path = path.clone();
            let check = check.clone();
            let probe = self.read_recent(cx, path.clone(), |path| {
                matches!(path.try_exists(), Ok(false))
            });
            cx.spawn_in(window, async move |this, cx| {
                if probe.await.flatten() != Some(true) {
                    return;
                }
                this.update_in(cx, |s, _, c| {
                    if Rc::ptr_eq(&check, &s.recent_history.check)
                        && s.settings
                            .as_ref()
                            .and_then(Settings::manager_view)
                            .is_some_and(|v| v.current(s))
                    {
                        s.recent_history.missing.insert(path);
                        c.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    pub(super) fn workspace_items(&self, page: Page) -> Vec<Item> {
        let label = |msg| self.locale.label(msg);
        match page {
            Page::Welcome | Page::Resources => {
                let mut items = self.onboarding_items(page);
                // Home lists the workflows itself, and commands need one that
                // is in front.
                items.retain(|item| {
                    self.home.is_none()
                        || !matches!(item.intent, Intent::Manager | Intent::Commands)
                });
                items
            }
            Page::Templates => {
                let mut rows = std::iter::once(Example::Blank)
                    .chain(Example::ALL.iter().copied())
                    .map(|example| {
                        Item::new(
                            example.title(self.locale),
                            example.description(self.locale),
                            Intent::Example(example),
                        )
                    })
                    .collect::<Vec<_>>();
                rows.push(Item::new(
                    label(Msg::Manager),
                    label(Msg::ManagerReturn),
                    Intent::Manager,
                ));
                rows.push(Item::new(
                    label(Msg::Resources),
                    label(Msg::StartHelpHint),
                    Intent::Resources,
                ));
                rows
            }
            Page::Manager => {
                let status = match self.document.editable() {
                    None => Msg::ReadOnly,
                    Some(draft) if draft.is_dirty() => Msg::UnsavedChanges,
                    Some(draft) if draft.path().is_none() => Msg::UnsavedSample,
                    Some(_) => Msg::NoChanges,
                };
                let mut rows = vec![
                    Item::new(
                        self.document.title(),
                        format!("{} · {}", label(Msg::ManagerActive), label(status)),
                        Intent::Close,
                    ),
                    Item::new(
                        label(Msg::OpenWorkflow),
                        label(Msg::ManagerBrowse),
                        Intent::Open,
                    ),
                ];
                for path in &self.recent_workflows {
                    if self.document.path() == Some(path.as_path()) {
                        continue;
                    }
                    if let Some(name) = path.file_name() {
                        rows.push(Item::new(
                            name.to_string_lossy(),
                            format!("{} · {}", label(Msg::ManagerRecent), path.display()),
                            Intent::Recent(path.clone()),
                        ));
                    }
                }
                rows[0].manager = Some(Box::new(ManagerView {
                    history_warning: None,
                    session: self.document_session.clone(),
                    draft: DraftPin::current(self),
                    current: self.document.path().map(PathBuf::from),
                    recent: self.recent_workflows.clone(),
                    search: None,
                    parked_find: None,
                    failed_recent: None,
                    explicit_open_error: None,
                    find_open: None,
                    save_as_occupied: false,
                    find_save: None,
                    find_save_error: None,
                    find_save_as_uncertain: false,
                }));
                rows.extend([
                    Item::new(
                        label(Msg::NavTemplates),
                        label(Msg::ManagerNew),
                        Intent::Templates,
                    ),
                    Item::new(
                        label(Msg::NavSettings),
                        label(Msg::Appearance),
                        Intent::Settings,
                    ),
                    Item::new(label(Msg::Welcome), label(Msg::ManagerNew), Intent::Welcome),
                    Item::new(
                        label(Msg::Resources),
                        label(Msg::SearchCommands),
                        Intent::Resources,
                    ),
                    Item::new(label(Msg::About), label(Msg::AboutTitle), Intent::About),
                    // The header action participates in the existing focus ring
                    // without shifting any of the established Manager rows.
                    Item::new(
                        label(Msg::StartBlank),
                        label(Msg::StartBlankHint),
                        Intent::Example(Example::Blank),
                    ),
                ]);
                rows
            }
        }
    }

    pub(super) fn activate_workspace(
        &mut self,
        intent: Intent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c) {
            return;
        }
        match intent {
            Intent::Open => self.open_file(w, c),
            Intent::Manager => self.open_manager(w, c),
            Intent::Templates => self.open_templates(w, c),
            Intent::Welcome => self.open_welcome(w, c),
            Intent::Resources => self.open_resources(w, c),
            Intent::Settings => {
                let restore = w.focused(c).unwrap_or_else(|| self.focus.clone());
                self.open_settings_for(restore, w, c);
            }
            Intent::ExecutionSettings => {
                let restore = w.focused(c).unwrap_or_else(|| self.focus.clone());
                self.open_execution_settings(restore, w, c);
            }
            Intent::Example(example) => self.start_example(example, w, c),
            Intent::About => self.open_about(w, c),
            Intent::Commands => self.open_palette(None, w, c),
            Intent::Recent(path) => self.request_open(path, w, c),
            Intent::Close | Intent::Search => {}
        }
    }

    pub(super) fn before_replacing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        replace: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.before_replacing_with_cancel(window, cx, replace, |_, _, _| {});
    }

    fn before_replacing_with_cancel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        replace: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cancel: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.before_replacing_with_recovery(
            window,
            cx,
            replace,
            ReplacementRecovery::PromptOnly(Box::new(cancel)),
        );
    }

    pub(super) fn before_replacing_with_recovery(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        replace: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        recovery: ReplacementRecovery,
    ) {
        self.abandon_open();
        if self.document.editable().is_some_and(Draft::is_dirty) {
            self.confirm_discard_with_recovery(
                self.locale.label(Msg::Source(
                    "Open another workflow? This draft has unsaved changes.",
                    "Mở quy trình khác? Bản nháp này có thay đổi chưa lưu.",
                )),
                true,
                window,
                cx,
                replace,
                recovery,
            );
        } else {
            replace(self, window, cx);
        }
    }

    pub(super) fn request_open(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.before_replacing(window, cx, move |this, w, c| this.load_file(path, w, c));
    }

    // Hold the exact visit during the chooser. Welcome and Manager
    // can restore it after a refused load or cancellation, not replacement.
    pub(super) fn request_open_from_workspace(
        &mut self,
        from: Page,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &self.settings else {
            return false;
        };
        let browse_dirty = if from == Page::Manager {
            self.document.editable().map(Draft::is_dirty)
        } else {
            None
        };
        if self.workspace_obscured()
            || browse_dirty.is_some_and(|dirty| {
                !state.editable_manager_browse_open_current(self, index, dirty)
            })
            || self.file_busy
            || self.open_file_request.is_some()
            || state
                .rows
                .get(index)
                .is_none_or(|row| row.intent != Intent::Open)
            || state
                .controls
                .get(index)
                .is_none_or(|row| !row.is_rendered(window))
        {
            return true;
        }

        let held = self.settings.take().expect("exact workspace visit");
        if self.blocked(cx) {
            self.settings = Some(held);
            return true;
        }
        let caller = held.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        self.choose_workflow_file(window, cx, move |studio, result, w, c| {
            if from == Page::Manager && browse_dirty.is_none() {
                if studio.blocked(c)
                    || studio.workspace_obscured()
                    || !caller.is_rendered(w)
                    || !caller.is_focused(w)
                    || !held.read_only_manager_browse_open_current(studio, index)
                {
                    return;
                }
                let refused = match result {
                    Ok(Some(path)) => {
                        studio.load_recent_or_file(
                            path,
                            None,
                            w,
                            c,
                            move |studio, outcome, w, c| {
                                if outcome != ui_disk::Outcome::Opened {
                                    studio.restore_workspace_open(
                                        held,
                                        index,
                                        &caller,
                                        Some(BrowseOpenReturn::ReadOnly {
                                            refused: outcome == ui_disk::Outcome::Failed,
                                        }),
                                        w,
                                        c,
                                    );
                                }
                            },
                        );
                        return;
                    }
                    Ok(None) => {
                        studio.set_notice(Msg::OpenCancelled, false);
                        false
                    }
                    Err(error) => {
                        studio.set_status(
                            studio.locale.format(Pattern::OpenDialogFailed { error }),
                            true,
                        );
                        true
                    }
                };
                studio.restore_workspace_open(
                    held,
                    index,
                    &caller,
                    Some(BrowseOpenReturn::ReadOnly { refused }),
                    w,
                    c,
                );
                return;
            }
            let browse = move |load_refused| {
                browse_dirty.map(|dirty| BrowseOpenReturn::Editable {
                    dirty,
                    load_refused,
                })
            };
            if browse_dirty.is_some_and(|dirty| {
                studio.blocked(c)
                    || studio.workspace_obscured()
                    || !caller.is_rendered(w)
                    || !caller.is_focused(w)
                    || !held.editable_manager_browse_open_current(studio, index, dirty)
            }) {
                return;
            }
            match result {
                Ok(Some(path)) if from != Page::Welcome && browse_dirty.is_none() => {
                    studio.request_open(path, w, c);
                }
                Ok(Some(path)) => {
                    let visit = Rc::new(RefCell::new(Some(held)));
                    let failed_visit = visit.clone();
                    let failed_caller = caller.clone();
                    studio.before_replacing_with_cancel(
                        w,
                        c,
                        move |studio, w, c| {
                            let Some(held) = failed_visit.borrow_mut().take() else {
                                return;
                            };
                            studio.load_recent_or_file(
                                path,
                                None,
                                w,
                                c,
                                move |studio, outcome, w, c| {
                                    if outcome != ui_disk::Outcome::Opened {
                                        studio.restore_workspace_open(
                                            held,
                                            index,
                                            &failed_caller,
                                            browse(outcome == ui_disk::Outcome::Failed),
                                            w,
                                            c,
                                        );
                                    }
                                },
                            );
                        },
                        move |studio, w, c| {
                            if let Some(held) = visit.borrow_mut().take() {
                                studio.restore_workspace_open(
                                    held,
                                    index,
                                    &caller,
                                    browse(false),
                                    w,
                                    c,
                                );
                            }
                        },
                    );
                }
                Ok(None) => {
                    studio.set_notice(Msg::OpenCancelled, false);
                    studio.restore_workspace_open(held, index, &caller, browse(false), w, c);
                }
                Err(error) => {
                    studio.set_status(
                        studio.locale.format(Pattern::OpenDialogFailed { error }),
                        true,
                    );
                    if browse_dirty.is_some() {
                        studio.restore_workspace_open(held, index, &caller, browse(false), w, c);
                    }
                }
            }
        });
        true
    }

    fn restore_workspace_open(
        &mut self,
        mut held: Settings,
        index: usize,
        caller: &FocusHandle,
        browse: Option<BrowseOpenReturn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.workspace_obscured()
            || !caller.is_focused(window)
            || !caller.is_rendered(window)
        {
            return;
        }

        if let Some(browse) = browse {
            let refused = match browse {
                BrowseOpenReturn::Editable {
                    dirty,
                    load_refused,
                } => {
                    if !held.editable_manager_browse_open_current(self, index, dirty) {
                        return;
                    }
                    load_refused
                }
                BrowseOpenReturn::ReadOnly { refused } => {
                    if !held.read_only_manager_browse_open_current(self, index) {
                        return;
                    }
                    refused
                }
            };
            let Some(view) = held.manager_view_mut() else {
                return;
            };
            view.explicit_open_error = refused.then_some(index);
        }

        // Both continuations are fenced to the original draft. The restored
        // visit uses fresh controls so previous painted rows cannot activate.
        held.controls = (0..held.controls.len())
            .map(|_| cx.focus_handle())
            .collect();
        held.scroll = gpui::ScrollHandle::new();
        window.focus(&held.controls[index], cx);
        held.reveal_setting_row(window);
        self.settings = Some(held);
    }

    pub(super) fn request_open_manager_recent(
        &mut self,
        index: usize,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &self.settings else {
            return false;
        };
        let Some(view) = state.manager_view() else {
            // Do not fall through to generic Open for a retired Manager row.
            return true;
        };
        if self.workspace_obscured()
            || self.file_busy
            || !view.current(self)
            || view
                .search
                .as_ref()
                .is_some_and(|search| !search.committed(cx))
            || !matches!(
                state.rows.get(index).map(|row| &row.intent),
                Some(Intent::Recent(current)) if current.as_path() == path
            )
            || state
                .controls
                .get(index)
                .is_none_or(|control| !control.is_rendered(window))
        {
            return true;
        }

        let Some(held) = self.settings.take() else {
            return true;
        };
        // Settings is the allowed incumbent; other modals still own their input.
        if self.blocked(cx) {
            self.settings = Some(held);
            return true;
        }
        let caller = held.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        let visit = Rc::new(RefCell::new(Some(held)));
        let failure_visit = visit.clone();
        let failure_caller = caller.clone();
        let path = path.to_owned();
        let cancel_path = path.clone();
        self.before_replacing_with_cancel(
            window,
            cx,
            move |this, w, c| {
                let Some(held) = failure_visit.borrow_mut().take() else {
                    return;
                };
                this.load_recent_or_file(path.clone(), None, w, c, move |this, outcome, w, c| {
                    if outcome != ui_disk::Outcome::Opened {
                        let reason = if outcome == ui_disk::Outcome::Failed {
                            RecentReturn::LoadRefused
                        } else {
                            RecentReturn::Retained
                        };
                        this.restore_manager_open_visit(
                            held,
                            &failure_caller,
                            Some(&path),
                            reason,
                            w,
                            c,
                        );
                    }
                });
            },
            move |this, w, c| {
                let Some(held) = visit.borrow_mut().take() else {
                    return;
                };
                this.restore_manager_open_visit(
                    held,
                    &caller,
                    Some(&cancel_path),
                    RecentReturn::Retained,
                    w,
                    c,
                );
            },
        );
        cx.notify();
        true
    }

    fn restore_manager_open_visit(
        &mut self,
        mut held: Settings,
        caller: &FocusHandle,
        path: Option<&Path>,
        outcome: RecentReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.workspace_obscured()
            || !caller.is_rendered(window)
            || !caller.is_focused(window)
        {
            return;
        }
        let index = match path {
            Some(path) => {
                let Some(index) = held.rows.iter().position(
                    |row| matches!(&row.intent, Intent::Recent(current) if current.as_path() == path),
                ) else {
                    return;
                };
                index
            }
            None if held.rows.len() == 1 && held.rows[0].intent == Intent::Search => 0,
            None => return,
        };
        let no_match = held.rows.len() == 1;
        let Some(view) = held.rows.first_mut().and_then(|row| row.manager.as_mut()) else {
            return;
        };
        if !view.current(self)
            || view
                .search
                .as_ref()
                .is_some_and(|search| !search.committed(cx))
        {
            return;
        }
        if matches!(outcome, RecentReturn::LoadRefused) {
            view.failed_recent = path.map(Path::to_owned);
        }
        view.save_as_occupied = matches!(outcome, RecentReturn::SaveAsOccupied);
        view.find_open = ((view.failed_recent.is_some() || no_match)
            && view
                .search
                .as_ref()
                .is_some_and(|query| !fold_search(query.query.trim()).is_empty()))
        .then(|| cx.focus_handle());
        // Other visit actions also must not keep a prior painted button.
        view.find_save = view.find_save.take().map(|_| cx.focus_handle());
        // Keep only the search entity's focus identity. Every old selectable row
        // (and footer action) has retired, including its click in a prior paint.
        let query = view
            .search
            .as_ref()
            .map(|search| search.input.focus_handle(cx));
        let new_handles = held.controls.len() - usize::from(query.is_some());
        held.controls = query
            .into_iter()
            .chain((0..new_handles).map(|_| cx.focus_handle()))
            .collect();
        held.scroll = gpui::ScrollHandle::new();
        window.focus(&held.controls[index], cx);
        held.reveal_setting_row(window);
        self.settings = Some(held);
    }

    fn recent_action(
        &mut self,
        action: RecentAction,
        paint: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &self.settings else { return };
        let Some(view) = state.manager_view().filter(|v| v.current(self)) else {
            return;
        };
        if self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || !window.is_window_active()
            || !paint.is_rendered(window)
            || view.search.as_ref().is_some_and(|q| !q.committed(cx))
            || view.find_save_as_uncertain
            || view.find_save_error.is_some()
            || view.save_as_occupied
        {
            return;
        }
        let Some(index) = state.controls.iter().position(|h| h == paint) else {
            return;
        };
        let Some(row) = state.rows.get(index) else {
            return;
        };
        let searching = view.search.is_some();
        let forget = match (action, &row.intent) {
            (RecentAction::ShowInBrowse, Intent::Recent(_))
                if view
                    .search
                    .as_ref()
                    .is_some_and(|s| !s.query.trim().is_empty()) =>
            {
                let Some(origin) = state
                    .manager_find_switch_origin(self, FindSwitch::Browse, cx)
                    .cloned()
                else {
                    return;
                };
                window.focus(paint, cx);
                self.switch_manager_find_with_location(
                    FindSwitch::Browse,
                    &origin,
                    true,
                    window,
                    cx,
                );
                return;
            }
            (RecentAction::Locate, Intent::Recent(path))
                if self.recent_history.missing.contains(path)
                    || view.failed_recent.as_ref() == Some(path) =>
            {
                self.choose_manager_file(Some(path.clone()), true, window, cx);
                return;
            }
            (RecentAction::Remove, Intent::Recent(path)) => vec![path.clone()],
            (RecentAction::Clear, Intent::Open) if !searching => view.recent.clone(),
            _ => return,
        };
        self.change_recents(RecentEdit::Forget(&forget), cx);
        if searching {
            // Browse reports an unsaved removal in check_recents; search stays here.
            let unsaved = self.recent_history.warning.take();
            if let Some(view) = self.settings.as_mut().and_then(Settings::manager_view_mut) {
                view.recent = self.recent_workflows.clone();
                if unsaved.is_some() {
                    view.history_warning = unsaved;
                    self.recent_history.warned = true;
                }
            }
            self.filter_workflows(None, cx);
        } else {
            self.restore_manager_browse(window, cx);
        }
        if let Some(state) = &self.settings {
            let next = index.min(state.rows.len() - 1);
            window.focus(&state.controls[next], cx);
            state.reveal_setting_row(window);
        }
        cx.notify();
    }

    fn recent_button(
        &self,
        action: RecentAction,
        paint: FocusHandle,
        index: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (message, shortcut, name) = action.label();
        let title = self.locale.label(message);
        let row = self.settings.as_ref().and_then(|s| s.rows.get(index));
        let accessible = match row.map(|row| &row.intent) {
            Some(Intent::Recent(path)) => format!("{title} · {}", path.display()),
            _ => title.to_owned(),
        };
        button_base(theme, ElementId::from((ElementId::from(&paint), name)))
            .debug_selector(move || format!("manager-{name}-{index}"))
            .tab_stop(false)
            .aria_label(accessible)
            .aria_keyshortcuts(shortcut)
            .tooltip(tip(theme, &format!("{title} · {shortcut}")))
            .px_2()
            .border_color(rgb(theme.button_edge))
            .hover(move |d| d.bg(rgb(theme.hover)))
            .capture_any_mouse_down(|event, w, _| {
                if event.button == gpui::MouseButton::Left {
                    w.prevent_default();
                }
            })
            .child(title)
            .on_click(cx.listener(move |s, _, w, c| s.recent_action(action, &paint, w, c)))
    }

    fn open_manager_find_file(
        &mut self,
        paint: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || !paint.is_rendered(window)
        {
            return;
        }
        let Some(failed) = self
            .settings
            .as_ref()
            .and_then(|state| state.manager_find_open_origin(self, cx))
            .filter(|(current, _)| *current == paint)
            .map(|(_, failed)| failed.map(Path::to_owned))
        else {
            return;
        };
        self.choose_manager_file(failed, false, window, cx);
    }

    fn choose_manager_file(
        &mut self,
        failed: Option<PathBuf>,
        relocate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(held) = self.settings.take() else {
            return;
        };
        if self.blocked(cx) {
            self.settings = Some(held);
            return;
        }

        let caller = held.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        self.choose_workflow_file(window, cx, move |this, result, w, c| {
            if this.blocked(c)
                || this.workspace_obscured()
                || !caller.is_rendered(w)
                || !caller.is_focused(w)
                || if relocate {
                    !held.manager_view().is_some_and(|view| {
                        view.current(this) && view.search.as_ref().is_none_or(|q| q.committed(c))
                    })
                } else {
                    !held
                        .manager_find_open_origin(this, c)
                        .is_some_and(|(_, path)| path == failed.as_deref())
                }
            {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    let visit = Rc::new(RefCell::new(Some(held)));
                    let declined = visit.clone();
                    let declined_caller = caller.clone();
                    let declined_path = failed.clone();
                    this.before_replacing_with_recovery(
                        w,
                        c,
                        move |this, w, c| {
                            let Some(held) = visit.borrow_mut().take() else {
                                return;
                            };
                            let old = if relocate { failed.clone() } else { None };
                            this.load_recent_or_file(
                                path,
                                old,
                                w,
                                c,
                                move |this, outcome, w, c| {
                                    if outcome != ui_disk::Outcome::Opened {
                                        this.restore_manager_open_visit(
                                            held,
                                            &caller,
                                            failed.as_deref(),
                                            RecentReturn::Retained,
                                            w,
                                            c,
                                        );
                                    }
                                },
                            );
                        },
                        ReplacementRecovery::PromptOrSaveAsNoCommit(Box::new(
                            move |this, abort, w, c| {
                                let Some(held) = declined.borrow_mut().take() else {
                                    return;
                                };
                                let outcome = match abort {
                                    ReplacementAbort::SaveAsOccupied => {
                                        RecentReturn::SaveAsOccupied
                                    }
                                    ReplacementAbort::PromptCancelled
                                    | ReplacementAbort::SaveAsCancelled => RecentReturn::Retained,
                                };
                                this.restore_manager_open_visit(
                                    held,
                                    &declined_caller,
                                    declined_path.as_deref(),
                                    outcome,
                                    w,
                                    c,
                                );
                            },
                        )),
                    );
                }
                Ok(None) => {
                    this.set_notice(Msg::OpenCancelled, false);
                    this.restore_manager_open_visit(
                        held,
                        &caller,
                        failed.as_deref(),
                        RecentReturn::Retained,
                        w,
                        c,
                    );
                }
                Err(error) => {
                    this.set_status(
                        this.locale.format(Pattern::OpenDialogFailed { error }),
                        true,
                    );
                    this.restore_manager_open_visit(
                        held,
                        &caller,
                        failed.as_deref(),
                        RecentReturn::Retained,
                        w,
                        c,
                    );
                }
            }
        });
    }

    // Templates and Resources retain the exact starter opener after an
    // explicit dirty-draft Cancel, with or without a details disclosure.
    pub(super) fn request_starter_cancel_visit(
        &mut self,
        page: Page,
        index: usize,
        example: Example,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.document.editable().is_some_and(Draft::is_dirty) {
            return false; // Let the existing clean-draft transition proceed.
        }
        let Some(state) = &self.settings else {
            return true;
        };
        if !matches!(page, Page::Templates | Page::Resources) {
            return false;
        }
        if self.workspace_obscured()
            || state.rows.get(index).map(|r| &r.intent) != Some(&Intent::Example(example))
            || state
                .controls
                .get(index)
                .is_none_or(|f| !f.is_rendered(window))
        {
            return true;
        }
        let Some(pin) = DraftPin::current(self) else {
            return true;
        };
        let mut held = self.settings.take().expect("exact starter visit");
        if self.blocked(cx) {
            self.settings = Some(held);
            return true;
        }
        let caller = held.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        self.start_example_with_cancel(example, window, cx, move |studio, w, c| {
            if studio.blocked(c)
                || studio.workspace_obscured()
                || !pin.matches(studio)
                || !caller.is_focused(w)
                || !caller.is_rendered(w)
            {
                return;
            }
            // Keep disclosure and its navigation trail, not the old paint.
            held.controls = (0..held.controls.len()).map(|_| c.focus_handle()).collect();
            if let Some(details) = &mut held.template_details {
                details.paint = c.focus_handle();
            }
            held.scroll = gpui::ScrollHandle::new();
            w.focus(&held.controls[index], c);
            held.reveal_setting_row(w);
            studio.settings = Some(held);
        });
        true
    }

    pub(super) fn start_example(
        &mut self,
        example: Example,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_example_with_cancel(example, window, cx, |_, _, _| {});
    }

    fn start_example_with_cancel(
        &mut self,
        example: Example,
        window: &mut Window,
        cx: &mut Context<Self>,
        cancel: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.blocked(cx) {
            return;
        }
        // Decode before asking to discard. A bad template must not disturb
        // the existing document or transfer ownership of a sample file.
        match example.draft() {
            Ok(workflow) if workflow.path().is_none() => {
                let document = Document::Editable(Box::new(Draft::from_template(workflow)));
                self.before_replacing_with_cancel(
                    window,
                    cx,
                    move |this, w, c| {
                        this.replace_document(document, "", w, c);
                    },
                    cancel,
                );
            }
            Ok(_) => self.set_notice(Msg::TemplateUnavailable, true),
            Err(error) => self.set_status(
                self.locale.format(Pattern::OpenFailed {
                    error: error.to_string(),
                }),
                true,
            ),
        }
        cx.notify();
    }

    fn save_manager_find_existing(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.palette.is_some()
            || self.menu.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.library_search.is_composing(cx)
            || !painted.is_rendered(window)
        {
            return;
        }
        let Some(state) = self.settings.as_ref() else {
            return;
        };
        let browsing = state.manager_browse_save_origin(self) == Some(painted);
        if browsing && !window.is_window_active() {
            return;
        }
        let row = if browsing {
            0
        } else {
            let Some((save, row)) = state.manager_find_save_origin(self, cx) else {
                return;
            };
            if save != painted {
                return;
            }
            row
        };
        let Some(path) = self.document.path().map(PathBuf::from) else {
            return;
        };
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let prefer_current = state.controls[row].is_focused(window);
        let caller = state.controls[if prefer_current { row } else { 0 }].clone();
        if !caller.is_rendered(window) {
            return;
        }
        window.focus(&caller, cx);
        let receipt = painted.clone();

        let outcome = self.save_file_then(
            SaveRequest::ExistingPathOnly,
            Some(Box::new(move |studio, w, c| {
                if !pin.matches(studio)
                    || studio.document.path() != Some(path.as_path())
                    || studio.document.editable().is_none_or(Draft::is_dirty)
                    || studio.file_busy
                    || studio.workspace_obscured()
                    || !caller.is_focused(w)
                {
                    return;
                }
                let recent = studio.recent_workflows.clone();
                let Some(state) = studio
                    .settings
                    .as_mut()
                    .filter(|state| state.controls.contains(&caller))
                else {
                    return;
                };
                if browsing {
                    if state.controls.first() != Some(&caller)
                        || state.controls.last() != Some(&receipt)
                        || !state.is_manager_workspace()
                    {
                        return;
                    }
                    let Some(view) = state
                        .manager_view_mut()
                        .filter(|view| view.search.is_none())
                    else {
                        return;
                    };
                    // A durable in-place Save changes the saved marker and
                    // possibly MRU order. The existing projection is rebuilt;
                    // the deliberately parked query/result remains usable.
                    let parked = view.parked_find.take();
                    studio.restore_manager_browse(w, c);
                    if let Some(view) = studio
                        .settings
                        .as_mut()
                        .and_then(Settings::manager_view_mut)
                    {
                        view.parked_find = parked;
                    }
                    c.notify();
                    return;
                }
                let Some(view) = state
                    .rows
                    .first_mut()
                    .and_then(|row| row.manager.as_mut())
                    .filter(|view| view.find_save.as_ref() == Some(&receipt))
                else {
                    return;
                };
                if view
                    .search
                    .as_ref()
                    .is_none_or(|search| !search.committed(c))
                {
                    return;
                }
                // The writer already updated the canonical MRU and saved
                // marker. Only refresh this Find's own projection.
                view.recent = recent;
                studio.filter_workflows(None, c);
                let Some(state) = studio.settings.as_ref() else {
                    return;
                };
                let index = if prefer_current {
                    state
                        .rows
                        .iter()
                        .position(|row| row.intent == Intent::Close)
                        .unwrap_or(0)
                } else {
                    0
                };
                w.focus(&state.controls[index], c);
                state.reveal_setting_row(w);
            })),
            None,
            window,
            cx,
        );
        if matches!(outcome, Some(Err(_))) {
            let message = self.status_text();
            if let Some(view) = self
                .settings
                .as_mut()
                .filter(|state| !browsing || state.controls.last() == Some(painted))
                .and_then(|state| state.rows.first_mut())
                .and_then(|field| field.manager.as_mut())
                .filter(|view| {
                    if browsing {
                        view.search.is_none()
                    } else {
                        view.find_save.as_ref() == Some(painted)
                    }
                })
            {
                view.find_save_error = Some(message);
                cx.notify();
            }
        }
    }

    fn save_manager_find_as(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &self.settings else { return };
        let Some((save, row)) = state.manager_find_save_route(self, FindSave::ChoosePath, cx)
        else {
            return;
        };
        if save != painted {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let prefer_current = state.controls[row].is_focused(window);
        let origin = Rc::new(FindSaveAsOrigin {
            pin,
            painted: painted.clone(),
            caller: state.controls[if prefer_current { row } else { 0 }].clone(),
        });
        if !origin.may_publish(self, window, cx) {
            return;
        }
        if let Some(view) = origin.view_mut(self) {
            view.find_save_error = None;
        }
        let durable = origin.clone();
        let refused = origin.clone();
        let _ = self.save_file_then(
            SaveRequest::ChooseDestinationFromFind(origin),
            Some(Box::new(move |studio, w, c| {
                if durable.live_view(studio, w, c).is_none()
                    || studio.document.editable().is_none_or(Draft::is_dirty)
                {
                    return;
                }
                let Some(path) = studio.document.path().map(PathBuf::from) else {
                    return;
                };
                let recent = studio.recent_workflows.clone();
                if recent.first() != Some(&path) {
                    return;
                }
                let Some(view) = durable.view_mut(studio) else {
                    return;
                };
                view.current = Some(path);
                view.recent = recent;
                studio.filter_workflows(None, c);
                let Some(state) = &studio.settings else {
                    return;
                };
                let index = if prefer_current {
                    state
                        .rows
                        .iter()
                        .position(|row| row.intent == Intent::Close)
                        .unwrap_or(0)
                } else {
                    0
                };
                w.focus(&state.controls[index], c);
                state.reveal_setting_row(w);
            })),
            Some(Box::new(move |studio, abort, w, c| {
                if !refused.may_publish(studio, w, c) {
                    return;
                }
                let error = match abort {
                    ReplacementAbort::SaveAsCancelled => None,
                    ReplacementAbort::SaveAsOccupied => Some(studio.status_text()),
                    ReplacementAbort::PromptCancelled => return,
                };
                if let Some(view) = refused.view_mut(studio) {
                    view.find_save_error = error;
                    view.find_save = Some(c.focus_handle());
                }
            })),
            window,
            cx,
        );
    }

    fn manager_find_clear_offer(&self, cx: &gpui::App) -> Option<(&Search, &FocusHandle)> {
        let state = self.settings.as_ref()?;
        let view = state.manager_view().filter(|v| v.current(self))?;
        let search = view.search.as_ref()?;
        if self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.palette.is_some()
            || state.rows.len() != 1
            || search.query.trim().is_empty()
            || !search.committed(cx)
            || view.find_save_error.is_some()
            || view.find_save_as_uncertain
            || view.save_as_occupied
            || view.failed_recent.is_some()
        {
            return None;
        }
        Some((search, state.controls.last()?))
    }

    fn clear_manager_find(
        &mut self,
        expected: &str,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((search, current)) = self.manager_find_clear_offer(cx) else {
            return false;
        };
        if !window.is_window_active() || current != painted || search.query != expected {
            return false;
        }
        let input = search.input.clone();
        let focus = input.focus_handle(cx);
        if !focus.is_rendered(window)
            || !input.update(cx, |field, c| field.clear_if_current(expected, window, c))
        {
            return false;
        }
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    fn start_manager_search(
        &mut self,
        origin: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &self.settings else { return };
        let Some(view) = state.manager_view() else {
            return;
        };
        if self.workspace_obscured()
            || !origin.is_rendered(window)
            || state.controls.first() != Some(origin)
            || !view.current(self)
            || self.file_busy
        {
            return;
        }
        if let Some(search) = &view.search {
            window.focus(&search.input.focus_handle(cx), cx);
            state.reveal_setting_row(window);
            return;
        }
        if !cx.has_global::<SearchBindings>() {
            cx.bind_keys([KeyBinding::new("space", NoAction, Some("ManagerQuery"))]);
            cx.set_global(SearchBindings);
        }
        let label = self.locale.label(FIND);
        let theme = self.theme();
        let input = cx.new(|cx| TextInput::new(theme, label, label, cx));
        let changed = cx.observe(&input, |this, field, cx| {
            let Some(search) = this
                .settings
                .as_ref()
                .and_then(Settings::manager_view)
                .filter(|v| v.current(this))
                .and_then(|v| v.search.as_ref())
            else {
                return;
            };
            if search.input == field && search.query != field.read(cx).value() {
                this.filter_workflows(None, cx);
            }
        });
        window.focus(&input.focus_handle(cx), cx);
        self.filter_workflows(
            Some(Search {
                input,
                query: String::new(),
                _changed: changed,
            }),
            cx,
        );
    }

    fn filter_workflows(&mut self, initial: Option<Search>, cx: &mut Context<Self>) {
        let mut rows = self.workspace_items(Page::Manager);
        if let Some(draft) = self.document.editable()
            && let Some(active) = rows.iter_mut().find(|row| row.intent == Intent::Close)
        {
            let name = draft.authored_name();
            active.find_identity = Some(FindIdentity {
                authored_name: (!name.trim().is_empty() && name != active.label.as_str())
                    .then(|| name.to_owned()),
                id: draft.document().id().as_str().to_owned(),
            });
        }
        let Some(state) = &mut self.settings else {
            return;
        };
        let Some(mut view) = state.rows.first_mut().and_then(|row| row.manager.take()) else {
            return;
        };
        if let Some(search) = initial {
            view.parked_find = None;
            view.search = Some(search);
        }
        view.failed_recent = None;
        view.explicit_open_error = None;
        view.save_as_occupied = false;
        view.find_save_error = None;
        view.find_save_as_uncertain = false;
        let search = view.search.as_mut().expect("active Manager search");
        search.query = search.input.read(cx).value().to_owned();
        let needle = fold_search(search.query.trim());
        let location_query = manager_location_query(&needle);
        // Location is display search over already-known paths. The active
        // workflow remains a Close/return row, never an Open target.
        let active_path = self.document.path();
        rows.retain(|row| {
            matches!(row.intent, Intent::Close | Intent::Recent(_))
                && (fold_search(&row.label).contains(&needle)
                    || fold_search(&row.detail).contains(&needle)
                    || row
                        .find_identity
                        .as_ref()
                        .is_some_and(|identity| identity.matches(&needle))
                    || location_query.as_deref().is_some_and(|location| {
                        let known_path = match &row.intent {
                            Intent::Close => active_path,
                            Intent::Recent(path) => Some(path.as_path()),
                            _ => None,
                        };
                        known_path.is_some_and(|path| manager_location_matches(path, location))
                    }))
        });
        let mut field = Item::new(self.locale.label(FIND), "", Intent::Search);
        let focus = search.input.focus_handle(cx);
        view.find_save = manager_find_can_save(
            !needle.is_empty(),
            rows.iter().any(|row| row.intent == Intent::Close),
            self.document.editable().is_some_and(Draft::is_dirty),
        )
        .then(|| cx.focus_handle());
        view.find_open = (!needle.is_empty() && rows.is_empty()).then(|| cx.focus_handle());
        field.manager = Some(view);
        rows.insert(0, field);
        // New handles invalidate every old painted result, even after A→B→A.
        state.controls = std::iter::once(focus)
            .chain(
                (0..rows.len() + usize::from(state.back_target().is_some()))
                    .map(|_| cx.focus_handle()),
            )
            .collect();
        state.rows = rows;
        state.scroll = gpui::ScrollHandle::new();
        cx.notify();
    }

    fn choose_workspace_control(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        target: Option<&Intent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &self.settings else { return };
        if self.workspace_obscured()
            || !painted.is_rendered(window)
            || state.controls.get(index) != Some(painted)
            || state.rows.get(index).map(|row| &row.intent) != target
        {
            return;
        }
        if let Some(view) = state.manager_view()
            && target.is_some()
        {
            if !view.current(self) || self.file_busy {
                return;
            }
            if let Some(search) = &view.search {
                if !search.committed(cx) {
                    return;
                }
                if index == 0 {
                    // Enter never opens a document directly from a text field.
                    // With no matches the next control is Back or Close.
                    window.focus(&state.controls[1], cx);
                    state.reveal_setting_row(window);
                    return;
                }
            }
        }
        if target == Some(&Intent::Open)
            && state.manager_view().is_some()
            && self.document.editable().is_some()
        {
            self.request_open_from_workspace(Page::Manager, index, window, cx);
            return;
        }
        self.choose_setting(index, window, cx);
    }

    fn switch_manager_find(
        &mut self,
        mode: FindSwitch,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_manager_find_with_location(mode, painted, false, window, cx);
    }

    fn switch_manager_find_with_location(
        &mut self,
        mode: FindSwitch,
        painted: &FocusHandle,
        locate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.settings.as_ref() else {
            return;
        };
        if state.manager_find_switch_origin(self, mode, cx) != Some(painted)
            || !window.is_window_active()
            || !painted.is_rendered(window)
            || !state
                .controls
                .iter()
                .any(|control| control.is_rendered(window) && control.is_focused(window))
            || self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.menu.is_some()
            || self.palette.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.library_search.is_composing(cx)
        {
            return;
        }

        match mode {
            FindSwitch::Browse => {
                let target = state
                    .controls
                    .iter()
                    .zip(&state.rows)
                    .find(|(control, row)| {
                        control.is_rendered(window)
                            && control.is_focused(window)
                            && matches!(&row.intent, Intent::Close | Intent::Recent(_))
                    })
                    .map(|(_, row)| row.intent.clone());
                if locate && !matches!(target, Some(Intent::Recent(_))) {
                    return;
                }
                let location = if locate { target.clone() } else { None };
                let Some(search) = self
                    .settings
                    .as_mut()
                    .and_then(Settings::manager_view_mut)
                    .and_then(|view| view.search.take())
                else {
                    return;
                };
                let parked = (!search.query.trim().is_empty()).then_some(ParkedFind {
                    search,
                    target,
                    locale: self.locale,
                    dark: self.dark,
                });
                self.restore_manager_browse(window, cx);
                if let Some(state) = self.settings.as_mut()
                    && let Some(view) = state.manager_view_mut()
                {
                    view.parked_find = parked;
                    if let Some(identity) = location
                        && let Some(index) =
                            state.rows.iter().position(|row| row.intent == identity)
                    {
                        window.focus(&state.controls[index], cx);
                        state.reveal_setting_row(window);
                    }
                }
            }
            FindSwitch::Resume => {
                let Some(ParkedFind { search, target, .. }) = self
                    .settings
                    .as_mut()
                    .and_then(Settings::manager_view_mut)
                    .and_then(|view| view.parked_find.take())
                else {
                    return;
                };
                // Recompute the current rows/paint with the incumbent Find.
                // Selecting the exact same result never dispatches its Intent.
                self.filter_workflows(Some(search), cx);
                let Some(state) = self.settings.as_ref() else {
                    return;
                };
                let index = target
                    .and_then(|identity| state.rows.iter().position(|row| row.intent == identity))
                    .unwrap_or(0);
                window.focus(&state.controls[index], cx);
                state.reveal_setting_row(window);
            }
        }
    }

    fn manager_find_switch_button(
        &self,
        mode: FindSwitch,
        paint: FocusHandle,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (title, label, selector) = match mode {
            FindSwitch::Browse => (
                MANAGER_BROWSE_ALL,
                MANAGER_BROWSE_SHORT,
                "manager-browse-all",
            ),
            FindSwitch::Resume => (
                MANAGER_RESUME_FIND,
                MANAGER_RESUME_FIND,
                "manager-resume-find",
            ),
        };
        let title = self.locale.label(title);
        let id = ElementId::from((ElementId::from(&paint), selector));
        button_base(theme, id)
            .debug_selector(move || selector.into())
            .tab_stop(false)
            .aria_label(title)
            .aria_keyshortcuts("Control+Shift+F")
            .tooltip(tip(theme, &format!("{title} · Ctrl+Shift+F")))
            .px_2()
            .border_color(rgb(theme.button_edge))
            .hover(move |d| d.bg(rgb(theme.hover)))
            .capture_any_mouse_down(|event, w, _| {
                if event.button == gpui::MouseButton::Left {
                    w.prevent_default();
                }
            })
            .child(self.locale.label(label))
            .on_click(cx.listener(move |s, _, w, c| {
                s.switch_manager_find(mode, &paint, w, c);
            }))
    }

    fn return_from_manager_to_designer(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.settings.as_ref() else {
            return;
        };
        if state.manager_designer_origin(self, cx) != Some(painted)
            || !painted.is_rendered(window)
            || !state
                .controls
                .iter()
                .any(|control| control.is_rendered(window) && control.is_focused(window))
            || self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.menu.is_some()
            || self.palette.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.library_search.is_composing(cx)
        {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let selected = self
            .document
            .editable()
            .and_then(Draft::selected_node)
            .map(|node| node.id().clone());
        // The existing active row/Close still returns to the original caller.
        // This separately painted action intentionally goes to the Designer.
        self.close_settings(false, window, cx);
        if self.settings.is_some() {
            return;
        }
        window.focus(&self.focus, cx);
        let Some(selected) = selected else { return };
        cx.on_next_frame(window, move |studio, w, c| {
            if studio.blocked(c)
                || studio.workspace_obscured()
                || !studio.focus.is_focused(w)
                || !pin.matches(studio)
                || !studio
                    .document
                    .editable()
                    .and_then(Draft::selected_node)
                    .is_some_and(|node| node.id() == &selected)
                || !studio
                    .canvas_controls
                    .borrow()
                    .get(&format!("node-{}", selected.as_str()))
                    .is_some_and(|control| control.focus.is_rendered(w))
            {
                return;
            }
            studio.focus_selection(w, c);
        });
    }

    fn move_manager_find_focus(
        &self,
        state: &Settings,
        search: &Search,
        previous: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = state.manager_view().filter(|view| view.current(self)) else {
            return false;
        };
        if !view
            .search
            .as_ref()
            .is_some_and(|live| live.input == search.input)
            || !search.committed(cx)
            || self.file_busy
            || self.open_file_request.is_some()
            || self.menu.is_some()
            || self.palette.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
        {
            return false;
        }
        let query = search.input.focus_handle(cx);
        if state.controls.first() != Some(&query) || !query.is_rendered(window) {
            return false;
        }
        let results: Vec<_> = state
            .rows
            .iter()
            .zip(&state.controls)
            .filter_map(|(row, focus)| {
                (matches!(row.intent, Intent::Close | Intent::Recent(_))
                    && focus.is_rendered(window))
                .then_some(focus)
            })
            .collect();
        let target = if query.is_focused(window) {
            // A query with no matches keeps text focus. Back and Close are
            // not results and remain reachable with the ordinary Tab ring.
            if previous {
                None
            } else {
                results.first().copied()
            }
        } else if let Some(index) = results.iter().position(|focus| focus.is_focused(window)) {
            if previous {
                Some(
                    index
                        .checked_sub(1)
                        .map_or(&query, |before| results[before]),
                )
            } else {
                results.get(index + 1).copied()
            }
        } else {
            return false;
        };
        if let Some(target) = target {
            window.focus(target, cx);
            state.reveal_setting_row(window);
            cx.notify();
        }
        true
    }

    fn move_manager_document(
        &self,
        state: &Settings,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !window.is_window_active()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.menu.is_some()
            || self.palette.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
        {
            return false;
        }
        let Some(view) = state.manager_view().filter(|view| view.current(self)) else {
            return false;
        };
        // Only page an already-focused Find result. The query keeps native
        // text editing, and Find's first/last result remain Alt+Home/Alt+End.
        if view
            .search
            .as_ref()
            .is_some_and(|search| !matches!(key, "pageup" | "pagedown") || !search.committed(cx))
        {
            return false;
        }
        let documents = state
            .rows
            .iter()
            .zip(&state.controls)
            .enumerate()
            .filter_map(|(index, (row, focus))| {
                (matches!(row.intent, Intent::Close | Intent::Recent(_))
                    && focus.is_rendered(window))
                .then_some((index, focus))
            })
            .collect::<Vec<_>>();
        let Some(current) = documents
            .iter()
            .position(|(_, focus)| focus.is_focused(window))
        else {
            return false;
        };
        let row = documents[current].0;
        let target = match key {
            "home" => documents.first().map(|(index, _)| *index),
            "end" => documents.last().map(|(index, _)| *index),
            "pageup" => workspace_page_row(
                &state.scroll,
                row,
                documents[..current].iter().rev().map(|(index, _)| *index),
                false,
            ),
            "pagedown" => workspace_page_row(
                &state.scroll,
                row,
                documents[current + 1..].iter().map(|(index, _)| *index),
                true,
            ),
            _ => return false,
        };
        let Some(focus) = target.and_then(|index| state.controls.get(index)) else {
            return false;
        };
        window.focus(focus, cx);
        state.reveal_setting_row(window);
        cx.notify();
        true
    }

    fn manager_key(
        &mut self,
        origin: &FocusHandle,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let Some(state) = &self.settings else { return };
        if self.workspace_obscured()
            || state.controls.first() != Some(origin)
            || !origin.is_rendered(window)
        {
            return;
        }
        let action = match key.key.as_str() {
            "l" if key.modifiers
                == (Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                }) =>
            {
                Some(RecentAction::ShowInBrowse)
            }
            "delete" if key.modifiers == Modifiers::default() => Some(RecentAction::Remove),
            "delete"
                if key.modifiers
                    == (Modifiers {
                        control: true,
                        shift: true,
                        ..Default::default()
                    }) =>
            {
                Some(RecentAction::Clear)
            }
            "l" if key.modifiers
                == (Modifiers {
                    alt: true,
                    ..Default::default()
                }) =>
            {
                Some(RecentAction::Locate)
            }
            _ => None,
        };
        if let Some(action) = action {
            let Some((row, paint)) = state
                .rows
                .iter()
                .zip(&state.controls)
                .find(|(_, h)| h.is_focused(window))
            else {
                return;
            };
            if matches!(row.intent, Intent::Search) {
                return;
            }
            let paint = if matches!(action, RecentAction::Clear) {
                let Some(index) = state.rows.iter().position(|r| r.intent == Intent::Open) else {
                    return;
                };
                state.controls[index].clone()
            } else {
                paint.clone()
            };
            if !event.is_held {
                self.recent_action(action, &paint, window, cx);
            }
        } else if matches!(key.key.as_str(), "home" | "end")
            && key.modifiers
                == (Modifiers {
                    alt: true,
                    ..Default::default()
                })
        {
            let Some(view) = state.manager_view().filter(|view| view.current(self)) else {
                return;
            };
            let Some(search) = view.search.as_ref().filter(|search| search.committed(cx)) else {
                return;
            };
            if !window.is_window_active()
                || self.file_busy
                || self.open_file_request.is_some()
                || self.menu.is_some()
                || self.palette.is_some()
                || self.picker.is_some()
                || self.property.is_some()
                || self.typed_json_edit.is_some()
            {
                return;
            }
            let eligible = |row: &Item| matches!(&row.intent, Intent::Close | Intent::Recent(_));
            let search_focus = search.input.focus_handle(cx);
            let focused_result = state.rows.iter().zip(&state.controls).any(|(row, focus)| {
                eligible(row) && focus.is_rendered(window) && focus.is_focused(window)
            });
            if !search_focus.is_rendered(window)
                || !(search_focus.is_focused(window) || focused_result)
            {
                return;
            }
            let mut candidates = state
                .rows
                .iter()
                .zip(&state.controls)
                .filter(|(row, focus)| eligible(row) && focus.is_rendered(window));
            let target = if key.key == "home" {
                candidates.next()
            } else {
                candidates.next_back()
            }
            .map(|(_, focus)| focus.clone());
            let Some(target) = target else {
                return;
            };
            if !event.is_held {
                window.focus(&target, cx);
                state.reveal_setting_row(window);
                cx.notify();
            }
        } else if key.key == "backspace"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                })
        {
            let Some((search, paint)) = self.manager_find_clear_offer(cx) else {
                return;
            };
            if !search.input.focus_handle(cx).is_focused(window) {
                return;
            }
            if !event.is_held {
                let expected = search.query.clone();
                let paint = paint.clone();
                self.clear_manager_find(&expected, &paint, window, cx);
            }
        } else if key.key == "f"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    ..Default::default()
                })
        {
            self.start_manager_search(origin, window, cx);
        } else if key.key == "f"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                })
        {
            let Some(mode) = state.manager_view().map(|view| {
                if view.search.is_some() {
                    FindSwitch::Browse
                } else {
                    FindSwitch::Resume
                }
            }) else {
                return;
            };
            let Some(paint) = state.manager_find_switch_origin(self, mode, cx).cloned() else {
                return;
            };
            if !event.is_held {
                self.switch_manager_find(mode, &paint, window, cx);
            }
        } else if key.key == "e"
            && key.modifiers
                == (Modifiers {
                    alt: true,
                    ..Default::default()
                })
        {
            let Some(paint) = state.manager_designer_origin(self, cx).cloned() else {
                return;
            };
            if !event.is_held {
                self.return_from_manager_to_designer(&paint, window, cx);
            }
        } else if key.key == "o"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                })
        {
            let Some(paint) = state
                .manager_find_open_origin(self, cx)
                .map(|(paint, _)| paint.clone())
                .filter(|paint| paint.is_rendered(window))
            else {
                return;
            };
            if !event.is_held {
                self.open_manager_find_file(&paint, window, cx);
            }
        } else if key.key == "s"
            && key.modifiers
                == (Modifiers {
                    alt: true,
                    ..Default::default()
                })
        {
            if let Some(paint) = state.manager_browse_save_origin(self).cloned() {
                if !state.controls[0].is_focused(window) || !state.controls[0].is_rendered(window) {
                    return;
                }
                if !event.is_held {
                    self.save_manager_find_existing(&paint, window, cx);
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            let mode = FindSave::for_path(self.document.path().is_some());
            let Some((paint, row)) = state.manager_find_save_route(self, mode, cx) else {
                return;
            };
            if ![0, row].iter().any(|&i| {
                state.controls[i].is_focused(window) && state.controls[i].is_rendered(window)
            }) {
                return;
            }
            if !event.is_held {
                let paint = paint.clone();
                match mode {
                    FindSave::InPlace => self.save_manager_find_existing(&paint, window, cx),
                    FindSave::ChoosePath => self.save_manager_find_as(&paint, window, cx),
                }
            }
        } else if key.modifiers == Modifiers::default()
            && matches!(key.key.as_str(), "home" | "end" | "pageup" | "pagedown")
        {
            if !self.move_manager_document(state, key.key.as_str(), window, cx) {
                return;
            }
        } else if key.modifiers == Modifiers::default() && matches!(key.key.as_str(), "up" | "down")
        {
            let previous = key.key == "up";
            if let Some(search) = state.manager_view().and_then(|view| view.search.as_ref()) {
                if !self.move_manager_find_focus(state, search, previous, window, cx) {
                    return;
                }
            } else {
                self.focus_step(previous, window, cx);
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn workspace_keyboard_back(
        &mut self,
        (paint, to): (&FocusHandle, WorkspaceBackTarget),
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key != "left"
            || key.modifiers
                != (Modifiers {
                    alt: true,
                    ..Default::default()
                })
            || !w.is_window_active()
            || !paint.is_rendered(w)
            || self.workspace_obscured()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.palette.is_some()
            || self.menu.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || !self.settings.as_ref().is_some_and(|state| {
                state.workspace_back_target() == Some(to)
                    && state.controls.get(state.rows.len()) == Some(paint)
                    && (state.controls.iter().any(|row| row.is_focused(w))
                        || state.template_details.as_ref().is_some_and(|details| {
                            details.paint.is_focused(w) && details.paint.is_rendered(w)
                        }))
            })
        {
            return;
        }
        // A held key remains inert in the newly returned page. Returning
        // two levels requires two deliberate key presses.
        if !event.is_held {
            self.workspace_back(w, cx);
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn workspace_back_button(
        &self,
        to: Page,
        focus: &FocusHandle,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        self.workspace_back_control(WorkspaceBackTarget::Page(to), focus, false, theme, cx)
    }

    fn workspace_back_control(
        &self,
        to: WorkspaceBackTarget,
        focus: &FocusHandle,
        keyboard: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (id, back, label) = match to {
            WorkspaceBackTarget::Page(page) => {
                let back = self.locale.label(Msg::Back);
                (
                    "workspace-back",
                    back,
                    format!("{back} · {}", self.locale.label(page.title())),
                )
            }
            WorkspaceBackTarget::Operations => {
                let back = self
                    .locale
                    .label(Msg::Source("Back to Operations", "Quay lại Vận hành"));
                ("workspace-back-operations", back, back.to_owned())
            }
        };
        let painted = focus.clone();
        let session = self.document_session.clone();
        button_base(theme, self.workspace_footer_paint(id, &painted))
            .debug_selector(move || id.into())
            .track_focus(focus)
            .when(keyboard, |back| {
                back.aria_keyshortcuts("Alt+ArrowLeft")
                    .tooltip(tip(theme, &format!("{label} · Alt+←")))
            })
            .aria_label(label)
            .border_color(rgb(theme.button_edge))
            .px_4()
            .hover(move |d| d.bg(rgb(theme.hover)))
            .child(back)
            .on_click(cx.listener(move |this, _, w, c| {
                if !this.workspace_obscured()
                    && Rc::ptr_eq(&session, &this.document_session)
                    && painted.is_rendered(w)
                    && this.settings.as_ref().is_some_and(|s| {
                        s.workspace_back_target() == Some(to) && s.controls.contains(&painted)
                    })
                {
                    this.workspace_back(w, c);
                }
            }))
    }

    fn workspace_footer_paint(&self, id: &str, focus: &FocusHandle) -> ElementId {
        // GPUI's pending mouse press belongs to the retained element ID,
        // not to whichever closure happens to be painted on mouse-up.
        // Change identity across both a fresh visit and a new document
        // instance, even when both occupy the same coordinates.
        ElementId::from((
            ElementId::from(focus),
            format!("{id}-{:p}", Rc::as_ptr(&self.document_session)),
        ))
    }

    fn template_structure(&self, example: Example) -> (String, Vec<String>) {
        let Ok(metadata) = example.starter_metadata() else {
            return (
                self.locale.label(Msg::TemplateUnavailable).to_owned(),
                Vec::new(),
            );
        };
        let shape = metadata.shape;
        let label = |msg| self.locale.label(msg);
        let mut summary = format!(
            "{}: {} · {}: {} · {}: {} · {}: {}",
            label(Msg::Source("Top-level steps", "Bước cấp cao nhất")),
            shape.steps,
            label(Msg::Source("Inputs", "Đầu vào")),
            shape.inputs,
            label(Msg::Source("Locals", "Mục dữ liệu cục bộ")),
            shape.locals,
            label(Msg::Source("Outputs", "Đầu ra")),
            shape.outputs
        );
        if !metadata.actions.is_empty() {
            let names = metadata
                .actions
                .iter()
                .map(|entry| label(Msg::Source(entry.title.en, entry.title.vi)))
                .collect::<Vec<_>>()
                .join(", ");
            let heading = label(Msg::Source(
                "Actions in this starter",
                "Hành động trong mẫu",
            ));
            summary.push_str(&format!(" · {heading}: {names}"));
        }
        if example == Example::Review {
            summary.push_str(" · ");
            summary.push_str(label(Msg::StartReviewHint));
        }
        let mut declarations = metadata
            .declarations
            .iter()
            .take(TEMPLATE_DECLARATION_LIMIT)
            .map(|variable| template_declaration_line(variable, self.locale))
            .collect::<Vec<_>>();
        let remaining = metadata
            .declarations
            .len()
            .saturating_sub(TEMPLATE_DECLARATION_LIMIT);
        if remaining > 0 {
            declarations.push(format!(
                "{}: {remaining}",
                label(Msg::Source(
                    "More data items in the example",
                    "Mục dữ liệu khác trong mẫu",
                ))
            ));
        }
        (summary, declarations)
    }

    fn passive_workspace_edge(
        &self,
        origin: &FocusHandle,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.modifiers != Modifiers::default()
            || !matches!(
                key.key.as_str(),
                "home" | "end" | "up" | "down" | "pageup" | "pagedown"
            )
            || self.workspace_obscured()
            || self.palette.is_some()
            || self.file_busy
        {
            return;
        }
        let Some(settings) = &self.settings else {
            return;
        };
        let Some(rows) = settings.controls.get(..settings.rows.len()) else {
            return;
        };
        // Use only the current painted list visit. Back and Close are not
        // list rows, and this navigation never activates a row.
        if rows.first() != Some(origin) {
            return;
        }
        let Some(current) = rows
            .iter()
            .position(|row| row.is_focused(window) && row.is_rendered(window))
        else {
            return;
        };
        let target = match key.key.as_str() {
            "home" => rows.first(),
            "end" => rows.last(),
            "up" => rows.get(current.saturating_sub(1)),
            "down" => rows.get((current + 1).min(rows.len() - 1)),
            "pageup" => workspace_page_row(&settings.scroll, current, (0..current).rev(), false)
                .and_then(|page| rows.get(page)),
            "pagedown" => {
                workspace_page_row(&settings.scroll, current, current + 1..rows.len(), true)
                    .and_then(|page| rows.get(page))
            }
            _ => return,
        };
        if let Some(target) = target {
            window.focus(target, cx);
            settings.reveal_setting_row(window);
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn starter_details_current(&self, paint: &FocusHandle, window: &Window) -> bool {
        !self.workspace_obscured()
            && !self.file_busy
            && self.palette.is_none()
            && paint.is_rendered(window)
            && self.settings.as_ref().is_some_and(|settings| {
                settings
                    .template_details
                    .as_ref()
                    .is_some_and(|details| details.paint == *paint)
                    && (paint.is_focused(window)
                        || settings
                            .controls
                            .iter()
                            .any(|row| row.is_focused(window) && row.is_rendered(window)))
            })
    }

    fn cycle_starter_details_focus(
        &self,
        paint: &FocusHandle,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !window.is_window_active() || !self.starter_details_current(paint, window) {
            return false;
        }
        let state = self.settings.as_ref().expect("current Templates shelf");
        let (Some(first), Some(close)) = (state.controls.first(), state.controls.last()) else {
            return false;
        };
        // Put Details between Close and the first starter. The normal
        // Settings ring still owns every row, Back and Close transition.
        let target = if paint.is_focused(window) {
            if backward { close } else { first }
        } else if (backward && first.is_focused(window)) || (!backward && close.is_focused(window))
        {
            paint
        } else {
            return false;
        };
        if !target.is_rendered(window) {
            return false;
        }
        window.focus(target, cx);
        state.reveal_setting_row(window);
        cx.notify();
        true
    }

    fn dismiss_focused_starter_details(
        &mut self,
        paint: &FocusHandle,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "escape"
            || event.keystroke.modifiers != Modifiers::default()
            || !w.is_window_active()
            || !paint.is_focused(w)
            || !self.starter_details_current(paint, w)
        {
            return;
        }
        if !event.is_held {
            if self
                .settings
                .as_ref()
                .and_then(|state| state.template_details.as_ref())
                .is_some_and(|details| details.expanded)
            {
                self.toggle_starter_details(paint, w, cx);
            } else {
                // Focus stayed on the same header after collapse. A fresh
                // Escape, never that press's repeat, owns modal dismissal.
                self.close_settings(false, w, cx);
            }
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn toggle_starter_details(
        &mut self,
        paint: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.starter_details_current(paint, window) {
            return;
        }
        let settings = self.settings.as_mut().expect("current Templates shelf");
        let details = settings
            .template_details
            .as_mut()
            .expect("current Starter Details");
        details.expanded = !details.expanded;
        settings.reveal_setting_row(window);
        cx.notify();
    }

    pub(super) fn workspace_dialog(
        &self,
        page: Page,
        state: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = self.locale.label(page.title());
        let close = self.locale.label(Msg::Close);
        let back = state.workspace_back_target();
        let keyboard_back = back.filter(|target| {
            matches!(page, Page::Resources | Page::Templates)
                && matches!(target, WorkspaceBackTarget::Page(_))
        });
        let last = state.rows.len() + usize::from(back.is_some());
        let search = state.manager_view().and_then(|m| m.search.as_ref());
        let manager_browse = state
            .manager_find_switch_origin(self, FindSwitch::Browse, cx)
            .cloned();
        let manager_locate = manager_browse.is_some()
            && search.is_some_and(|search| !search.query.trim().is_empty());
        let manager_resume = state
            .manager_find_switch_origin(self, FindSwitch::Resume, cx)
            .cloned();
        let manager_return_designer = state.manager_designer_origin(self, cx).cloned();
        let find_open = state
            .manager_find_open_origin(self, cx)
            .map(|(paint, _)| paint.clone());
        let current_manager = state.manager_view().filter(|view| view.current(self));
        let find_result_count = current_manager
            .and_then(|view| view.search.as_ref())
            .filter(|search| search.committed(cx) && !search.query.trim().is_empty())
            .map(|_| {
                state
                    .rows
                    .iter()
                    .filter(|row| matches!(&row.intent, Intent::Close | Intent::Recent(_)))
                    .count()
            })
            .filter(|&count| count > 0);
        let failed_recent = current_manager.and_then(|view| view.failed_recent.as_deref());
        let explicit_open_error = current_manager.and_then(|view| view.explicit_open_error);
        let save_as_occupied = current_manager.is_some_and(|view| view.save_as_occupied);
        let manager_browse_save = state.manager_browse_save_origin(self).cloned();
        let find_save_mode = FindSave::for_path(self.document.path().is_some());
        let find_save = state
            .manager_find_save_route(self, find_save_mode, cx)
            .map(|(save, _)| save.clone());
        let find_save_error = state.manager_view().and_then(|view| {
            let uncertain = view.find_save_as_uncertain
                && self.document.path().is_some()
                && view.draft.as_ref().is_some_and(|pin| pin.matches(self))
                && view
                    .search
                    .as_ref()
                    .is_some_and(|search| search.committed(cx));
            if view.current(self) || uncertain {
                view.find_save_error.clone()
            } else {
                None
            }
        });
        // Search is a document result list, never a workflow-creation surface.
        let create = if page == Page::Manager && search.is_none() {
            state
                .rows
                .iter()
                .position(|row| matches!(row.intent, Intent::Example(Example::Blank)))
        } else {
            None
        };
        let workspace_rows = state
            .rows
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != create);
        let details_expanded = state
            .template_details
            .as_ref()
            .is_some_and(|details| details.expanded);
        let hint = match page {
            Page::Manager if search.is_some() => None,
            // The ordinary shelf gives real starter guidance. Expanded
            // Details can spend that line on the starter's authored metadata.
            Page::Templates if !details_expanded => Some(Msg::StartTemplatesHint),
            Page::Manager
                if self
                    .recent_workflows
                    .iter()
                    .all(|path| self.document.path() == Some(path.as_path())) =>
            {
                Some(Msg::ManagerEmpty)
            }
            _ => None,
        };
        let details_paint = state
            .template_details
            .as_ref()
            .map(|details| &details.paint);
        let details_selector = if page == Page::Resources {
            "resources-starter-details"
        } else {
            "templates-details"
        };
        let close_focus = state.controls[last].clone();
        let close_session = self.document_session.clone();
        let painted: Vec<_> = state
            .controls
            .iter()
            .enumerate()
            .map(|(index, control)| {
                (
                    control.clone(),
                    state.rows.get(index).map(|row| row.intent.clone()),
                )
            })
            .collect();
        dialog_shell("workspace-dialog", title, theme)
            .when(matches!(page, Page::Resources | Page::Templates | Page::Welcome), |d| {
                d.w(px(680.))
            })
            .when_some(keyboard_back, |dialog, to| {
                let paint = state.controls[last - 1].clone();
                dialog.capture_key_down(cx.listener(move |s, event, w, cx| {
                    s.workspace_keyboard_back((&paint, to), event, w, cx);
                }))
            })
            .when(details_expanded, |d| {
                let hint = if page == Page::Resources {
                    Msg::Source(
                        "Look at the steps and data before you open an example.",
                        "Xem các bước và dữ liệu của mẫu trước khi mở.",
                    )
                } else {
                    Msg::StartTemplatesHint
                };
                d.aria_description(self.locale.label(hint))
            })
            .on_action(cx.listener(move |this, _: &ChooseSetting, w, c| {
                if let Some((index, (handle, intent))) = painted
                    .iter()
                    .enumerate()
                    .find(|(_, (handle, _))| handle.is_focused(w))
                {
                    this.choose_workspace_control(index, handle, intent.as_ref(), w, c);
                }
            }))
            .when(page == Page::Manager, |d| {
                let origin = state.controls[0].clone();
                d.on_key_down(cx.listener(move |s, e, w, c| s.manager_key(&origin, e, w, c)))
            })
            .when(
                matches!(page, Page::Welcome | Page::Resources | Page::Templates),
                |d| {
                    let origin = state.controls[0].clone();
                    d.aria_keyshortcuts("Home End Up Down PageUp PageDown")
                        .capture_key_down(cx.listener(move |s, event, w, c| {
                            s.passive_workspace_edge(&origin, event, w, c)
                        }))
                },
            )
            .when_some(details_paint.cloned(), |d, paint| {
                let forward = paint.clone();
                let backward = paint.clone();
                d.on_action(cx.listener(move |s, _: &Tab, w, c| {
                    if s.cycle_starter_details_focus(&forward, false, w, c) {
                        c.stop_propagation();
                    } else {
                        c.propagate();
                    }
                }))
                .on_action(cx.listener(move |s, _: &BackTab, w, c| {
                    if s.cycle_starter_details_focus(&backward, true, w, c) {
                        c.stop_propagation();
                    } else {
                        c.propagate();
                    }
                }))
                .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                    let key = &event.keystroke;
                    if key.key == "i"
                        && key.modifiers
                            == (Modifiers {
                                control: true,
                                ..Default::default()
                            })
                        && s.starter_details_current(&paint, w)
                    {
                        if !event.is_held {
                            s.toggle_starter_details(&paint, w, c);
                        }
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }))
            })
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_ellipsis()
                                            .text_size(px(metrics::HEADING))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .when_some(find_result_count, |header, count| {
                                        let value = self.locale.quantity(count);
                                        let label = self.locale.label(if count == 1 {
                                            Msg::Source("matching workflow", "quy trình phù hợp")
                                        } else {
                                            Msg::Source("matching workflows", "quy trình phù hợp")
                                        });
                                        let full = format!("{value} {label}");
                                        header.child(
                                            div()
                                                .id("manager-find-result-count")
                                                .debug_selector(|| "manager-find-result-count".into())
                                                .role(gpui::Role::Status)
                                                .aria_label(full.clone())
                                                .tooltip(tip(theme, &full))
                                                .flex_none()
                                                .rounded(px(metrics::CONTROL_RADIUS))
                                                .px_1()
                                                .text_size(px(metrics::CAPTION))
                                                .text_color(rgb(theme.muted))
                                                .child(value),
                                        )
                                    }),
                            )
                            .when_some(details_paint.cloned(), |d, paint| {
                                let details = self.locale.label(TEMPLATE_DETAILS);
                                let dismiss = paint.clone();
                                d.child(
                                    button_base(theme, &paint)
                                        .debug_selector(move || details_selector.into())
                                        .track_focus(&paint)
                                        .aria_label(details)
                                        .aria_expanded(details_expanded)
                                        .aria_keyshortcuts(if details_expanded {
                                            "Enter Space Control+I Escape"
                                        } else {
                                            "Enter Space Control+I"
                                        })
                                        .key_context(TEMPLATE_DETAILS_KEY_CONTEXT)
                                        .capture_key_down(cx.listener(move |s, event, w, c| {
                                            s.dismiss_focused_starter_details(&dismiss, event, w, c);
                                        }))
                                        .tooltip(tip(theme, &format!("{details} · Ctrl+I")))
                                        .capture_any_mouse_down(|event, w, _| {
                                            if event.button == gpui::MouseButton::Left {
                                                w.prevent_default();
                                            }
                                        })
                                        .px_2()
                                        .border_color(rgb(theme.button_edge))
                                        .hover(move |d| d.bg(rgb(theme.hover)))
                                        .child(self.locale.label(TEMPLATE_DETAILS_SHORT))
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.toggle_starter_details(&paint, w, c);
                                        })),
                                )
                            })
                            .when(page == Page::Manager, |d| {
                                let origin = state.controls[0].clone();
                                let find = self.locale.label(FIND);
                                d.child(
                                    button_base(theme, "manager-find")
                                        .debug_selector(|| "manager-find".into())
                                        .aria_label(format!("{find} · Ctrl+F"))
                                        .aria_keyshortcuts("Control+F Alt+Home Alt+End")
                                        .tooltip(tip(theme, &format!("{find} · {}", self.locale.label(Msg::Source(
                                            "Alt+Home / Alt+End: first / last match",
                                            "Alt+Home / Alt+End: kết quả đầu / cuối",
                                        )))))
                                        .px_2()
                                        .border_color(rgb(theme.button_edge))
                                        .hover(move |d| d.bg(rgb(theme.hover)))
                                        .child(
                                            self.locale.label(Msg::Source(
                                                "Find · Ctrl+F",
                                                "Tìm · Ctrl+F",
                                            )),
                                        )
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.start_manager_search(&origin, w, c)
                                        })),
                                )
                            })
                            .when_some(manager_browse, |d, paint| {
                                d.child(self.manager_find_switch_button(FindSwitch::Browse, paint, theme, cx))
                            })
                            .when_some(create, |d, index| {
                                let paint = state.controls[index].clone();
                                let row = &state.rows[index];
                                d.child(
                                    button_base(theme, &paint)
                                        .debug_selector(|| "manager-create-workflow".into())
                                        .track_focus(&paint)
                                        .aria_label(row.label.clone())
                                        .tooltip(tip(theme, &row.detail))
                                        .px_2()
                                        .bg(rgb(PRIMARY))
                                        .text_color(rgb(PRIMARY_TEXT))
                                        .hover(|d| d.bg(rgb(PRIMARY_HOVER)))
                                        .child(row.label.clone())
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.choose_workspace_control(
                                                index,
                                                &paint,
                                                Some(&Intent::Example(Example::Blank)),
                                                w,
                                                c,
                                            )
                                        })),
                                )
                            }),
                    )
                    .when_some(current_manager.and_then(|v| v.history_warning), |d, reason| {
                        let warning = self.locale.label(match reason {
                            Access::Corrupt => Msg::Source("Recent history is damaged. Changes are session-only.", "Lịch sử mở bị hỏng. Thay đổi chỉ lưu trong phiên này."),
                            Access::Unsupported => Msg::Source("Recent history uses an unsupported format. Changes are session-only.", "Định dạng lịch sử mở chưa được hỗ trợ. Thay đổi chỉ lưu trong phiên này."),
                            _ => Msg::Source("Some recent workflows could not be saved on this device.", "Không thể lưu một số mục gần đây trên thiết bị này."),
                        });
                        d.child(div().id("manager-history-warning")
                            .debug_selector(|| "manager-history-warning".into())
                            .role(gpui::Role::Alert).aria_label(warning)
                            .text_color(rgb(theme.warning)).child(warning))
                    })
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .text_color(rgb(theme.muted))
                                .child(self.locale.label(hint)),
                        )
                    }),
            )
            .child(
                div()
                    .id("workspace-items")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .children(workspace_rows.map(|(i, item)| {
                        if i == 0
                            && let Some(search) = search
                        {
                            return div()
                                .id("manager-query")
                                .debug_selector(|| "manager-query".into())
                                .key_context("ManagerQuery")
                                .flex_none()
                                .child(search.input.clone())
                                .when(state.rows.len() == 1, |d| {
                                    let message = self.locale.label(NO_MATCH);
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .id("manager-no-matches")
                                                    .role(gpui::Role::Status)
                                                    .aria_label(message)
                                                    .debug_selector(|| "manager-no-matches".into())
                                                    .py_2()
                                                    .text_color(rgb(theme.muted))
                                                    .child(message),
                                            )
                                            .when_some(self.manager_find_clear_offer(cx), |row, (search, paint)| {
                                                let expected = search.query.clone();
                                                let paint = paint.clone();
                                                let label = self.locale.label(Msg::Source("Clear search", "Xóa nội dung tìm kiếm"));
                                                let id = ElementId::from((ElementId::from(&paint), "manager-find-clear".to_owned()));
                                                row.child(
                                                    super::button(theme, id)
                                                        .debug_selector(|| "manager-find-clear".into())
                                                        .tab_stop(false)
                                                        .aria_label(label)
                                                        .aria_keyshortcuts("Control+Shift+Backspace")
                                                        .tooltip(tip(theme, &format!("{label} · Ctrl+Shift+Backspace")))
                                                        .px_2()
                                                        .child(label)
                                                        .on_click(cx.listener(move |s, _, w, c| {
                                                            if s.clear_manager_find(&expected, &paint, w, c) {
                                                                w.prevent_default();
                                                                c.stop_propagation();
                                                            }
                                                        })),
                                                )
                                            }),
                                    )
                                })
                                .into_any_element();
                        }
                        let painted = state.controls[i].clone();
                        let intent = item.intent.clone();
                        let mut summary = format!("{} · {}", item.label, item.detail);
                        let template_structure = match &intent {
                            Intent::Example(example) if details_expanded => {
                                Some(self.template_structure(*example))
                            }
                            _ => None,
                        };
                        if let Some((structure, declarations)) = &template_structure {
                            summary.push_str(" · ");
                            summary.push_str(structure);
                            if !declarations.is_empty() {
                                summary.push_str(" · ");
                                summary.push_str(self.locale.label(TEMPLATE_DECLARED_INTERFACE));
                                for declaration in declarations {
                                    summary.push_str(" · ");
                                    summary.push_str(declaration);
                                }
                            }
                        }
                        // Use the complete live visit snapshot, not the filtered rows.
                        // The caption does not participate in targeting or searching.
                        let recent_folder = match (&intent, current_manager) {
                            (Intent::Recent(path), Some(view)) => {
                                duplicate_recent_folder(path, &view.recent)
                            }
                            _ => None,
                        }
                        .map(|folder| {
                            let caption = format!("{}: {folder}", self.locale.label(RECENT_FOLDER));
                            summary.push_str(" · ");
                            summary.push_str(&caption);
                            caption
                        });
                        let recent_meta = match &intent {
                            Intent::Recent(path) => {
                                let caption = self.recent_history.caption(path, self.locale);
                                summary.push_str(&format!(" · {caption}"));
                                Some((caption, self.recent_history.missing.contains(path)))
                            }
                            _ => None,
                        };
                        let active_folder = current_manager
                            .filter(|_| intent == Intent::Close)
                            .and_then(|view| {
                                let path = view.current.as_deref()?;
                                let folder = duplicate_recent_folder(path, &view.recent)?;
                                summary.push_str(&format!(" · {}", path.display()));
                                Some(format!("{}: {folder}", self.locale.label(RECENT_FOLDER)))
                            });
                        let identity = item.find_identity.as_ref().map(|identity| {
                            let name = identity.authored_name.as_ref().map(|name| {
                                format!("{}: {name}", self.locale.label(AUTHORED_WORKFLOW_NAME))
                            });
                            let id = format!("{}: {}", self.locale.label(WORKFLOW_ID), identity.id);
                            (name, id)
                        });
                        let mut accessible = summary.clone();
                        if let Some((name, id)) = &identity {
                            if let Some(name) = name {
                                accessible.push_str(" · ");
                                accessible.push_str(name);
                            }
                            accessible.push_str(" · ");
                            accessible.push_str(id);
                        }
                        let recent = matches!(&intent, Intent::Recent(_));
                        let locate = (recent && manager_locate)
                            .then(|| self.locale.label(MANAGER_LOCATE_RECENT));
                        if let Some(locate) = locate {
                            summary.push_str(" · ");
                            summary.push_str(locate);
                        }
                        let failed = matches!(&intent, Intent::Recent(path) if Some(path.as_path()) == failed_recent);
                        let id = if (page == Page::Manager && recent) || identity.is_some() {
                            gpui::ElementId::from(&painted)
                        } else {
                            gpui::ElementId::from(("workspace-row", i))
                        };
                        let clear = current_manager.is_some_and(|v| !v.recent.is_empty()) && intent == Intent::Open;
                        let missing = failed || recent_meta.as_ref().is_some_and(|(_, missing)| *missing);
                        let row = button_base(theme, id)
                            .debug_selector(move || format!("workspace-row-{i}"))
                            .track_focus(&state.controls[i])
                            .tooltip(tip(theme, &summary))
                            .aria_label(accessible)
                            .when_some(locate, |row, hint| {
                                row.aria_description(hint)
                            })
                            .when(
                                page == Page::Manager
                                    && matches!(&intent, Intent::Close | Intent::Recent(_)),
                                |row| {
                                    row.aria_keyshortcuts(if locate.is_some() {
                                        "Control+Shift+L Alt+Home Alt+End PageUp PageDown"
                                    } else if search.is_some() {
                                        "Alt+Home Alt+End PageUp PageDown"
                                    } else {
                                        "Home End PageUp PageDown"
                                    })
                                },
                            )
                            .w_full()
                            .h(gpui::auto())
                            .px_3()
                            .py_2()
                            .when(page == Page::Resources && self.home.is_some(), |d| d.py_1())
                            .border_color(rgb(theme.border))
                            .when(page == Page::Manager && intent == Intent::Open, |d| {
                                d.bg(rgb(theme.selection)).border_color(rgb(theme.accent))
                            })
                            .when(page == Page::Manager && matches!(intent, Intent::Settings | Intent::Welcome | Intent::Resources | Intent::About), |d| {
                                d.bg(rgb(theme.panel)).when(intent == Intent::Settings, |d| d.mt_2())
                            })
                            .hover(move |d| d.bg(rgb(theme.hover)))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .when(page == Page::Manager, |d| d.text_ellipsis())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(item.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .text_color(rgb(theme.muted))
                                            .when(matches!(item.intent, Intent::Recent(_)), |d| {
                                                d.text_ellipsis()
                                            })
                                            .when(recent_folder.is_some(), |d| {
                                                d.debug_selector(move || format!("manager-recent-folder-{i}"))
                                            })
                                            .child(recent_folder.unwrap_or_else(|| match &intent {
                                                Intent::Recent(path) => format!("{}: {}", self.locale.label(RECENT_FOLDER), path.parent().unwrap_or(Path::new("")).display()),
                                                _ => item.detail.clone(),
                                            })),
                                    )
                                    .when_some(recent_meta, |d, (caption, missing)| {
                                        d.child(div().debug_selector(move || format!("manager-recent-time-{i}"))
                                            .w_full().text_ellipsis().text_size(px(metrics::CAPTION))
                                            .text_color(rgb(if missing { theme.warning } else { theme.muted }))
                                            .child(caption))
                                    }
                                    )
                                    .when_some(active_folder, |d, caption| {
                                        d.child(
                                            div()
                                                .debug_selector(move || format!("manager-active-folder-{i}"))
                                                .w_full()
                                                .text_ellipsis()
                                                .text_color(rgb(theme.muted))
                                                .child(caption),
                                        )
                                    })
                                    .when_some(template_structure, |body, (structure, declarations)| {
                                        body.child(
                                            div()
                                                .debug_selector(move || format!("template-structure-{i}"))
                                                .w_full()
                                                .text_size(px(metrics::CAPTION))
                                                .text_color(rgb(theme.muted))
                                                .child(structure),
                                        )
                                        .when(!declarations.is_empty(), |body| {
                                            body.child(
                                                div()
                                                    .debug_selector(move || format!("template-interface-{i}"))
                                                    .min_w_0()
                                                    .w_full()
                                                    .flex()
                                                    .flex_col()
                                                    .text_size(px(metrics::CAPTION))
                                                    .text_color(rgb(theme.muted))
                                                    .child(self.locale.label(TEMPLATE_DECLARED_INTERFACE))
                                                    .children(declarations.into_iter().map(|line| {
                                                        div().min_w_0().w_full().text_ellipsis().child(line)
                                                    })),
                                            )
                                        })
                                    })
                                    .when(failed, |body| {
                                        let message = self.locale.label(FAILED_RECENT);
                                        body.child(
                                            div()
                                                .id("manager-recent-open-error")
                                                .debug_selector(|| "manager-recent-open-error".into())
                                                .role(gpui::Role::Alert)
                                                .text_color(rgb(theme.danger))
                                                .child(message),
                                        )
                                    })
                                    .when(intent == Intent::Open && explicit_open_error == Some(i), |body| {
                                        let message = self.locale.label(Msg::Source(
                                            "Could not open the selected workflow. Choose another file.",
                                            "Không thể mở quy trình đã chọn. Hãy chọn tệp khác.",
                                        ));
                                        body.child(
                                            div()
                                                .id("manager-explicit-open-error")
                                                .debug_selector(|| "manager-explicit-open-error".into())
                                                .role(gpui::Role::Alert)
                                                .aria_label(message)
                                                .text_color(rgb(theme.danger))
                                                .child(message),
                                        )
                                    })
                                    .when(failed && save_as_occupied, |body| {
                                        let message = self.locale.label(Msg::SaveExists);
                                        body.child(
                                            div()
                                                .id("manager-recent-save-as-error")
                                                .debug_selector(|| "manager-recent-save-as-error".into())
                                                .role(gpui::Role::Alert)
                                                .aria_label(message)
                                                .text_color(rgb(theme.danger))
                                                .child(message),
                                        )
                                    })
                                    .when_some(
                                        if intent == Intent::Close { find_save_error.clone() } else { None },
                                        |body, message| body.child(
                                            div()
                                                .id("manager-save-error")
                                                .debug_selector(|| "manager-save-error".into())
                                                .role(gpui::Role::Alert)
                                                .aria_label(message.clone())
                                                .text_color(rgb(theme.danger))
                                                .child(message),
                                        ),
                                    )
                                    .when_some(identity, |body, (name, id)| {
                                        body.when_some(name, |body, name| {
                                            body.child(
                                                div()
                                                    .debug_selector(|| {
                                                        "manager-active-authored-name".into()
                                                    })
                                                    .w_full()
                                                    .text_ellipsis()
                                                    .text_size(px(metrics::CAPTION))
                                                    .text_color(rgb(theme.muted))
                                                    .child(name),
                                            )
                                        })
                                        .child(
                                            div()
                                                .debug_selector(|| {
                                                    "manager-active-workflow-id".into()
                                                })
                                                .w_full()
                                                .text_ellipsis()
                                                .text_size(px(metrics::CAPTION))
                                                .text_color(rgb(theme.muted))
                                                .child(id),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.choose_workspace_control(i, &painted, Some(&intent), w, c)
                            }));
                        // Keep one scroll item per focus target, even when Home omits
                        // Commands and Manager. Headings never enter the tab order.
                        if page == Page::Resources {
                            let heading = match item.intent {
                                Intent::Example(Example::Review) => Some(Msg::Source("Open an example", "Mở quy trình mẫu")),
                                Intent::Commands => Some(Msg::Source("Commands and settings", "Lệnh và cài đặt")),
                                Intent::Settings if self.home.is_some() => Some(Msg::Source("Customize Studio", "Tùy chỉnh Studio")),
                                Intent::About => Some(Msg::Source("About and navigation", "Thông tin và điều hướng")),
                                _ => None,
                            };
                            if let Some(heading) = heading {
                                let label = self.locale.label(heading);
                                return div().flex_none().w_full()
                                    .child(div().id(("resource-heading", i))
                                        .role(gpui::Role::Heading).aria_label(label)
                                        .when(i > 0, |d| d.mt_2())
                                        .mb_1().px_1().font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.ink)).child(label))
                                    .child(row).into_any_element();
                            }
                        }
                        if !recent && !clear { return row.into_any_element(); }
                        let button = |action| self.recent_button(action, state.controls[i].clone(), i, theme, cx);
                        div().id(("manager-actions", i)).w_full().flex().flex_none().items_center().gap_2()
                            .child(row.flex_1().min_w_0())
                            .child(div().flex().flex_col().gap_1().flex_none()
                                .when(locate.is_some(), |d| d.child(button(RecentAction::ShowInBrowse)))
                                .when(missing, |d| d.child(button(RecentAction::Locate)))
                                .child(button(if clear {RecentAction::Clear} else {RecentAction::Remove})))
                            .into_any_element()
                    })),
            )
            .child(
                crate::ui::dialog::footer()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .when_some(manager_resume, |footer, paint| {
                        footer.flex_wrap().child(self.manager_find_switch_button(FindSwitch::Resume, paint, theme, cx))
                    })
                    .when_some(manager_return_designer, |footer, paint| {
                        let label = self.locale.label(MANAGER_RETURN_DESIGNER);
                        let hint = format!("{label} · Alt+E");
                        let id = gpui::ElementId::from((gpui::ElementId::from(&paint), "manager-return-to-designer"));
                        footer.flex_wrap().child(
                            button_base(theme, id)
                                .debug_selector(|| "manager-return-to-designer".into())
                                .tab_stop(false)
                                .aria_label(label)
                                .aria_keyshortcuts("Alt+E")
                                .tooltip(tip(theme, &hint))
                                .px_3()
                                .border_color(rgb(theme.button_edge))
                                .hover(move |d| d.bg(rgb(theme.hover)))
                                .capture_any_mouse_down(|event, w, _| {
                                    if event.button == gpui::MouseButton::Left {
                                        w.prevent_default();
                                    }
                                })
                                .child(self.locale.label(MANAGER_DESIGNER_SHORT))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.return_from_manager_to_designer(&paint, w, c);
                                })),
                        )
                    })
                    .when_some(manager_browse_save, |footer, paint| {
                        let label = self.locale.label(Msg::SaveWorkflow);
                        let hint = format!("{label} · Alt+S");
                        let id = gpui::ElementId::from((
                            gpui::ElementId::from(&paint), "manager-browse-save"
                        ));
                        footer.flex_wrap().child(
                            button_base(theme, id)
                                .debug_selector(|| "manager-browse-save".into())
                                .tab_stop(false)
                                .aria_label(label)
                                .aria_keyshortcuts("Alt+S")
                                .tooltip(tip(theme, &hint))
                                .px_3()
                                .border_color(rgb(theme.button_edge))
                                .hover(move |d| d.bg(rgb(theme.hover)))
                                .capture_any_mouse_down(|event, w, _| {
                                    if event.button == gpui::MouseButton::Left {
                                        w.prevent_default();
                                    }
                                })
                                .child(self.locale.label(Msg::Source("Save", "Lưu")))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.save_manager_find_existing(&paint, w, c);
                                })),
                        )
                    })
                    .when_some(find_save, |d, paint| {
                        let (title, label, selector) = match find_save_mode {
                            FindSave::InPlace => (
                                Msg::SaveWorkflow, Msg::Source("Save", "Lưu"), "manager-find-save",
                            ),
                            FindSave::ChoosePath => (Msg::SaveAs, Msg::SaveAs, "manager-find-save-as"),
                        };
                        let title = self.locale.label(title);
                        let label = self.locale.label(label);
                        d.flex_wrap().child(
                            button_base(theme, &paint)
                                .debug_selector(move || selector.into())
                                .track_focus(&paint)
                                .tab_stop(false)
                                .aria_label(title)
                                .aria_keyshortcuts("Alt+S")
                                .tooltip(tip(theme, &format!("{title} · Alt+S")))
                                .px_3()
                                .border_color(rgb(theme.button_edge))
                                .hover(move |d| d.bg(rgb(theme.hover)))
                                .capture_any_mouse_down(|event, w, _| {
                                    if event.button == gpui::MouseButton::Left {
                                        w.prevent_default();
                                    }
                                })
                                .child(format!("{label} · Alt+S"))
                                .on_click(cx.listener(move |this, _, w, c| {
                                    match find_save_mode {
                                        FindSave::InPlace => this.save_manager_find_existing(&paint, w, c),
                                        FindSave::ChoosePath => this.save_manager_find_as(&paint, w, c),
                                    }
                                })),
                        )
                    })
                    .when_some(find_open, |d, paint| {
                        let label = self.locale.label(FIND_OPEN);
                        let hint = format!("{label} · Ctrl+Shift+O");
                        d.flex_wrap().child(
                            button_base(theme, &paint)
                                .debug_selector(|| "manager-find-open".into())
                                .track_focus(&paint)
                                .tab_stop(false)
                                .aria_label(label)
                                .aria_keyshortcuts("Control+Shift+O")
                                .tooltip(tip(theme, &hint))
                                .px_3()
                                .border_color(rgb(theme.button_edge))
                                .hover(move |d| d.bg(rgb(theme.hover)))
                                .capture_any_mouse_down(|event, w, _| {
                                    if event.button == gpui::MouseButton::Left {
                                        w.prevent_default();
                                    }
                                })
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.open_manager_find_file(&paint, w, c);
                                })),
                        )
                    })
                    .when(back == Some(WorkspaceBackTarget::Operations), |d| {
                        d.flex_wrap()
                    })
                    .when_some(back, |d, to| {
                        d.child(self.workspace_back_control(
                            to,
                            &state.controls[last - 1],
                            keyboard_back.is_some(),
                            theme,
                            cx,
                        ))
                    })
                    .child(
                        button_base(theme, self.workspace_footer_paint("workspace-close", &close_focus))
                            .debug_selector(|| "workspace-close".into())
                            .track_focus(&state.controls[last])
                            .aria_label(close)
                            .border_color(rgb(theme.button_edge))
                            .px_4()
                            .hover(move |d| d.bg(rgb(theme.hover)))
                            .child(close)
                            .on_click(cx.listener(move |this, _, w, c| {
                                if Rc::ptr_eq(&close_session, &this.document_session) {
                                    this.choose_workspace_control(last, &close_focus, None, w, c);
                                }
                            })),
                    ),
            )
    }
}
