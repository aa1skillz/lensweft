// The panel and the contextual picker share the same bounded catalog projection.
use super::*;
use crate::catalog::{Msg, fold_search};
pub(super) use families::Families;
use std::hash::{Hash, Hasher};

#[path = "library/families.rs"]
mod families;
#[path = "library/family_navigation.rs"]
mod family_navigation;
#[path = "library/icons.rs"]
pub(super) mod icons;
#[path = "library/live_status.rs"]
mod live_status;
#[path = "library/run_support.rs"]
mod run_support;
pub(super) use run_support::{RunSupport, runs_action};

#[path = "library/discovery.rs"]
mod discovery;
pub(super) use discovery::*;

/// Preserve the original selector when only one profile has a row.
pub(super) fn row_selector(prefix: &str, entry: &Entry) -> String {
    if entry.version > 1 && crate::catalog::registered_entry(entry.id, 1).is_some() {
        format!("{prefix}-{}@{}", entry.id, entry.version)
    } else {
        format!("{prefix}-{}", entry.id)
    }
}

/// Library, search, Steps, Flowchart and Properties all resolve here. R3 owns
/// the semantic name; neither a title nor workflow data is an asset path.
pub(super) fn library_icon(entry: &Entry) -> Icon {
    if entry.is_loop() {
        return Icon::Refresh;
    }
    if let Some(icon) = icons::glyph(entry.id) {
        return icon;
    }
    lensweft_catalog::resolve(entry.id, Some(entry.version))
        .ok()
        .and_then(|item| semantic_icon(item.icon))
        .unwrap_or(Icon::Actions)
}

/// The one map from an R3 catalog icon name to its bundled 16 DIP mask.
fn semantic_icon(name: &str) -> Option<Icon> {
    Some(match name {
        "archive" => Icon::ZipArchive,
        "arrow-left" => Icon::Back,
        "arrow-right" => Icon::Right,
        "bell" => Icon::NotificationBell,
        "calendar" => Icon::Calendar,
        "calendar-add" => Icon::CalendarAdd,
        "clipboard-read" => Icon::ClipboardRead,
        "clipboard-write" => Icon::ClipboardWrite,
        "clock" => Icon::Clock,
        "close" => Icon::Close,
        "copy" => Icon::CopyFile,
        "edit" => Icon::FileWriteText,
        "export" => Icon::PdfExport,
        "file" => Icon::ChooseFile,
        "file-check" => Icon::FileCheck,
        "file-new" => Icon::ExcelCreateFile,
        "file-text" => Icon::File,
        "folder-list" => Icon::ListFolder,
        "folder-move" => Icon::MoveFile,
        "folder-new" => Icon::CreateFolder,
        "form" => Icon::RequestInputForm,
        "globe" => Icon::Globe,
        "hash" => Icon::Hash,
        "hourglass" => Icon::Hourglass,
        "info" => Icon::Info,
        "json" => Icon::Json,
        "lookup" => Icon::Lookup,
        "map-columns" => Icon::MapColumns,
        "merge" => Icon::PdfMerge,
        "message" => Icon::ConfirmationMessage,
        "range" => Icon::ExcelReadRange,
        "refresh" => Icon::Refresh,
        "regex" => Icon::Regex,
        "rename" => Icon::RenameFile,
        "replace" => Icon::Replace,
        "resources" => Icon::ChooseFolder,
        "settings" => Icon::EnvironmentSettings,
        "split" => Icon::Split,
        "spreadsheet" => Icon::Spreadsheet,
        "table" => Icon::Table,
        "terminal" => Icon::Log,
        "text" => Icon::FormatText,
        "trim" => Icon::Trim,
        "user" => Icon::SystemSession,
        "validate" => Icon::Validate,
        "variable" => Icon::Variable,
        "warning" => Icon::Warning,
        _ => return None,
    })
}

struct LibraryDrag {
    entry: &'static Entry,
    workflow: lensweft_editor::Id,
    revision: u64,
}

struct DragPreview(Theme, Locale, &'static Entry);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.0;
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(metrics::ROW_COMFORTABLE))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(library_icon(self.2).glyph(theme.accent))
            .child(self.1.label(self.2.title))
    }
}

fn family_entries(entries: &[&Entry]) -> Vec<(crate::catalog::Group, usize)> {
    family_navigation::starts(
        entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.can_insert().then_some((entry.group, index))),
    )
}

/// Offer an explicit scope change only for a real catalog family and a leaf
/// which can be authored elsewhere. No generic fuzzy reset or automatic Add.
fn broader_library_query(locale: Locale, query: &str) -> Option<&str> {
    let (scope, leaf) = query.rsplit_once('/')?;
    let scope = fold_search(scope.trim());
    let leaf = leaf.trim();
    if scope.is_empty() || leaf.is_empty() {
        return None;
    }
    let all = Filter {
        locale,
        group: None,
    };
    let family = all
        .results("")
        .into_iter()
        .map(|entry| entry.group)
        .find(|group| {
            [Locale::En, Locale::Vi]
                .into_iter()
                .any(|lang| fold_search(lang.label(group.labels())) == scope)
        })?;
    if !all.results(query).is_empty()
        || !(Filter {
            locale,
            group: Some(family),
        })
        .results(leaf)
        .is_empty()
    {
        return None;
    }
    all.results(leaf)
        .into_iter()
        .any(|entry| entry.can_insert())
        .then_some(leaf)
}

// The ClearQuery route is the pure counterpart of B22's empty search
// action. Keep B45's more useful family recovery when it can retain terms.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyLibraryAction {
    WidenFamily,
    AllFamilies,
    ClearQuery,
    ShowViewOnly,
}

impl EmptyLibraryAction {
    fn for_query(locale: Locale, query: &str) -> Option<(Self, &str)> {
        let filter = Filter {
            locale,
            group: None,
        };
        if query.trim().is_empty() || !filter.results(query).is_empty() {
            return None;
        }
        Some(
            broader_library_query(locale, query)
                .map_or((Self::ClearQuery, ""), |leaf| (Self::WidenFamily, leaf)),
        )
    }

    fn label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::WidenFamily | Self::AllFamilies => {
                Msg::Source("Search all families", "Tìm trong mọi nhóm")
            }
            Self::ClearQuery => Msg::Source("Clear search", "Xóa nội dung tìm kiếm"),
            Self::ShowViewOnly => Msg::Source("Show view-only", "Hiện mục chỉ xem"),
        })
    }

    fn selector(self) -> &'static str {
        match self {
            Self::WidenFamily => "library-widen-search",
            Self::AllFamilies => "library-all-families",
            Self::ClearQuery => "library-clear-search",
            Self::ShowViewOnly => "library-show-view-only",
        }
    }
}

struct LibraryRecovery {
    action: EmptyLibraryAction,
    original: String,
    replacement: String,
    owner: LibraryRecoveryOwner,
    search: FocusHandle,
    locale: Locale,
}

enum LibraryRecoveryOwner {
    Authoring(DraftPin),
    ReadOnly(Rc<()>),
}

impl LibraryRecoveryOwner {
    fn capture(studio: &Studio) -> Option<Self> {
        if let Some(draft) = DraftPin::current(studio) {
            Some(Self::Authoring(draft))
        } else if matches!(studio.document, Document::ReadOnly { .. }) {
            Some(Self::ReadOnly(studio.document_session.clone()))
        } else {
            None
        }
    }

    fn current(&self, studio: &Studio) -> bool {
        match self {
            Self::Authoring(pin) => pin.matches(studio),
            Self::ReadOnly(session) => {
                matches!(studio.document, Document::ReadOnly { .. })
                    && Rc::ptr_eq(session, &studio.document_session)
            }
        }
    }

    fn hash(&self, key: &mut impl std::hash::Hasher) {
        match self {
            Self::Authoring(pin) => {
                false.hash(key);
                Rc::as_ptr(&pin.session).hash(key);
                pin.revision.hash(key);
            }
            Self::ReadOnly(session) => {
                true.hash(key);
                Rc::as_ptr(session).hash(key);
            }
        }
    }
}

impl LibraryRecovery {
    fn new(studio: &Studio, cx: &App) -> Option<Self> {
        let original = studio.library_search.value(cx);
        let (action, replacement) = Self::offer(studio, cx)?;
        Some(Self {
            action,
            original: original.to_owned(),
            replacement: replacement.to_owned(),
            owner: LibraryRecoveryOwner::capture(studio)?,
            search: studio.library_search.focus_handle(cx),
            locale: studio.locale,
        })
    }

    fn offer<'a>(studio: &Studio, cx: &'a App) -> Option<(EmptyLibraryAction, &'a str)> {
        let query = studio.library_search.value(cx);
        // The family choice hides these matches, so undo that choice first.
        if studio.library_family().is_some()
            && studio.library_results(cx).is_empty()
            && (Filter {
                locale: studio.locale,
                group: None,
            })
            .results(query)
            .iter()
            .any(|entry| studio.library_shows(entry, cx))
        {
            return Some((EmptyLibraryAction::AllFamilies, query));
        }
        if (studio.library_authoring_filter() || studio.library_runs_only(cx))
            && !query.trim().is_empty()
            && studio.library_results(cx).is_empty()
            && !studio.library_catalog_results(cx).is_empty()
        {
            return Some((EmptyLibraryAction::ShowViewOnly, query));
        }
        EmptyLibraryAction::for_query(studio.locale, query)
    }

    fn button_id(&self) -> ElementId {
        // A held pointer on an older search or draft cannot rebase onto a
        // newly painted recovery choice in the same location.
        let mut key = std::hash::DefaultHasher::new();
        self.original.hash(&mut key);
        self.owner.hash(&mut key);
        (self.action.selector(), key.finish()).into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryToggle {
    Runs,
    CanAdd,
}

impl LibraryToggle {
    fn focus(self, studio: &Studio) -> &FocusHandle {
        match self {
            Self::Runs => &studio.library_runnable_focus,
            Self::CanAdd => &studio.library_authorable_focus,
        }
    }

    fn change(self, studio: &mut Studio, on: bool, w: &mut Window, c: &mut Context<Studio>) {
        match self {
            Self::Runs => studio.change_library_runnable_visibility(on, w, c),
            Self::CanAdd => studio.change_library_authoring_visibility(on, w, c),
        }
    }
}

struct LibraryFamilyFocus {
    pin: DraftPin,
    search: FocusHandle,
    query: String,
    locale: Locale,
    authorable_only: bool,
    runnable_only: bool,
    entry: &'static Entry,
}

struct LibraryQueryFields {
    entry: &'static Entry,
    draft: DraftPin,
    target: Target,
    search: FocusHandle,
    query: String,
    locale: Locale,
    authorable_only: bool,
    runnable_only: bool,
}

impl Studio {
    fn library_catalog_results(&self, cx: &App) -> Vec<&'static Entry> {
        Filter {
            locale: self.locale,
            group: self.library_family(),
        }
        .results(self.library_search.value(cx))
    }

    fn library_authoring_filter(&self) -> bool {
        self.library_authorable_only && self.document.editable().is_some()
    }

    // Only the untouched browse view narrows automatically. A typed query or
    // a family selection broadens it without rewriting the live search.
    fn library_runs_only(&self, cx: &App) -> bool {
        self.library_runs.unwrap_or_else(|| {
            self.document.editable().is_some()
                && !self.library_authoring_filter()
                && self.library_can_fold(cx)
        })
    }

    pub(super) fn library_results(&self, cx: &App) -> Vec<&'static Entry> {
        let mut entries = self.library_catalog_results(cx);
        entries.retain(|entry| self.library_shows(entry, cx));
        if self.library_runs_only(cx) && self.library_can_fold(cx) {
            entries.sort_by_key(|entry| browse_rank(entry));
        }
        entries
    }

    /// The two filters above the list. Neither lets anything run.
    fn library_shows(&self, entry: &Entry, cx: &App) -> bool {
        (!self.library_authoring_filter() || entry.can_insert())
            && (!self.library_runs_only(cx) || (entry.can_insert() && RunSupport::of(entry).runs()))
    }

    fn change_library_runnable_visibility(
        &mut self,
        from: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.library_key_navigation_current(window, cx)
            || !self.library_runnable_focus.is_rendered(window)
            || self.library_runs_only(cx) != from
        {
            return;
        }
        self.library_runs = Some(!from);
        self.library_authorable_only = false;
        self.library_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.library_runnable_focus, cx);
        cx.notify();
    }

    fn change_library_authoring_visibility(
        &mut self,
        from: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.library_key_navigation_current(window, cx)
            || !self.library_authorable_focus.is_rendered(window)
            || self.library_authorable_only != from
        {
            return;
        }
        self.library_authorable_only = !from;
        self.library_runs = Some(false);
        self.library_scroll.set_offset(point(px(0.), px(0.)));
        // Keep the control focused so repeated activation cannot pick a result.
        // The exact live Hero Search and its selection are never changed.
        window.focus(&self.library_authorable_focus, cx);
        cx.notify();
    }

    // Headings and view-only entries take up scroll slots, but neither
    // participates in keyboard traversal. Always use the current filter.
    fn library_stops(&self, cx: &App) -> impl Iterator<Item = (usize, &FocusHandle)> {
        self.library_stop_list(None, cx)
            .into_iter()
            .map(|(slot, _, focus)| (slot, focus))
    }

    /// The stops as keyboard movement sees them: a heading that holds focus
    /// counts even when its family is open, so movement can leave it.
    pub(super) fn library_key_stops(
        &self,
        window: &Window,
        cx: &App,
    ) -> Vec<(usize, crate::catalog::Group, &FocusHandle)> {
        self.library_stop_list(self.library_families.focused(window), cx)
    }

    fn library_stop_list(
        &self,
        focused: Option<crate::catalog::Group>,
        cx: &App,
    ) -> Vec<(usize, crate::catalog::Group, &FocusHandle)> {
        let mut stops = Vec::new();
        let mut group = None;
        let mut folded = false;
        let mut slot = 0;
        for entry in self.library_results(cx) {
            if group != Some(entry.group) {
                group = Some(entry.group);
                folded = self.library_folded(entry.group, cx);
                if folded || focused == group {
                    // A folded heading stands in for its hidden rows.
                    stops.push((
                        slot,
                        entry.group,
                        self.library_families.heading(entry.group),
                    ));
                }
                slot += 1;
            }
            if !folded {
                if let Some(row) = self.library_rows.get(&(entry.id, entry.version)) {
                    stops.push((slot, entry.group, row));
                }
                slot += 1;
            }
        }
        stops
    }

    pub(super) fn reveal_only_compact_library_match(&self, window: &Window, cx: &App) {
        if crate::workbench::Band::of(super::adaptive::viewport(window).0)
            != crate::workbench::Band::Single
            || !self.library_key_navigation_current(window, cx)
            || self.library_search.value(cx).trim().is_empty()
        {
            return;
        }
        let search = self.library_search.focus_handle(cx);
        if !search.is_focused(window) || !search.is_rendered(window) {
            return;
        }
        let entries = self.library_results(cx);
        let [entry] = entries.as_slice() else {
            return;
        };
        if entry.can_insert()
            && let Some((slot, _)) = self.library_stops(cx).next()
        {
            // GPUI resolves the slot against new bounds in prepaint, revealing
            // the complete result without taking focus from Hero Search.
            self.library_scroll.scroll_to_item(slot);
        }
    }

    // Reveal only on navigation or resize. A normal render must not undo
    // pointer scrolling or move keyboard focus out of another control.
    pub(super) fn reveal_library_focus(&self, window: &Window, cx: &mut Context<Self>) {
        let slot = self
            .library_key_stops(window, cx)
            .into_iter()
            .find_map(|(slot, _, handle)| handle.is_focused(window).then_some(slot));
        if let Some(slot) = slot {
            self.library_scroll.scroll_to_item(slot);
            cx.notify();
        }
    }

    pub(super) fn move_library(&self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx)
            || self.outline
            || self.document.editable().is_none()
            || !self.show_panel(Panel::Actions, window)
        {
            return;
        }
        let search = self.library_search.focus_handle(cx);
        let mut rows = vec![(None, &search)];
        rows.extend(
            self.library_key_stops(window, cx)
                .into_iter()
                .map(|(slot, _, handle)| (Some(slot), handle)),
        );
        let Some(current) = rows
            .iter()
            .position(|(_, handle)| handle.is_focused(window))
        else {
            return;
        };
        let next = if backward {
            current + rows.len() - 1
        } else {
            current + 1
        };
        let (slot, handle) = rows[next % rows.len()];
        if let Some(slot) = slot {
            self.library_scroll.scroll_to_item(slot);
        }
        window.focus(handle, cx);
        cx.notify();
    }

    fn library_key_navigation_current(&self, window: &Window, cx: &App) -> bool {
        self.document.editable().is_some() && self.library_search_navigation_current(window, cx)
    }

    fn library_search_navigation_current(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.blocked(cx)
            && (!self.outline || self.document.editable().is_none())
            && self.show_panel(Panel::Actions, window)
            && !self.library_search.is_composing(cx)
            && self.workbench.drag.is_none()
            && !cx.has_active_drag()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
    }

    fn recover_library_query(
        &mut self,
        recovery: &LibraryRecovery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let search = self.library_search.focus_handle(cx);
        if !self.library_search_navigation_current(window, cx)
            || !search.is_rendered(window)
            || search != recovery.search
            || self.locale != recovery.locale
            || !recovery.owner.current(self)
            || self.library_search.value(cx) != recovery.original.as_str()
            || LibraryRecovery::offer(self, cx)
                != Some((recovery.action, recovery.replacement.as_str()))
        {
            return false;
        }
        if recovery.action == EmptyLibraryAction::AllFamilies {
            self.show_all_library_families();
        } else if recovery.action == EmptyLibraryAction::ShowViewOnly {
            // This is a scope change, not an edit. The same Hero input keeps
            // its exact query and character selection.
            self.library_authorable_only = false;
            self.library_runs = None;
        } else if !self.library_search.replace_if_current(
            &recovery.original,
            &recovery.replacement,
            cx,
        ) {
            return false;
        }
        // Reveal the newly populated results without staging or inserting anything.
        self.library_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&search, cx);
        cx.notify();
        true
    }

    fn library_clear_control(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let query = self.library_search.value(cx);
        if query.is_empty()
            || self.library_search.is_composing(cx)
            || matches!(
                LibraryRecovery::offer(self, cx),
                Some((EmptyLibraryAction::ClearQuery, _))
            )
        {
            return None;
        }
        let owner = LibraryRecoveryOwner::capture(self)?;
        let search = self.library_search.focus_handle(cx);
        let locale = self.locale;
        let caption = EmptyLibraryAction::ClearQuery.label(locale);
        let mut key = std::hash::DefaultHasher::new();
        query.hash(&mut key);
        owner.hash(&mut key);
        let original = query.to_owned();
        Some(
            button(theme, ("library-clear-query", key.finish()))
                .debug_selector(|| "library-clear-query".into())
                .tab_stop(false)
                .aria_label(caption)
                .tooltip(super::commands::tip(theme, caption))
                .flex_none()
                .justify_center()
                .w(px(metrics::BUTTON))
                .child(Icon::Close.glyph(theme.muted))
                .on_click(cx.listener(move |s, _, w, c| {
                    if s.library_search_navigation_current(w, c)
                        && owner.current(s)
                        && s.locale == locale
                        && search == s.library_search.focus_handle(c)
                        && search.is_rendered(w)
                        && s.library_search.replace_if_current(&original, "", c)
                    {
                        s.library_scroll.set_offset(point(px(0.), px(0.)));
                        w.focus(&search, c);
                        w.prevent_default();
                        c.stop_propagation();
                        c.notify();
                    }
                })),
        )
    }

    fn library_recovery_control(
        &self,
        recovery: LibraryRecovery,
        reason: &'static str,
        compact_status: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = recovery.button_id();
        let selector = recovery.action.selector();
        let caption = recovery.action.label(self.locale);
        let painted = Rc::new(recovery);
        let keyboard = painted.clone();
        button(theme, id)
            .debug_selector(move || selector.into())
            .key_context("ActivateChoice")
            .aria_label(caption)
            .aria_description(reason)
            .px_1()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.accent))
            .when(compact_status, |control| {
                control
                    .max_w(gpui::relative(0.58))
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(caption))
            })
            .when(!compact_status, |control| control.child(caption))
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                s.recover_library_query(&keyboard, w, c);
            }))
            .on_click(cx.listener(move |s, _, w, c| {
                if s.recover_library_query(&painted, w, c)
                    && (matches!(
                        painted.action,
                        EmptyLibraryAction::ShowViewOnly | EmptyLibraryAction::AllFamilies
                    ) || matches!(painted.owner, LibraryRecoveryOwner::ReadOnly(_)))
                {
                    // This recovery removes its own button.
                    // Consume only the successful click so it cannot finish
                    // on an unrelated focus target under the retiring row.
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
    }

    fn return_to_library_query(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.library_key_navigation_current(window, cx) {
            return false;
        }
        let search = self.library_search.focus_handle(cx);
        if !search.is_rendered(window) || search.is_focused(window) {
            return false;
        }
        let scroll = &self.library_scroll;
        let viewport = scroll.bounds();
        let stops = self.library_key_stops(window, cx);
        let origin_is_current = stops.into_iter().any(|(slot, _, focus)| {
            focus.is_focused(window)
                && focus.is_rendered(window)
                && scroll.bounds_for_item(slot).is_some_and(|mut row| {
                    row.origin += scroll.offset();
                    viewport.size.width > px(0.)
                        && viewport.size.height > px(0.)
                        && row.size.width > px(0.)
                        && row.size.height > px(0.)
                        && row.intersects(&viewport)
                })
        });
        if !origin_is_current {
            return false;
        }
        // Keep the live Hero Input and its selection; a result's quick
        // return changes only focus, never the query or the scroll offset.
        window.focus(&search, cx);
        cx.notify();
        true
    }

    fn move_library_edge(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let last = match event.keystroke.key.as_str() {
            "home" => false,
            "end" => true,
            _ => return false,
        };
        if event.keystroke.modifiers.modified() || !self.library_key_navigation_current(window, cx)
        {
            return false;
        }
        let stops = self.library_key_stops(window, cx);
        let mut rows = stops.iter().map(|(_, _, focus)| *focus);
        if !rows
            .clone()
            .any(|row| row.is_focused(window) && row.is_rendered(window))
        {
            // Leave the live Hero Search input's Home/End and caret alone.
            return false;
        }
        let target = if last { rows.next_back() } else { rows.next() };
        if let Some(target) = target.filter(|row| row.is_rendered(window)) {
            if !event.is_held {
                window.focus(target, cx);
                self.reveal_library_focus(window, cx);
            }
            return true;
        }
        false
    }

    fn move_library_family(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backward = match event.keystroke.key.as_str() {
            "pageup" => true,
            "pagedown" => false,
            _ => return,
        };
        if event.keystroke.modifiers != gpui::Modifiers::control()
            || event.is_held
            || !self.library_key_navigation_current(window, cx)
        {
            return;
        }

        // Focus and the current projection are sampled together, synchronously.
        // No previously painted row or deferred event can retarget the move.
        let stops = self.library_key_stops(window, cx);
        let search = self.library_search.focus_handle(cx);
        let origin = if search.is_focused(window) && search.is_rendered(window) {
            None
        } else {
            let Some((_, group, _)) = stops
                .iter()
                .find(|(_, _, stop)| stop.is_focused(window) && stop.is_rendered(window))
            else {
                return;
            };
            Some(*group)
        };
        let families = family_navigation::starts(
            stops
                .iter()
                .enumerate()
                .map(|(index, (_, group, _))| (*group, index)),
        );
        let Some(index) = family_navigation::landing(&families, origin, backward) else {
            return;
        };
        let (slot, _, target) = stops[index];
        let viewport = self.library_scroll.bounds();
        if !target.is_rendered(window)
            || viewport.size.width <= px(0.)
            || viewport.size.height <= px(0.)
            || !self
                .library_scroll
                .bounds_for_item(slot)
                .is_some_and(|row| row.size.width > px(0.) && row.size.height > px(0.))
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        window.focus(target, cx);
        self.reveal_library_focus(window, cx);
    }

    pub(super) fn add_library_result(
        &mut self,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .library_results(cx)
            .into_iter()
            // Enter in Search never adds a row its folded family hides.
            .find(|e| e.can_insert() && !self.library_folded(e.group, cx))
        else {
            return;
        };
        self.add_library_entry(entry, revision, window, cx);
    }

    fn add_library_entry(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let target = draft.target_after_selection();
        self.configure_library_entry(entry, revision, target, window, cx);
    }

    pub(super) fn configure_library_entry(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.outline
            || !self.show_panel(Panel::Actions, window)
            || !self
                .library_results(cx)
                .iter()
                .any(|e| (e.id, e.version) == (entry.id, entry.version) && e.can_insert())
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if &target.slot.workflow != draft.document().id() {
            return;
        }
        let target = match draft.drop_target(target, revision) {
            Ok(target) => target,
            Err(message) => {
                self.set_status(message, true);
                cx.notify();
                return;
            }
        };
        let position = self.insertion_position(&target);
        // Both pointer and keyboard paths stage the existing form. Only Submit
        // dispatches InsertAction, after validation against the captured slot.
        self.open_picker(
            target,
            position,
            window.focused(cx),
            entry.uses_binding_form() || entry.is_loop(),
            window,
            cx,
        );
        if entry.uses_binding_form() {
            self.configure_bindings(entry, file_form::FormMode::Insert, window, cx);
            self.retain_refused_library_action(entry, cx);
        } else if entry.is_loop() {
            self.configure_loop(window, cx);
        }
    }

    fn retain_refused_library_action(&self, entry: &'static Entry, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_ref().filter(|picker| picker.error.is_some()) else {
            return;
        };
        let Phase::Search(search) = &picker.phase else {
            return;
        };
        // A refusal in the just-created Search may be retried, but it must
        // not silently offer another action when the user presses Enter.
        // Keep the Factory's actual message and the separate Library input.
        let matches = picker.filter.results(entry.id);
        if matches!(matches.as_slice(), [candidate] if std::ptr::eq(*candidate, entry))
            && search.replace_if_current("", entry.id, cx)
        {
            cx.notify();
        }
    }

    pub(super) fn library_gap(
        &self,
        element: Stateful<Div>,
        target: Target,
        lands: Option<steps_place::Lands>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.blocked(cx) || self.outline {
            return element;
        }
        let workflow = target.slot.workflow.clone();
        let revision = target.slot.revision;
        // GPUI hitboxes already include canvas zoom, pan and clipping.
        element
            .drag_over::<LibraryDrag>(move |style, drag, window, _| {
                if !window.is_window_active()
                    || drag.workflow != workflow
                    || drag.revision != revision
                {
                    return style;
                }
                if let Some(lands) = &lands {
                    lands.set(true);
                    return style;
                }
                style
                    .bg(rgb(theme.selection))
                    .border_color(rgb(theme.accent))
            })
            .on_drop(cx.listener(move |this, drag: &LibraryDrag, window, cx| {
                if window.is_window_active() && drag.workflow == target.slot.workflow {
                    this.configure_library_entry(
                        drag.entry,
                        drag.revision,
                        target.clone(),
                        window,
                        cx,
                    );
                }
            }))
    }

    fn library_query_fields_offer(
        &self,
        draft: &Draft,
        entries: &[&'static Entry],
        cx: &App,
    ) -> Option<Rc<LibraryQueryFields>> {
        let [entry] = entries else { return None };
        let query = self.library_search.value(cx);
        if query.trim().is_empty() || !picker_action_preview::ActionPreview::supports(entry) {
            return None;
        }
        Some(Rc::new(LibraryQueryFields {
            entry,
            draft: DraftPin::current(self)?,
            target: draft.target_after_selection(),
            search: self.library_search.focus_handle(cx),
            query: query.to_owned(),
            locale: self.locale,
            authorable_only: self.library_authoring_filter(),
            runnable_only: self.library_runs_only(cx),
        }))
    }

    fn open_library_query_fields(
        &mut self,
        offer: &LibraryQueryFields,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.library_key_navigation_current(window, cx)
            || !offer.draft.matches(self)
            || offer.locale != self.locale
            || offer.authorable_only != self.library_authoring_filter()
            || offer.runnable_only != self.library_runs_only(cx)
            || offer.search != self.library_search.focus_handle(cx)
            || !offer.search.is_rendered(window)
            || offer.query.as_str() != self.library_search.value(cx)
            || self
                .document
                .editable()
                .is_none_or(|draft| draft.target_after_selection().slot != offer.target.slot)
        {
            return;
        }
        let matches = self.library_results(cx);
        let [entry] = matches.as_slice() else { return };
        if !std::ptr::eq(*entry, offer.entry)
            || !picker_action_preview::ActionPreview::supports(entry)
        {
            return;
        }
        self.open_picker_preview_from_library(
            offer.entry,
            offer.target.clone(),
            offer.search.clone(),
            window,
            cx,
        );
    }

    fn open_library_row_fields(
        &mut self,
        entry: &'static Entry,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let focused_row = key.key == "enter" && key.modifiers == gpui::Modifiers::control();
        let legacy = key.key == "f1" && !key.modifiers.modified();
        if !(focused_row || legacy)
            || !self.library_key_navigation_current(window, cx)
            || !picker_action_preview::ActionPreview::supports(entry)
            || !self
                .library_results(cx)
                .iter()
                .any(|current| std::ptr::eq(*current, entry))
        {
            return;
        }
        let Some(row) = self
            .library_rows
            .get(&(entry.id, entry.version))
            .filter(|row| row.is_focused(window) && row.is_rendered(window))
        else {
            return;
        };
        let search = self.library_search.focus_handle(cx);
        let Some(draft) = self
            .document
            .editable()
            .filter(|_| search.is_rendered(window))
        else {
            return;
        };
        let target = draft.target_after_selection();
        // F1 retains its established search return. Ctrl+Enter is an
        // explicit row-scoped Fields visit and retains its exact row.
        let caller = if focused_row { row.clone() } else { search };
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held {
            self.open_picker_preview_from_library(entry, target, caller, window, cx);
        }
    }

    fn library_query_fields_control(
        &self,
        offer: Rc<LibraryQueryFields>,
        single: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = self.locale.label(offer.entry.title);
        let inspect = self
            .locale
            .label(Msg::Source("Inspect action fields", "Xem trường hành động"));
        let caption = self.locale.label(Msg::Source("Fields", "Các trường"));
        let key = offer.clone();
        button(theme, "library-query-fields")
            .debug_selector(|| "library-query-fields".into())
            .key_context("ActivateChoice")
            .aria_label(format!("{inspect}: {name}"))
            .px_2()
            .child(Icon::Info.glyph(theme.accent).size(px(14.)))
            .when(!single, |button| button.child(caption))
            .on_action(cx.listener(move |studio, _: &ActivateChoice, w, c| {
                studio.open_library_query_fields(&key, w, c);
            }))
            .on_click(cx.listener(move |studio, _, w, c| {
                studio.open_library_query_fields(&offer, w, c);
            }))
    }

    fn focus_library_family_heading(
        &self,
        offer: &LibraryFamilyFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.library_key_navigation_current(window, cx)
            || !offer.pin.matches(self)
            || offer.search != self.library_search.focus_handle(cx)
            || !offer.search.is_rendered(window)
            || offer.query.as_str() != self.library_search.value(cx)
            || offer.locale != self.locale
            || offer.authorable_only != self.library_authoring_filter()
            || offer.runnable_only != self.library_runs_only(cx)
            || self.library_folded(offer.entry.group, cx)
        {
            return;
        }
        let entries = self.library_results(cx);
        let Some((_, index)) = family_entries(&entries)
            .into_iter()
            .find(|(group, _)| *group == offer.entry.group)
        else {
            return;
        };
        let entry = entries[index];
        if !std::ptr::eq(entry, offer.entry) {
            return;
        }
        let Some(focus) = self.library_rows.get(&(entry.id, entry.version)) else {
            return;
        };
        let Some((slot, _)) = self.library_stops(cx).find(|(_, row)| *row == focus) else {
            return;
        };
        // Use the existing measured list reveal and the actual row focus.
        // A family heading never stages an action or edits the search.
        self.library_scroll.scroll_to_item(slot);
        window.focus(focus, cx);
        cx.notify();
    }

    fn library_family_heading(
        &self,
        group: crate::catalog::Group,
        count: usize,
        offer: Option<Rc<LibraryFamilyFocus>>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let heading = self.locale.label(group.labels());
        let count = self.locale.quantity(count);
        let folded = self.library_folded(group, cx);
        let hover = SharedString::from(format!("library-family-{group:?}"));
        div()
            .id(("library-family", group as usize))
            .group(hover.clone())
            .role(Role::Heading)
            .aria_level(3)
            .aria_label(heading)
            .aria_description(count.clone())
            .flex()
            .items_center()
            .h(px(self.row_height()))
            .px_1()
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::CAPTION))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .map(|row| {
                if !self.library_can_fold(cx) {
                    return row.child(div().flex_1().min_w_0().truncate().child(heading));
                }
                let toggle = cx.listener(move |studio, _: &gpui::ClickEvent, w, c| {
                    studio.fold_library_family(group, !folded, w, c);
                });
                row.child(
                    button(theme, ("library-family-fold", group as usize))
                        .debug_selector(move || format!("library-family-fold-{group:?}"))
                        .key_context("LibraryFamily")
                        .track_focus(
                            &self
                                .library_families
                                .heading(group)
                                .clone()
                                .tab_stop(folded),
                        )
                        .aria_label(heading)
                        .aria_expanded(!folded)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .gap_1()
                        .child(
                            if folded {
                                Icon::Collapsed
                            } else {
                                Icon::Expanded
                            }
                            .glyph(theme.muted)
                            .size(px(12.)),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(heading))
                        .on_click(toggle),
                )
            })
            .when_some(offer, |row, offer| {
                let verb = self.locale.label(Msg::Source(
                    "Focus the first action in",
                    "Đưa tiêu điểm tới hành động đầu tiên trong",
                ));
                let caption = format!("{verb} {heading}");
                let keyboard = offer.clone();
                row.child(
                    button(theme, ("library-family-browse", group as usize))
                        .debug_selector(move || format!("library-family-browse-{group:?}"))
                        .key_context("ActivateChoice")
                        // Existing Tab order skips headings; Ctrl+Page Up/Down
                        // remains the keyboard counterpart for family browsing.
                        .tab_stop(false)
                        .aria_label(caption.clone())
                        .tooltip(super::commands::tip(theme, &caption))
                        .justify_center()
                        .w(px(metrics::BUTTON))
                        .h(px(self.row_height()))
                        // Quiet until the pointer reaches its heading.
                        .opacity(0.)
                        .group_hover(hover, |style| style.opacity(1.))
                        .child(Icon::Right.glyph(theme.accent).size(px(14.)))
                        .on_action(cx.listener(move |studio, _: &ActivateChoice, w, c| {
                            studio.focus_library_family_heading(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |studio, _, w, c| {
                            studio.focus_library_family_heading(&offer, w, c);
                        })),
                )
            })
            .child(
                div()
                    .flex_none()
                    .px_1()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(theme.muted))
                    .child(count),
            )
    }

    /// One of the two filters above the list.
    fn library_toggle(
        &self,
        kind: LibraryToggle,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (selector, label, detail, on) = match kind {
            LibraryToggle::Runs => (
                "library-runs-here",
                RunSupport::Runs.sentence(),
                Msg::Source(
                    "Only show actions that this version can run.",
                    "Chỉ hiện hành động mà phiên bản này chạy được.",
                ),
                self.library_runs_only(cx),
            ),
            LibraryToggle::CanAdd => (
                "library-can-add",
                Msg::Source("Can add", "Có thể thêm"),
                Msg::Source(
                    "Only show actions that can be added.",
                    "Chỉ hiện hành động có thể thêm vào quy trình.",
                ),
                self.library_authoring_filter(),
            ),
        };
        let label = self.locale.label(label);
        availability_button(
            theme,
            selector,
            if kind == LibraryToggle::Runs {
                self.locale.label(RUNS_LABEL)
            } else {
                label
            },
            on,
            compact && kind == LibraryToggle::Runs,
        )
        .track_focus(kind.focus(self))
        .aria_label(label)
        .aria_description(self.locale.label(detail))
        .tooltip(commands::tip(theme, self.locale.label(detail)))
        .capture_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, c| {
            if kind.focus(studio).is_focused(w)
                && matches!(event.keystroke.key.as_str(), "enter" | "space")
                && !event.keystroke.modifiers.modified()
            {
                // Prevent the stock Click fallback from queuing
                // a second activation on release of this key.
                w.prevent_default();
                c.stop_propagation();
                if !event.is_held {
                    kind.change(studio, on, w, c);
                }
            }
        }))
        .on_click(cx.listener(move |studio, _, w, c| kind.change(studio, on, w, c)))
    }

    pub(super) fn library(
        &self,
        draft: Option<&Draft>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let blocked = self.property.is_some() || self.file_busy;
        let single = crate::workbench::Band::of(self.last_width) == crate::workbench::Band::Single;
        let inline_filter = self.library_inline_filter();
        let entries = self.library_results(cx);
        let authorable_only = self.library_authoring_filter();
        let runnable_only = self.library_runs_only(cx);
        let inventory = if authorable_only {
            let total = Filter {
                locale,
                group: None,
            }
            .results("")
            .iter()
            .filter(|e| e.can_insert())
            .count();
            format!(
                "{} / {} {}",
                locale.quantity(entries.len()),
                locale.quantity(total),
                locale.label(Msg::Source("actions can be added", "hành động có thể thêm"))
            )
        } else if self.library_can_fold(cx) || runnable_only {
            live_status::browse_summary(locale, &entries)
        } else {
            let listed = Filter {
                locale,
                group: None,
            }
            .results("")
            .len();
            live_status::library_matches(locale, &entries, listed)
        };
        let insertable = draft.is_some() && !blocked && !self.library_search.is_composing(cx);
        let families = family_entries(&entries);
        let family_shortcut = (insertable && !self.outline && families.len() > 1).then(|| {
            locale.label(Msg::Source(
                "Ctrl+PageDown / Ctrl+PageUp: move between action families",
                "Ctrl+PageDown / Ctrl+PageUp: chuyển giữa các nhóm hành động",
            ))
        });
        let show_shortcut = insertable && entries.iter().any(|e| e.can_insert());
        let shortcut = locale.label(Msg::ChooseActionShortcut);
        let inventory = live_status::library_inventory(theme, inventory);
        // A compact drawer has one status row, not a separate header and
        // footer taking height from the actionable result list.
        let status = if single {
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                .child(div().flex_1().min_w_0().child(inventory))
                .when(show_shortcut, |bar| {
                    bar.child(
                        div()
                            .id("library-compact-shortcut")
                            .role(Role::Label)
                            .aria_label(shortcut)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px_2()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .when_some(family_shortcut, |item, help| item.aria_description(help))
                            .tooltip(super::commands::tip(
                                theme,
                                &family_shortcut.map_or_else(
                                    || shortcut.to_owned(),
                                    |help| format!("{shortcut} · {help}"),
                                ),
                            ))
                            .child(shortcut),
                    )
                })
                .into_any_element()
        } else {
            inventory.into_any_element()
        };
        let fields = draft
            .filter(|_| insertable)
            .and_then(|draft| self.library_query_fields_offer(draft, &entries, cx));
        // A full-height Fields control would grow the compact status row
        // and clip the first result below its family heading. Reuse the
        // existing Search header height without reducing the hit target.
        let (compact_fields, wide_fields) = if single {
            (fields, None)
        } else {
            (None, fields)
        };
        let mut plain = wide_fields.is_none();
        let status = if let Some(fields) = wide_fields {
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                .child(div().min_w_0().flex_1().child(status))
                .child(self.library_query_fields_control(fields, false, theme, cx))
                .into_any_element()
        } else {
            status
        };
        let status = if !blocked
            && matches!(self.document, Document::ReadOnly { .. })
            && entries.is_empty()
            && !self.library_search.is_composing(cx)
            && let Some(recovery) = LibraryRecovery::new(self, cx)
        {
            plain = false;
            // The read-only notice already uses a full row. Keep the
            // explicit recovery outside the compact result scroll area
            // by giving it space in the existing inventory row.
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                .child(div().min_w_0().flex_1().child(status))
                .child(self.library_recovery_control(
                    recovery,
                    locale.label(Msg::NoMatchingActions),
                    single,
                    theme,
                    cx,
                ))
                .into_any_element()
        } else {
            status
        };
        let mut list = div()
            .id("library-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.library_scroll)
            .px_2();
        let mut group = None;
        let mut heading_slots = Vec::new();
        let mut folded = false;
        let mut slot = 0;
        for (index, &entry) in entries.iter().enumerate() {
            if group != Some(entry.group) {
                group = Some(entry.group);
                folded = self.library_folded(entry.group, cx);
                heading_slots.push((slot, entry.group));
                slot += 1;
                let offer = (insertable && !self.outline && !folded)
                    .then(|| {
                        let (_, index) =
                            families.iter().find(|(group, _)| *group == entry.group)?;
                        Some(Rc::new(LibraryFamilyFocus {
                            pin: DraftPin::current(self)?,
                            search: self.library_search.focus_handle(cx),
                            query: self.library_search.value(cx).to_owned(),
                            locale,
                            authorable_only,
                            runnable_only,
                            entry: entries[*index],
                        }))
                    })
                    .flatten();
                let count = entries[index..]
                    .iter()
                    .take_while(|item| item.group == entry.group)
                    .count();
                list =
                    list.child(self.library_family_heading(entry.group, count, offer, theme, cx));
            }
            if folded {
                continue;
            }
            slot += 1;
            let title = locale.label(entry.title);
            let id = (entry.id, entry.version);
            if let Some(draft) = draft
                && insertable
                && entry.can_insert()
            {
                let revision = draft.document().revision();
                let edit_search = locale.label(Msg::Source(
                    "Ctrl+Up: return to Search",
                    "Ctrl+Mũi tên lên: quay lại ô tìm kiếm",
                ));
                let fields = picker_action_preview::ActionPreview::supports(entry);
                let description = if fields {
                    locale.label(Msg::Source(
                        "F1 or Ctrl+Enter: inspect fields; Ctrl+Up: return to Search",
                        "F1 hoặc Ctrl+Enter: xem các trường; Ctrl+Mũi tên lên: quay lại ô tìm kiếm",
                    ))
                } else {
                    edit_search
                };
                let support = RunSupport::of(entry);
                let description = format!("{}. {description}", locale.label(support.sentence()));
                let studio = cx.entity();
                let drag = LibraryDrag {
                    entry,
                    revision,
                    workflow: draft.document().id().clone(),
                };
                list = list.child(
                    button(theme, id)
                        .debug_selector(move || row_selector("library", entry))
                        .key_context("ActivateChoice LibraryRow")
                        .track_focus(&self.library_rows[&id])
                        .aria_keyshortcuts(if fields {
                            "F1 Home End Control+Up Control+Enter"
                        } else {
                            "Home End Control+Up"
                        })
                        .aria_description(description.clone())
                        .tooltip(super::commands::tip(
                            theme,
                            &format!("{title} · {description}"),
                        ))
                        .when(fields, |row| {
                            row.capture_key_down(cx.listener(
                                move |s, event: &KeyDownEvent, w, c| {
                                    s.open_library_row_fields(entry, event, w, c);
                                },
                            ))
                        })
                        .h(px(self.row_height().max(metrics::BUTTON)))
                        .w_full()
                        .px_1()
                        .aria_label(format!(
                            "{title} · {}",
                            locale.label(Msg::InsertAfterSelection)
                        ))
                        .child(library_icon(entry).glyph(theme.muted))
                        .child(row_text(
                            theme,
                            title,
                            (!support.runs()).then(|| locale.label(EDIT_ONLY)),
                        ))
                        .when(!support.runs(), |row| row.h(px(42.)))
                        .child(Icon::Plus.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, _| s.library_pressed = true),
                        )
                        .on_drag(drag, move |drag, _, window, cx| {
                            if !studio.read(cx).library_pressed {
                                window.defer(cx, |window, cx| {
                                    cx.stop_active_drag(window);
                                });
                            }
                            cx.new(|_| DragPreview(theme, locale, drag.entry))
                        }),
                );
            } else {
                let view_only = locale.label(Msg::ViewOnly);
                let reason = locale.label(if !entry.can_insert() {
                    Msg::Source(
                        "Authoring is unavailable for this action.",
                        "Chưa hỗ trợ soạn thảo hành động này.",
                    )
                } else if draft.is_none() {
                    Msg::Source(
                        "Requires an editable workflow.",
                        "Cần quy trình có thể chỉnh sửa.",
                    )
                } else if self.library_search.is_composing(cx) {
                    Msg::Source(
                        "Finish typing in Search first.",
                        "Hãy hoàn tất nhập nội dung tìm kiếm.",
                    )
                } else {
                    Msg::Source(
                        "Editing is temporarily unavailable.",
                        "Tạm thời không thể chỉnh sửa.",
                    )
                });
                list = list.child(
                    div()
                        .id(id)
                        .role(Role::Label)
                        .aria_label(format!("{title} · {view_only}"))
                        .aria_description(reason)
                        .tooltip(super::commands::tip(theme, &format!("{title} · {reason}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        // Same leading edge as the bordered, insertable rows.
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .h(px(self.row_height()))
                        .text_color(rgb(theme.muted))
                        .child(library_icon(entry).glyph(theme.muted))
                        .h(px(46.))
                        .child(row_text(
                            theme,
                            title,
                            Some(if entry.can_insert() {
                                reason
                            } else {
                                locale.label(LOCKED)
                            }),
                        )),
                );
            }
        }
        if entries.is_empty() {
            let hidden_only =
                (authorable_only || runnable_only) && !self.library_catalog_results(cx).is_empty();
            let no_match = locale.label(if hidden_only && runnable_only {
                Msg::Source("No matches can run yet.", "Chưa có kết quả chạy được.")
            } else if self.library_family().is_some() && !hidden_only {
                Msg::Source(
                    "No actions match in this family.",
                    "Không có hành động phù hợp trong nhóm này.",
                )
            } else if hidden_only {
                Msg::Source(
                    "Only view-only actions match.",
                    "Chỉ có hành động chỉ xem phù hợp.",
                )
            } else {
                Msg::NoMatchingActions
            });
            let recovery = if insertable && !self.outline {
                LibraryRecovery::new(self, cx)
            } else {
                None
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_2()
                    .p_2()
                    .text_color(rgb(theme.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(!hidden_only, |reason| reason.truncate())
                            .child(no_match),
                    )
                    .when_some(recovery, |row, recovery| {
                        row.child(self.library_recovery_control(
                            recovery,
                            no_match,
                            single && hidden_only,
                            theme,
                            cx,
                        ))
                    }),
            );
        }
        // Keep the context strip outside the scroll hit area. Compact and
        // single-family results retain their entire original list aperture.
        // The count uses the strip while no family name is needed there.
        let mut status = Some(status);
        let list = if !single && heading_slots.len() > 1 {
            let height = px(self.row_height());
            let scroll = self.library_scroll.clone();
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .pt(height)
                .child(list)
                .when_some(status.take_if(|_| plain), |panel, status| {
                    panel.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(height)
                            .flex()
                            .flex_col()
                            .justify_center()
                            .child(status),
                    )
                })
                // Appended after the scroll element so prepaint sees the
                // current frame's item bounds and offset, not cached rows.
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let (slot, group) = heading_slots
                                .iter()
                                .rev()
                                .find(|(slot, _)| *slot <= scroll.top_item())
                                .copied()
                                .expect("first family starts at zero");
                            // The reserved context strip and actual Heading
                            // previously repeated the same family name on
                            // adjacent rows when that heading was fully visible.
                            // Keep the exact aperture/scroll and actual focus
                            // action; display context until sticky text is needed.
                            let viewport = scroll.bounds();
                            let heading_visible =
                                scroll.bounds_for_item(slot).is_some_and(|mut row| {
                                    row.origin += scroll.offset();
                                    row.size.height > px(0.)
                                        && row.top() >= viewport.top() - px(0.5)
                                        && row.bottom() <= viewport.bottom()
                                });
                            let label = locale.label(group.labels());
                            let run = gpui::TextRun {
                                len: label.len(),
                                font: gpui::Font {
                                    weight: FontWeight::SEMIBOLD,
                                    ..gpui::font(adaptive::FAMILY)
                                },
                                color: rgb(theme.muted).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let line = window.text_system().shape_line(
                                label.into(),
                                px(metrics::CAPTION),
                                &[run],
                                None,
                            );
                            // Paint-only label: the real accessible headings
                            // and keyboard controls remain in the list.
                            let marker = {
                                let mut element = div()
                                    .debug_selector(move || {
                                        if heading_visible {
                                            "library-family-context".to_owned()
                                        } else {
                                            format!("library-pinned-family-{group:?}")
                                        }
                                    })
                                    .size_full()
                                    .into_any_element();
                                element.prepaint_as_root(
                                    bounds.origin,
                                    bounds.size.map(gpui::AvailableSpace::Definite),
                                    window,
                                    cx,
                                );
                                element
                            };
                            ((!heading_visible).then_some(line), marker)
                        },
                        move |bounds, (line, mut marker), window, cx| {
                            let Some(line) = line else {
                                marker.paint(window, cx);
                                return;
                            };
                            window.paint_quad(fill(bounds, rgb(theme.workspace)));
                            window.with_content_mask(
                                Some(gpui::ContentMask { bounds }),
                                |window| {
                                    let _ = line.paint(
                                        point(bounds.left() + px(12.), bounds.top()),
                                        height,
                                        gpui::TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                },
                            );
                            marker.paint(window, cx);
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(height),
                )
                .into_any_element()
        } else {
            list.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!blocked, |panel| {
                panel.child(
                    div()
                        .key_context("LibraryQuery")
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .flex_none()
                        .px_3()
                        .map(|header| if single { header.pt_1() } else { header.pt_2() })
                        .pb_1()
                        .when(single, |header| header.pb_0())
                        // Keep Can add before Search in the established Tab order.
                        .when(!inline_filter, |header| {
                            header.flex_col_reverse().items_start()
                        })
                        .map(|header| {
                            let filters = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                // The family comes first: Can add and Search stay adjacent stops.
                                .when(!inline_filter, |row| {
                                    row.w_full().child(self.library_family_filter(theme, cx))
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .rounded(px(metrics::CONTROL_RADIUS))
                                        .bg(rgb(theme.panel))
                                        .when(!inline_filter, |strip| {
                                            strip.flex_1().min_w(px(184.))
                                        })
                                        .child(self.library_toggle(
                                            LibraryToggle::Runs,
                                            inline_filter,
                                            theme,
                                            cx,
                                        ))
                                        .when(draft.is_some(), |strip| {
                                            strip.child(self.library_toggle(
                                                LibraryToggle::CanAdd,
                                                inline_filter,
                                                theme,
                                                cx,
                                            ))
                                        }),
                                );
                            header.child(filters)
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .when(inline_filter, |row| row.flex_1())
                                .when(!inline_filter, |row| row.w_full())
                                .child(
                                    div().flex_1().min_w_0().child(
                                        self.library_search
                                            .field(locale, "lensweft.action-library.search"),
                                    ),
                                )
                                .when_some(self.library_clear_control(theme, cx), |row, clear| {
                                    row.child(clear)
                                })
                                .when_some(compact_fields, |row, fields| {
                                    row.child(
                                        self.library_query_fields_control(fields, true, theme, cx),
                                    )
                                }),
                        ),
                )
            })
            .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, c| {
                if event.keystroke.key == "up"
                    && event.keystroke.modifiers == gpui::Modifiers::control()
                    && !event.is_held
                    && studio.return_to_library_query(w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if studio.move_library_edge(event, w, c)
                    || studio.fold_library_from_key(event, w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                studio.move_library_family(event, w, c);
            }))
            .children(status)
            .child(list)
            .when(!single && show_shortcut, |panel| {
                panel.child(
                    div()
                        .id("library-shortcut-footer")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .when_some(family_shortcut, |footer, help| {
                            footer
                                .role(Role::Label)
                                .aria_label(shortcut)
                                .aria_description(help)
                                .tooltip(super::commands::tip(theme, help))
                        })
                        .child(shortcut),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::{Filter, Group, LOG, Locale};

    #[test]
    fn broader_search_requires_a_recognized_empty_family_and_an_authorable_leaf() {
        use super::broader_library_query as widen;
        assert_eq!(
            widen(Locale::En, "Files & folders / text.trim"),
            Some("text.trim")
        );
        assert_eq!(
            widen(Locale::Vi, "Tệp và thư mục / TEXT.TRIM"),
            Some("TEXT.TRIM")
        );
        assert_eq!(
            widen(Locale::En, "Text & date/time / file.checksum"),
            Some("file.checksum")
        );
        for refused in [
            "Unknown family / text.trim",
            "Files & folders /",
            "Files & folders / no-such-action",
            "Files & folders / browser.navigate",
            "Files & folders / file.checksum",
            "Origin/redirect",
            "text.trim",
        ] {
            assert_eq!(widen(Locale::En, refused), None, "{refused}");
        }
    }

    #[test]
    fn every_row_uses_its_exact_catalog_mask() {
        use crate::style::Assets;
        use gpui::AssetSource;

        let mut checked = 0;
        for row in Filter::default().results("") {
            let path = super::library_icon(row).asset();
            if row.is_loop() {
                assert_eq!(path, "refresh.svg");
            } else if let Some(own) = super::icons::glyph(row.id) {
                // The catalog names "validate" for sums, lists and comparisons.
                assert_eq!(path, own.asset(), "{}", row.id);
                assert_ne!(path, "validate.svg", "{}", row.id);
            } else {
                let entry = lensweft_catalog::resolve(row.id, Some(row.version)).unwrap();
                assert_eq!(path, format!("{}.svg", entry.icon), "{}", row.id);
            }
            let mask = Assets
                .load(path)
                .unwrap()
                .unwrap_or_else(|| panic!("bundled action mask: {} -> {path}", row.id));
            let svg = std::str::from_utf8(&mask).unwrap();
            assert!(svg.contains(r#"width="16" height="16""#), "{path}");
            assert!(svg.contains(r#"stroke-width="1.95""#), "{path}");
            checked += 1;
        }
        assert_eq!(checked, 91); // 85 insertable and 6 view-only.
    }

    #[test]
    fn system_session_offer_is_inert_and_uses_the_exact_catalog_mask() {
        use crate::catalog::SYSTEM_SESSION_ID;
        use lensweft_catalog::{Availability, Effect, Kind};

        for (locale, query) in [
            (Locale::En, "Get Windows session status"),
            (Locale::Vi, "kiem tra phien windows"),
        ] {
            let filter = Filter {
                locale,
                group: Some(Group::System),
            };
            let entries = filter.results(query);
            let [entry] = entries.as_slice() else {
                panic!("one exact System Session offer: {query}");
            };
            assert_eq!((entry.id, entry.version), (SYSTEM_SESSION_ID, 1));
            assert!(entry.can_insert() && entry.factory_insert_only());
            assert_eq!(super::library_icon(entry).asset(), "user.svg");
            let descriptor = lensweft_catalog::resolve(entry.id, Some(entry.version)).unwrap();
            let Kind::Action(action) = &descriptor.kind else {
                panic!("canonical System Session descriptor");
            };
            assert_eq!(action.effect, Effect::Read);
            assert_eq!(action.capabilities, ["system.inspect"]);
            assert_eq!(
                lensweft_catalog::availability(entry.id, Some(entry.version)),
                Availability::Unsupported,
            );
        }
    }

    #[test]
    fn date_format_insertion_offer_uses_existing_calendar_mask_in_both_locales() {
        for (locale, term, title) in [
            (Locale::En, "Format date", "Format date"),
            (Locale::Vi, "dinh dang ngay", "Định dạng ngày"),
        ] {
            let filter = Filter {
                locale,
                group: Some(Group::Text),
            };
            let matches = filter.results(term);
            let exact = filter.results("date.format@1");
            let [row] = exact.as_slice() else {
                panic!("expected one exact Studio registration");
            };
            assert!(
                matches
                    .iter()
                    .any(|candidate| std::ptr::eq(*candidate, *row))
            );
            assert_eq!((row.id, row.version), (crate::catalog::DATE_FORMAT_ID, 1));
            assert!(row.factory_insert_only() && row.can_insert());
            assert_eq!(locale.label(row.title), title);
            assert_eq!(super::library_icon(row).asset(), "calendar.svg");
            assert!(filter.results("date.format@2").is_empty());
        }
    }

    #[test]
    fn excel_session_v1_offers_use_exact_catalog_masks_without_runtime() {
        use lensweft_catalog::{Availability, availability};

        for locale in [Locale::En, Locale::Vi] {
            let filter = Filter {
                locale,
                group: Some(Group::Excel),
            };
            for (id, asset) in [
                ("excel.create", "file-new.svg"),
                ("excel.read_range", "range.svg"),
                ("excel.close", "close.svg"),
            ] {
                let found = filter.results(&format!("{id}@1"));
                let [row] = found.as_slice() else {
                    panic!("one exact Excel authoring row: {id}");
                };
                assert_eq!((row.id, row.version), (id, 1));
                assert!(
                    row.excel_session_insert() && row.factory_insert_only() && row.can_insert()
                );
                assert_eq!(super::library_icon(row).asset(), asset);
                assert_eq!(availability(id, Some(1)), Availability::Unsupported);
                assert!(filter.results(&format!("{id}@2")).is_empty());
            }
            for held in [
                "excel.open@1",
                "excel.read_cell@1",
                "excel.list_sheets@1",
                "excel.find_last_row@1",
            ] {
                assert!(filter.results(held).is_empty(), "{held}");
            }
        }
    }

    #[test]
    fn library_groups_are_contiguous_and_identities_survive_translation() {
        let mut keys = Vec::new();
        for locale in [Locale::En, Locale::Vi] {
            let filter = Filter {
                locale,
                group: None,
            };
            let entries = filter.results("");
            let groups: Vec<_> = entries
                .chunk_by(|a, b| a.group == b.group)
                .map(|rows| (rows[0].group, rows.len()))
                .collect();
            assert_eq!(
                groups,
                [
                    (Group::System, 10),
                    (Group::Desktop, 1),
                    (Group::Browser, 5),
                    (Group::File, 12),
                    (Group::Excel, 7),
                    (Group::Pdf, 3),
                    (Group::Text, 24),
                    (Group::Data, 27),
                    (Group::Clipboard, 2),
                ]
            );
            let ids: Vec<_> = entries.iter().map(|e| (e.id, e.version)).collect();
            assert_eq!(
                ids.iter().collect::<std::collections::HashSet<_>>().len(),
                91
            );
            if !keys.is_empty() {
                assert_eq!(ids, keys);
            }
            keys = ids;
            for query in ["message log", "ghi nhat ky", "GHI NHẬT KÝ"] {
                let found = filter.results(query);
                assert_eq!(found.len(), 1);
                assert_eq!((found[0].id, found[0].version), (LOG.id, LOG.version));
            }
            let excel: Vec<_> = entries
                .iter()
                .filter(|e| e.group == Group::Excel && e.can_insert())
                .map(|e| (e.id, e.version))
                .collect();
            assert_eq!(
                excel,
                [
                    ("csv.read", 1),
                    ("csv.write", 1),
                    (crate::catalog::EXCEL_CREATE_FILE_ID, 1),
                    (crate::catalog::EXCEL_READ_FILE_ID, 1),
                    ("excel.create", 1),
                    ("excel.read_range", 1),
                    ("excel.close", 1),
                ]
            );
            let data: Vec<_> = entries
                .iter()
                .filter(|e| e.group == Group::Data && e.can_insert())
                .map(|e| (e.id, e.version))
                .collect();
            assert_eq!(
                data,
                [
                    (crate::catalog::SET_VARIABLE_ID, 1),
                    (crate::catalog::SET_VARIABLE_ID, 2),
                    ("boolean.and", 1),
                    ("boolean.not", 1),
                    ("boolean.or", 1),
                    ("number.add", 1),
                    ("number.compare", 1),
                    ("number.divide", 1),
                    ("number.multiply", 1),
                    ("number.subtract", 1),
                    ("number.remainder", 1),
                    ("number.abs", 1),
                    ("number.min", 1),
                    ("number.max", 1),
                    ("number.negate", 1),
                    ("number.clamp", 1),
                    ("list.length", 1),
                    ("list.get", 1),
                    ("list.contains", 1),
                    ("list.slice", 1),
                    ("list.reverse", 1),
                    (crate::catalog::LOOP_ID, 1),
                    ("data.map_columns", 1),
                    ("data.lookup", 1),
                    ("data.parse_json", 1),
                    (crate::catalog::EXTRACT_JSON_ID, 1),
                    (crate::catalog::EXTRACT_JSON_ID, 2),
                ]
            );
            let clipboard: Vec<_> = entries
                .iter()
                .filter(|e| e.group == Group::Clipboard && e.can_insert())
                .map(|e| (e.id, e.version))
                .collect();
            assert_eq!(
                clipboard,
                [
                    (crate::catalog::CLIPBOARD_READ_ID, 1),
                    (crate::catalog::CLIPBOARD_WRITE_ID, 1),
                ]
            );
            assert_eq!(entries.iter().filter(|e| e.can_insert()).count(), 85);
            assert!(entries.iter().skip(1).all(|e| e.bind("sample").is_err()));
        }
    }
}

#[cfg(all(test, debug_assertions, any(target_os = "linux", windows)))]
#[path = "library/run_support_test.rs"]
mod run_support_test;

#[cfg(test)]
#[path = "library/drag_test.rs"]
mod drag_test;

#[cfg(all(test, debug_assertions, any(target_os = "linux", windows)))]
mod family_navigation_view_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[gpui::test]
    fn library_focused_result_inspects_fields_without_narrowing_search(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
            cx.run_until_parked();
        };
        for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                c.notify();
            });
            draw(cx);
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                draw(cx);
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input("text");
            draw(cx);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            let (entry, row) = studio.read_with(cx, |s, c| {
                let results = s.library_results(c);
                assert!(
                    results.len() > 1,
                    "fixture must not use the single-result route"
                );
                let entry = results
                    .into_iter()
                    .find(|entry| entry.id == "text.trim")
                    .unwrap();
                (entry, s.library_rows[&(entry.id, entry.version)].clone())
            });
            let matches = studio.read_with(cx, |s, c| s.library_stops(c).count());
            for _ in 0..matches {
                if cx.update(|w, _| row.is_focused(w)) {
                    break;
                }
                cx.simulate_keystrokes("down");
                draw(cx);
            }
            cx.update(|w, _| assert!(row.is_focused(w) && row.is_rendered(w)));
            assert!(cx.debug_bounds("library-query-fields").is_none());
            cx.simulate_keystrokes("ctrl-enter");
            draw(cx);
            assert!(
                cx.debug_bounds("picker-action-schema").is_some(),
                "R3_FOCUSED_LIBRARY_FIELDS_MISSING"
            );
            cx.update(|w, app| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let title = format!("{:?}", gpui::ElementId::from("picker-schema-title"));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["element_id"].as_str() == Some(title.as_str())
                        && node["aria"]["role"] == "Heading"
                        && node["aria"]["label"] == locale.label(entry.title)
                }));
                assert!(
                    studio
                        .read(app)
                        .picker
                        .as_ref()
                        .is_some_and(|p| p.searching())
                );
            });
            cx.simulate_keystrokes("escape");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(row.is_focused(w) && row.is_rendered(w) && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "text");
            });
            assert_eq!(studio.read_with(cx, snapshot), before);
        }
    }

    #[gpui::test]
    fn library_announces_action_family_and_view_only_rows_without_activation(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        fn settle(cx: &mut VisualTestContext) {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
            cx.run_until_parked();
        }
        fn press(cx: &mut VisualTestContext, key: &'static str) {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(cx);
        }

        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: editable typed workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);

            let toggle_library = |cx: &mut VisualTestContext| {
                press(cx, "ctrl-k");
                cx.simulate_input("view.actions");
                settle(cx);
                press(cx, "enter");
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle_library(cx);
            }
            toggle_library(cx);

            cx.simulate_input("browser.navigate");
            settle(cx);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                let rows = s.library_results(c);
                let [entry] = rows.as_slice() else {
                    panic!("SETUP: exact view-only browser action match");
                };
                assert_eq!(entry.id, "browser.navigate");
                assert!(!entry.can_insert());
                let title = locale.label(entry.title);
                let group = locale.label(entry.group.labels());
                let passive_name = format!("{title} · {}", locale.label(Msg::ViewOnly));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                assert_eq!(
                    nodes
                        .values()
                        .filter(|node| {
                            node["aria"]["role"] == "Heading"
                                && node["aria"]["level"] == 3
                                && node["aria"]["label"] == group
                        })
                        .count(),
                    1,
                    "the catalog grouping must be navigable as a heading"
                );
                let labels: Vec<_> = nodes
                    .values()
                    .filter(|node| node["aria"]["label"] == passive_name)
                    .collect();
                assert_eq!(
                    labels.len(),
                    1,
                    "the complete name and availability are one node"
                );
                assert_eq!(labels[0]["aria"]["role"], "Label");
                assert!(
                    labels[0]["aria"]["on_action"]
                        .as_array()
                        .is_none_or(|actions| actions
                            .iter()
                            .all(|action| { action != "Click" && action != "Focus" })),
                    "view-only must not be advertised as a button or focus stop"
                );
                assert!(!nodes.values().any(|node| {
                    node["aria"]["role"] == "Button"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.starts_with(title))
                }));
                let d = s.document.editable().unwrap();
                (
                    search,
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            press(cx, "down");
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none() && search.is_focused(w));
                assert_eq!(s.library_search.value(c), "browser.navigate");
            });

            press(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            press(cx, "down");
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .picker
                    .as_ref()
                    .expect("explicit authorable row activation");
                let Phase::Bindings(form) = &p.phase else {
                    panic!("stock typed configuration");
                };
                assert!(form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert!(s.library_rows[&("text.trim", 1)].is_focused(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn library_distinguishes_unmatched_text_from_hidden_view_only_matches(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: eligible typed authoring fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            cx.run_until_parked();
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                cx.simulate_keystrokes("enter");
            }
            cx.simulate_keystrokes("enter");
            let can_add = cx
                .debug_bounds("library-can-add")
                .expect("existing Can add filter");
            cx.simulate_click(can_add.center(), Default::default());
            cx.simulate_keystrokes("tab");
            cx.simulate_input("unknown-library-entry-b614");
            cx.run_until_parked();
            let (search, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && s.library_authorable_only);
                assert!(s.library_catalog_results(c).is_empty());
                let draft = s.document.editable().unwrap();
                (
                    search,
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            assert!(cx.debug_bounds("library-clear-search").is_some());
            assert!(cx.debug_bounds("library-show-view-only").is_none());
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("browser.navigate");
            cx.simulate_keystrokes("home shift-right");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.library_results(c).is_empty());
                assert!(matches!(s.library_catalog_results(c).as_slice(), [entry]
                    if entry.id == "browser.navigate" && !entry.can_insert()));
            });
            assert!(cx.debug_bounds("library-clear-search").is_none());
            let show = cx
                .debug_bounds("library-show-view-only")
                .expect("existing matching read-only entries require a scope action, not Clear");
            assert!(show.size.width > px(0.) && show.size.height > px(0.));
            assert!(show.right() <= px(width) && show.bottom() <= px(height));
            if dark {
                cx.simulate_click(show.center(), Default::default());
            } else {
                cx.simulate_keystrokes("tab enter");
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.library_search.focus_handle(c) == search);
                assert!(!s.library_authorable_only && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "browser.navigate");
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert!(matches!(s.library_results(c).as_slice(), [entry]
                    if entry.id == "browser.navigate" && !entry.can_insert()));
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            cx.update(|_, c| assert!(studio.read(c).picker.is_none()));
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("text.trim");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            cx.update(|w, c| {
                let p = studio
                    .read(c)
                    .picker
                    .as_ref()
                    .expect("explicit eligible action");
                assert!(matches!(&p.phase, Phase::Bindings(form) if !form.editing()));
                assert!(p.phase.focus_handle(c).is_focused(w));
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none() && search.is_focused(w));
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn r3_library_can_add_keeps_query_and_requires_explicit_typed_selection(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        fn settle(cx: &mut VisualTestContext) {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
            cx.run_until_parked();
        }
        fn press(cx: &mut VisualTestContext, key: &'static str) {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(cx);
        }

        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: editable typed workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);

            let toggle_library = |cx: &mut VisualTestContext| {
                press(cx, "ctrl-k");
                cx.simulate_input("view.actions");
                settle(cx);
                press(cx, "enter");
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle_library(cx);
            }
            toggle_library(cx);
            // Empty Search with Can add enabled must describe the displayed
            // authorable subset, not the unrelated unfiltered registry inventory.
            let inventory_label = |cx: &mut VisualTestContext| {
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .find(|node| {
                            node["aria"]["role"] == "Status"
                                && node["aria"]["label"].as_str().is_some_and(|label| {
                                    label.starts_with(
                                        locale.label(Msg::Source("Catalog", "Danh mục")),
                                    ) || label.ends_with(locale.label(Msg::Source(
                                        "actions can be added",
                                        "hành động có thể thêm",
                                    )))
                                })
                        })
                        .expect("mounted Library inventory status")["aria"]["label"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
            };
            // Begin on the full catalog before comparing the Can add subset.
            studio.update(cx, |s, c| {
                s.library_runs = Some(false);
                c.notify();
            });
            settle(cx);
            let can_add_count = cx.update(|_, c| {
                let s = studio.read(c);
                assert!(s.library_search.value(c).is_empty());
                let entries = s.library_results(c);
                let count = entries.iter().filter(|entry| entry.can_insert()).count();
                assert!(count > 0 && count < entries.len());
                count
            });
            press(cx, "shift-tab");
            press(cx, "space");
            assert_eq!(
                inventory_label(cx),
                format!(
                    "{} / {} {}",
                    locale.quantity(can_add_count),
                    locale.quantity(can_add_count),
                    locale.label(Msg::Source("actions can be added", "hành động có thể thêm")),
                )
            );
            press(cx, "space");
            press(cx, "tab");
            cx.update(|w, c| assert!(studio.read(c).library_search.focus_handle(c).is_focused(w)));
            cx.simulate_input("browser.navigate");
            press(cx, "home");
            press(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert!(!s.library_authorable_only);
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert!(
                    s.library_results(c)
                        .iter()
                        .any(|e| e.id == "browser.navigate")
                );
                let d = s.document.editable().unwrap();
                (
                    search,
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            let control = cx
                .debug_bounds("library-can-add")
                .expect("the real Library toolbar exposes the filter");
            assert!(control.left() >= px(0.) && control.right() <= px(width));
            assert!(control.top() >= px(0.) && control.bottom() <= px(height));
            if dark {
                cx.simulate_click(control.center(), Default::default());
                settle(cx);
            } else {
                press(cx, "shift-tab");
                cx.update(|w, c| assert!(studio.read(c).library_authorable_focus.is_focused(w)));
                press(cx, "space");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.library_authorable_only && s.library_authorable_focus.is_focused(w));
                assert!(s.library_results(c).is_empty() && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "browser.navigate");
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert_eq!(s.library_search.focus_handle(c), search);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let caption = locale.label(Msg::Source("Can add", "Có thể thêm"));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button"
                        && node["aria"]["label"] == caption
                        && node["aria"]["toggled"] == "True"
                }));
            });
            press(cx, "space");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.library_authorable_only && s.library_authorable_focus.is_focused(w));
                assert!(
                    s.library_results(c)
                        .iter()
                        .any(|e| e.id == "browser.navigate")
                );
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert!(s.picker.is_none());
            });
            press(cx, "space");
            press(cx, "tab");
            cx.update(|w, _| assert!(search.is_focused(w)));
            press(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            press(cx, "down");
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .picker
                    .as_ref()
                    .expect("explicit authorable row activation");
                let Phase::Bindings(form) = &p.phase else {
                    panic!("canonical typed Trim configuration");
                };
                assert!(s.library_authorable_only && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none() && s.library_authorable_only);
                assert!(s.library_rows[&("text.trim", 1)].is_focused(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn r3_library_broadens_empty_family_query_before_explicit_typed_configuration(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark, original) in [
            (
                Locale::En,
                1320.,
                820.,
                false,
                "Files & folders / text.trim",
            ),
            (Locale::Vi, 352., 320., true, "Tệp và thư mục / text.trim"),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: canonical Text input and vacant output");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.activate_window();
                c.notify();
            });
            let settle = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
                cx.run_until_parked();
            };
            cx.simulate_accessibility_activation();
            settle(cx);
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                settle(cx);
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input(original);
            settle(cx);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && s.library_results(c).is_empty());
                assert_eq!(s.library_search.value(c), original);
                (
                    search,
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            let button = cx
                .debug_bounds("library-widen-search")
                .expect("an empty known family with a supported leaf has an explicit recovery");
            cx.update(|w, c| {
                let s = studio.read(c);
                let viewport = s.library_scroll.bounds();
                assert!(viewport.contains(&button.center()));
                let expected =
                    locale.label(Msg::Source("Search all families", "Tìm trong mọi nhóm"));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                assert_eq!(
                    nodes
                        .values()
                        .filter(|node| node["aria"]["role"] == "Button"
                            && node["aria"]["label"] == expected)
                        .count(),
                    1
                );
            });
            if dark {
                // Actual compact pointer target.
                cx.simulate_click(button.center(), gpui::Modifiers::none());
            } else {
                // Keyboard takes the same command without using the pointer.
                cx.simulate_keystrokes("tab");
                settle(cx);
                cx.simulate_keystrokes("enter");
                cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                });
            }
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(search.is_focused(w) && search.is_rendered(w) && s.picker.is_none());
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!(s.library_search.selection(c), None);
                assert_eq!(
                    s.library_results(c)
                        .iter()
                        .map(|entry| entry.id)
                        .collect::<Vec<_>>(),
                    ["text.trim"]
                );
                assert_eq!(d.target_after_selection().slot, slot);
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            cx.simulate_keystrokes("down enter");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("explicit activation stages the existing typed Trim form");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            cx.simulate_keystrokes("escape");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let trim = &s.library_rows[&("text.trim", 1)];
                assert!(s.picker.is_none() && trim.is_focused(w) && trim.is_rendered(w));
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!(d.target_after_selection().slot, slot);
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            cx.simulate_keystrokes("ctrl-up ctrl-a");
            cx.simulate_input("Unrelated scope / text.trim");
            settle(cx);
            assert!(cx.debug_bounds("library-widen-search").is_none());
        }
    }

    #[gpui::test]
    fn r3_library_returns_to_live_search_then_configures_and_cancels_exact_trim(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: canonical Text input and vacant output");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.activate_window();
                c.notify();
            });
            let settle = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
                cx.run_until_parked();
            };
            cx.simulate_accessibility_activation();
            settle(cx);
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                settle(cx);
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input("files");
            cx.simulate_keystrokes("home shift-right");
            settle(cx);
            let (search, caret, caller, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w));
                let d = s.document.editable().unwrap();
                let results = s.library_results(c);
                assert!(results.iter().filter(|e| e.can_insert()).count() > 1);
                let entry = results.iter().find(|e| e.can_insert()).unwrap();
                assert_ne!(entry.id, "text.trim");
                let caret = s.library_search.selection(c);
                assert_eq!(caret, Some((0, 1)));
                (
                    search,
                    caret,
                    s.library_rows[&(entry.id, entry.version)].clone(),
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            cx.simulate_keystrokes("down");
            settle(cx);
            let offset = cx.update(|w, c| {
                let s = studio.read(c);
                assert!(caller.is_focused(w) && caller.is_rendered(w));
                assert!(s.picker.is_none());
                s.library_scroll.offset()
            });
            let keystroke = gpui::Keystroke::parse("ctrl-up").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "files");
                assert_eq!(s.library_search.selection(c), caret);
                assert_eq!(s.library_scroll.offset(), offset);
                assert_eq!(d.target_after_selection().slot, slot);
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                assert!(s.picker.is_none());
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            cx.simulate_keystrokes("down enter");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("explicit row activation stages the existing typed Trim form");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            cx.simulate_keystrokes("ctrl-up");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(matches!(
                    &s.picker.as_ref().unwrap().phase,
                    Phase::Bindings(_)
                ));
                assert!(
                    !search.is_focused(w),
                    "the Library cannot steal modal focus"
                );
            });
            cx.simulate_keystrokes("escape");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let trim = &s.library_rows[&("text.trim", 1)];
                assert!(s.picker.is_none() && trim.is_focused(w) && trim.is_rendered(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!(d.target_after_selection().slot, slot);
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn library_f1_inspects_exact_focused_action_among_multiple_matches(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::En;
            s.apply_theme(false, c);
            w.activate_window();
            c.notify();
        });
        cx.simulate_accessibility_activation();
        let toggle = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
            toggle(cx);
        }
        toggle(cx);
        cx.simulate_input("text");
        cx.simulate_keystrokes("home shift-right");
        cx.run_until_parked();
        let (search, before, slot, row, steps) = cx.update(|w, c| {
            let s = studio.read(c);
            let search = s.library_search.focus_handle(c);
            assert!(search.is_focused(w));
            assert_eq!(s.library_search.selection(c), Some((0, 1)));
            let entries: Vec<_> = s
                .library_results(c)
                .into_iter()
                .filter(|e| e.can_insert())
                .collect();
            assert!(entries.len() > 1);
            let pos = entries
                .iter()
                .position(|e| (e.id, e.version) == ("text.trim", 1))
                .unwrap();
            let d = s.document.editable().unwrap();
            (
                search,
                d.workflow_bytes(),
                d.target_after_selection().slot,
                s.library_rows[&("text.trim", 1)].clone(),
                pos + 1,
            )
        });
        for _ in 0..steps {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
        }
        cx.update(|w, _| assert!(row.is_focused(w) && row.is_rendered(w)));
        cx.simulate_keystrokes("f1");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("picker-action-schema").is_some(),
            "LIBRARY_FOCUSED_ROW_FIELDS_MISSING"
        );
        studio.read_with(cx, |s, _| {
            let p = s.picker.as_ref().unwrap();
            assert_eq!(p.target.slot, slot);
            assert!(p.action_preview.is_some());
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        let configure = cx.debug_bounds("commit-insert").unwrap();
        cx.simulate_click(configure.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let p = s.picker.as_ref().unwrap();
            assert!(matches!(p.phase, Phase::Bindings(_)));
            assert_eq!(p.target.slot, slot);
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.picker.is_none() && search.is_focused(w));
            assert_eq!(s.library_search.value(c), "text");
            assert_eq!(s.library_search.selection(c), Some((0, 1)));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
    }

    #[gpui::test]
    fn library_home_end_reveals_filtered_insertable_edges_and_preserves_query(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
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
            settle(cx);
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                settle(cx);
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input("files");
            settle(cx);
            let (first, last, search, original) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                let mut entries = s.library_results(c).into_iter().filter(|e| e.can_insert());
                let first = entries.next().unwrap();
                let last = entries.next_back().expect("multiple authorable results");
                let d = s.document.editable().unwrap();
                (
                    s.library_rows[&(first.id, first.version)].clone(),
                    s.library_rows[&(last.id, last.version)].clone(),
                    search,
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.target_after_selection().slot,
                    ),
                )
            });
            cx.simulate_keystrokes("down");
            settle(cx);
            cx.update(|w, _| assert!(first.is_focused(w) && first.is_rendered(w)));
            for (key, expected, marker) in [
                ("end", &last, "LIBRARY_END_DID_NOT_LAND_LAST"),
                ("home", &first, "LIBRARY_HOME_DID_NOT_LAND_FIRST"),
            ] {
                cx.simulate_keystrokes(key);
                settle(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(
                        expected.is_focused(w) && expected.is_rendered(w),
                        "{marker}"
                    );
                    let (slot, _) = s
                        .library_stops(c)
                        .find(|(_, handle)| *handle == expected)
                        .unwrap();
                    let mut row = s.library_scroll.bounds_for_item(slot).unwrap();
                    row.origin += s.library_scroll.offset();
                    assert!(s.library_scroll.bounds().contains(&row.center()));
                    assert!(s.picker.is_none());
                });
            }
            cx.simulate_keystrokes("ctrl-up");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.library_search.value(c) == "files");
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.target_after_selection().slot
                    ),
                    original
                );
            });
        }
    }

    #[gpui::test]
    fn library_clear_matching_query_restores_search(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            w.activate_window();
            c.notify();
        });
        let toggle = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
            toggle(cx);
        }
        toggle(cx);
        cx.simulate_input("text.trim");
        cx.run_until_parked();
        let before = studio.read_with(cx, |s, c| {
            assert!(!s.library_results(c).is_empty());
            s.library_results(c).len()
        });
        let clear = cx.debug_bounds("library-clear-query").unwrap();
        cx.simulate_click(clear.center(), Default::default());
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_search.value(c).is_empty());
            assert!(s.library_search.focus_handle(c).is_focused(w));
            assert!(s.library_results(c).len() > before);
        });
    }

    #[gpui::test]
    fn wide_library_pins_visible_family_without_occluding_results(cx: &mut TestAppContext) {
        use crate::catalog::Group;
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(640.)));
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            w.activate_window();
            c.notify();
        });
        let toggle = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
            toggle(cx);
        }
        toggle(cx);
        let (first, next, slot, search) = studio.read_with(cx, |s, c| {
            let entries = s.library_results(c);
            let first = entries[0].group;
            let next_index = entries
                .iter()
                .position(|entry| entry.group != first)
                .unwrap();
            (
                first,
                entries[next_index].group,
                next_index + 1,
                s.library_search.focus_handle(c),
            )
        });
        let marker = |group| match group {
            Group::System => "library-pinned-family-System",
            Group::Desktop => "library-pinned-family-Desktop",
            Group::Browser => "library-pinned-family-Browser",
            Group::File => "library-pinned-family-File",
            Group::Excel => "library-pinned-family-Excel",
            Group::Pdf => "library-pinned-family-Pdf",
            Group::Text => "library-pinned-family-Text",
            Group::Data => "library-pinned-family-Data",
            Group::Clipboard => "library-pinned-family-Clipboard",
        };
        let context = cx
            .debug_bounds("library-family-context")
            .expect("visible real heading is not repeated in the context strip");
        assert!(cx.debug_bounds(marker(first)).is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(context.bottom() <= s.library_scroll.bounds().top());
            assert!(search.is_focused(w) && s.picker.is_none());
        });
        cx.update(|w, c| {
            studio
                .read(c)
                .library_scroll
                .scroll_to_top_of_item(slot + 1);
            w.refresh();
            w.draw(c).clear(c);
        });
        let pinned = cx
            .debug_bounds(marker(next))
            .expect("pinned family follows actual scroll");
        assert!(cx.debug_bounds("library-family-context").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(pinned.bottom() <= s.library_scroll.bounds().top());
            assert!(search.is_focused(w) && s.picker.is_none());
        });
        cx.simulate_input("text.trim");
        cx.run_until_parked();
        assert!(cx.debug_bounds(marker(next)).is_none());
        assert!(cx.debug_bounds("library-family-context").is_none());
        assert!(cx.debug_bounds("library-text.trim").is_some());
    }

    #[gpui::test]
    fn library_keyboard_pages_by_insertable_family_without_activating(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            cx.run_until_parked();
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            let (search, original) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                let draft = s.document.editable().unwrap();
                (
                    search,
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            cx.simulate_input("text.trim");
            cx.run_until_parked();
            cx.simulate_keystrokes("ctrl-pagedown ctrl-pageup");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "text.trim");
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.run_until_parked();
            for (keys, id) in [
                ("ctrl-pagedown", "csv.read"),
                ("ctrl-pagedown", "file.read_text"),
                ("ctrl-pageup", "csv.read"),
            ] {
                cx.simulate_keystrokes(keys);
                cx.run_until_parked();
                let row = cx
                    .debug_bounds(match id {
                        "csv.read" => "library-csv.read",
                        _ => "library-file.read_text",
                    })
                    .unwrap();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let focus = &s.library_rows[&(id, 1)];
                    assert!(focus.is_focused(w) && focus.is_rendered(w));
                    let viewport = s.library_scroll.bounds();
                    assert!(viewport.contains(&row.center()));
                    assert!(s.library_search.value(c).is_empty() && s.picker.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(
                        (draft.workflow_bytes(), draft.editor().history_state()),
                        original
                    );
                });
            }
        }
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod empty_clear_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    #[test]
    fn clear_search_is_fallback_only_when_the_existing_family_repair_is_unavailable() {
        use EmptyLibraryAction::{ClearQuery, WidenFamily};
        let action = |query: &'static str| EmptyLibraryAction::for_query(Locale::En, query);
        assert!(action(" ").is_none() && action("text.trim").is_none());
        assert!(action("unknown scope / text.trim").is_some_and(|p| p == (ClearQuery, "")));
        assert!(
            action("Files & folders / text.trim").is_some_and(|p| p == (WidenFamily, "text.trim"))
        );
    }

    fn refresh(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
        cx.run_until_parked();
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        refresh(cx);
    }

    #[gpui::test]
    fn readonly_library_recovers_empty_search_in_memory_and_keeps_catalog_browse_read_only(
        cx: &mut TestAppContext,
    ) {
        const FUTURE: &[u8] =
            include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::ReadOnly(workflow) = decode(FUTURE).unwrap() else {
                panic!("SETUP: bundled future workflow decodes read-only");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                // Install the canonically decoded read-only document without
                // creating a file or exercising the Open chooser.
                s.replace_document(
                    Document::ReadOnly {
                        path: std::path::PathBuf::from("read-only.lwflow"),
                        workflow,
                    },
                    "",
                    w,
                    c,
                );
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            refresh(cx);
            let is_visible = cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w));
            if is_visible {
                let trigger = cx
                    .debug_bounds("toggle-actions")
                    .expect("R4 Actions header toggle");
                cx.simulate_click(trigger.center(), gpui::Modifiers::none());
                refresh(cx);
            }
            let trigger = cx
                .debug_bounds("toggle-actions")
                .expect("R4 named Actions strip reentry");
            cx.simulate_click(trigger.center(), gpui::Modifiers::none());
            refresh(cx);
            cx.simulate_input("unknown catalog catalog-family-147 / text.replace");
            refresh(cx);
            let (session, search) = cx.update(|w, c| {
                let s = studio.read(c);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("SETUP: canonically decoded read-only workflow");
                };
                let search = s.library_search.focus_handle(c);
                assert!(search.is_rendered(w) && search.is_focused(w));
                assert_eq!(workflow.original_bytes(), FUTURE);
                assert!(s.library_results(c).is_empty());
                assert!(s.picker.is_none() && s.settings.is_none() && !s.file_busy);
                (s.document_session.clone(), search)
            });
            assert!(cx.debug_bounds("library-can-add").is_none());
            let hit = cx
                .debug_bounds("library-clear-search")
                .expect("read-only Catalog browsing must recover from a no-match query");
            assert!(hit.size.width > px(0.) && hit.size.height > px(0.));
            assert!(hit.origin.x >= px(0.) && hit.origin.y >= px(0.));
            assert!(hit.right() <= px(width) && hit.bottom() <= px(height));
            if dark {
                cx.simulate_mouse_down(hit.center(), MouseButton::Left, Default::default());
                cx.update(|w, c| w.focus(&search, c));
                press(cx, "ctrl-a");
                let replacement = "second unknown catalog scope / text.trim";
                cx.simulate_input(replacement);
                refresh(cx);
                let fresh = cx.debug_bounds("library-clear-search").unwrap();
                assert!(fresh.contains(&hit.center()));
                cx.simulate_mouse_up(hit.center(), MouseButton::Left, Default::default());
                refresh(cx);
                cx.update(|_, c| {
                    let s = studio.read(c);
                    assert_eq!(s.library_search.value(c), replacement);
                    assert!(s.library_results(c).is_empty());
                });
                cx.simulate_click(fresh.center(), gpui::Modifiers::none());
                refresh(cx);
            } else {
                press(cx, "tab");
                press(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("search recovery cannot change the workflow mode");
                };
                assert_eq!(workflow.original_bytes(), FUTURE);
                assert!(Rc::ptr_eq(&session, &s.document_session));
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "");
                assert!(!s.library_results(c).is_empty());
                assert!(s.picker.is_none() && s.settings.is_none() && !s.file_busy);
            });
            cx.simulate_input("text.replace");
            refresh(cx);
            assert!(cx.debug_bounds("library-clear-search").is_none());
            assert!(cx.debug_bounds("library-text.replace").is_none());
            assert!(cx.debug_bounds("library-query-fields").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    search.is_focused(w)
                        && s.library_results(c)
                            .iter()
                            .any(|entry| entry.id == "text.replace")
                );
            });
            press(cx, "enter");
            cx.update(|_, c| {
                let s = studio.read(c);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("Catalog Search cannot enable authoring");
                };
                assert!(Rc::ptr_eq(&session, &s.document_session));
                assert_eq!(workflow.original_bytes(), FUTURE);
                assert!(s.picker.is_none() && s.settings.is_none() && !s.file_busy);
            });
            assert!(!cx.did_prompt_for_paths());
        }
    }

    #[gpui::test]
    fn r3_empty_library_clear_restores_same_search_and_refuses_retired_press(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: typed authoring workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            refresh(cx);
            let toggle = |cx: &mut VisualTestContext| {
                press(cx, "ctrl-k");
                cx.simulate_input("view.actions");
                press(cx, "enter");
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input("unrelated scope / text.trim");
            refresh(cx);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && s.library_results(c).is_empty());
                let d = s.document.editable().unwrap();
                (
                    search,
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            assert!(cx.debug_bounds("library-widen-search").is_none());
            let pressed = cx
                .debug_bounds("library-clear-search")
                .expect("actual no-match Clear");
            assert!(pressed.right() <= px(width) && pressed.bottom() <= px(height));
            cx.simulate_mouse_down(pressed.center(), MouseButton::Left, Default::default());
            // Isolate repaint retirement without assuming what the platform
            // does to keyboard focus when a pointer press starts.
            cx.update(|w, c| w.focus(&search, c));
            press(cx, "ctrl-a");
            cx.simulate_input("other unknown scope / text.trim");
            refresh(cx);
            let fresh = cx
                .debug_bounds("library-clear-search")
                .expect("the replacement query still has Clear");
            assert!(fresh.contains(&pressed.center()));
            cx.simulate_mouse_up(pressed.center(), MouseButton::Left, Default::default());
            refresh(cx);
            cx.update(|_, c| {
                let s = studio.read(c);
                assert_eq!(s.library_search.value(c), "other unknown scope / text.trim");
                assert!(s.picker.is_none());
            });
            if dark {
                cx.simulate_click(fresh.center(), Default::default());
                refresh(cx);
            } else {
                cx.update(|w, c| w.focus(&search, c));
                press(cx, "tab");
                press(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "");
                assert!(
                    s.library_results(c)
                        .iter()
                        .any(|entry| entry.id == "text.trim" && entry.can_insert())
                );
                assert!(s.picker.is_none());
                assert_eq!(d.target_after_selection().slot, slot);
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            assert!(cx.debug_bounds("library-clear-search").is_none());
            cx.simulate_input("text.trim");
            refresh(cx);
            press(cx, "down");
            press(cx, "enter");
            cx.update(|_, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                assert!(matches!(picker.phase, Phase::Bindings(_)));
                assert_eq!(picker.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none() && s.library_rows[&("text.trim", 1)].is_focused(w));
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
