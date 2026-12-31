// The panel and the contextual picker share the same bounded catalog projection.
use super::*;
use crate::catalog::{Msg, fold_search};
pub(super) use families::{EVERY_ACTION, Families, FilterView, check, groups};
use std::hash::{Hash, Hasher};

#[path = "library/families.rs"]
mod families;
#[path = "library/family_navigation.rs"]
mod family_navigation;
#[path = "library/icons.rs"]
pub(super) mod icons;
#[path = "library/live_status.rs"]
mod live_status;
pub(super) use live_status::polite;
#[path = "library/panel.rs"]
mod panel;
#[path = "library/run_support.rs"]
mod run_support;
pub(super) use run_support::RunSupport;

#[cfg(test)]
#[path = "library/test_presses.rs"]
mod test_presses;
#[cfg(test)]
pub(super) use test_presses::{double_click, toggle_every_action};

#[path = "library/discovery.rs"]
pub(in crate::studio) mod discovery;
pub(super) use discovery::*;

pub(super) const LOOP_ONLY: Msg = Msg::Source("Inside a loop only", "Chỉ trong vòng lặp");
pub(super) const CHOOSE_LOOP: Msg = Msg::Source(
    "Choose a + inside a For each loop.",
    "Chọn dấu + bên trong vòng lặp Lặp từng phần tử.",
);

pub(super) fn control_description(kind: Control) -> Msg {
    match kind {
        Control::Stop => Msg::Source(
            "When this step runs, it ends the entire workflow, even from a subflow.",
            "Khi chạy đến bước này, toàn bộ quy trình kết thúc, kể cả khi bước này ở trong quy trình con.",
        ),
        Control::Break => Msg::Source(
            "Leave the innermost loop and run the step after it.",
            "Thoát vòng lặp trong cùng và chạy bước sau vòng lặp đó.",
        ),
        Control::Continue => Msg::Source(
            "Skip the rest of this item and move to the next item in the innermost loop.",
            "Bỏ qua các bước còn lại của phần tử này và chuyển sang phần tử tiếp theo trong vòng lặp trong cùng.",
        ),
    }
}

impl Entry {
    pub(super) fn control_leaf(&self) -> Option<Control> {
        [Control::Stop, Control::Break, Control::Continue]
            .into_iter()
            .find(|kind| self.version == 1 && self.id == kind.catalog_id())
    }

    pub(super) fn needs_loop(&self) -> bool {
        matches!(
            self.control_leaf(),
            Some(Control::Break | Control::Continue)
        )
    }
}

/// Preserve the original selector when only one profile has a row.
pub(super) fn row_selector(prefix: &str, entry: &Entry) -> String {
    if entry.version == lensweft_catalog::HTTP_TABLE_VERSION && entry.http_get()
        || entry.version > 1 && crate::catalog::registered_entry(entry.id, 1).is_some()
    {
        format!("{prefix}-{}@{}", entry.id, entry.version)
    } else {
        format!("{prefix}-{}", entry.id)
    }
}

/// Library, search, Steps, Flowchart and Properties all resolve here. R3 owns
/// the semantic name; neither a title nor workflow data is an asset path.
pub(super) fn library_icon(entry: &Entry) -> Icon {
    if entry.compares_tables() {
        return icons::compare_tables();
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
        "browser" => Icon::Globe,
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
        "globe" | "network" => Icon::Globe,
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

struct DragPreview(Theme, &'static str, &'static Entry);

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
            .child(library_icon(self.2).glyph(theme.ink))
            .child(self.1)
    }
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
            Self::ShowViewOnly => SHOW_ANYWAY,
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
        let listed = studio.library_results(cx).len();
        // Show what fits these words but cannot run yet: also beside other
        // matches, because the hidden one may be the one that was meant.
        if studio.library_runs_only()
            && listed < studio.library_catalog_results(cx).len()
            && (listed == 0 || !query.trim().is_empty())
        {
            return Some((EmptyLibraryAction::ShowViewOnly, query));
        }
        // The family choice hides every match, so undo that choice.
        if studio.library_family().is_some()
            && listed == 0
            && !(Filter {
                locale: studio.locale,
                group: None,
            })
            .results(query)
            .is_empty()
        {
            return Some((EmptyLibraryAction::AllFamilies, query));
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

struct LibraryQueryFields {
    entry: &'static Entry,
    draft: DraftPin,
    target: Target,
    search: FocusHandle,
    query: String,
    locale: Locale,
    runs_only: bool,
}

impl Studio {
    fn library_catalog_results(&self, cx: &App) -> Vec<&'static Entry> {
        Filter {
            locale: self.locale,
            group: self.library_family(),
        }
        .results(self.library_search.value(cx))
    }

    /// The list offers what runs. The filter menu shows the rest too.
    fn library_runs_only(&self) -> bool {
        !self.library_show_all
    }

    pub(super) fn library_results(&self, cx: &App) -> Vec<&'static Entry> {
        listed(
            self.library_catalog_results(cx),
            self.library_show_all,
            self.library_family().is_none(),
            self.library_search.value(cx),
            self.locale,
        )
    }

    pub(super) fn library_shows(&self, entry: &Entry) -> bool {
        self.library_show_all || runs(entry)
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
            self.reveal_library_slot(slot);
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
            self.reveal_library_slot(slot);
            cx.notify();
        }
    }

    pub(super) fn move_library(&self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_waits(cx)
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
            self.reveal_library_slot(slot);
        }
        window.focus(handle, cx);
        cx.notify();
    }

    fn library_key_navigation_current(&self, window: &Window, cx: &App) -> bool {
        self.document.editable().is_some() && self.library_search_navigation_current(window, cx)
    }

    fn library_search_navigation_current(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.list_waits(cx)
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
            self.library_show_all = true;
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
        reason: SharedString,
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
            .px_3()
            .border_color(rgb(theme.button_edge))
            .child(caption)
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

    /// Rows that can only be looked at take no focus, so a page of the list is
    /// the way to them without the pointer.
    fn page_library(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let down = match event.keystroke.key.as_str() {
            "pageup" => false,
            "pagedown" => true,
            _ => return false,
        };
        if event.keystroke.modifiers.modified() || !self.library_key_navigation_current(window, cx)
        {
            return false;
        }
        let scroll = &self.library_scroll;
        let page = (scroll.bounds().size.height - px(metrics::ROW_COMFORTABLE)).max(px(1.));
        let now = scroll.offset();
        let y = if down { now.y - page } else { now.y + page };
        scroll.set_offset(point(now.x, y.clamp(-scroll.max_offset().y, px(0.))));
        cx.notify();
        true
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
        if self.list_waits(cx)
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
        if self.form_is_open() {
            // The new step goes where the one that is filled in would go.
            let picker = self.picker.as_ref().filter(|picker| picker.adds());
            let place = picker.map(|picker| Box::new(picker.target.clone()));
            self.leave_form(form_leaving::Destination::Action(entry, place), window, cx);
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
        self.stage_entry(entry, target, window, cx);
    }

    /// Validate the actual destination for both the pointer and keyboard paths.
    pub(super) fn stage_entry(
        &mut self,
        entry: &'static Entry,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.needs_loop() && !target.in_loop() {
            self.set_notice(CHOOSE_LOOP, true);
            cx.notify();
            return;
        }
        self.open_picker(
            target,
            window.focused(cx),
            entry.uses_binding_form() || entry.is_control() || entry.compares_tables(),
            window,
            cx,
        );
        if entry.compares_tables() {
            self.begin_compare(window, cx);
            self.retain_refused_library_action(entry, cx);
        } else if entry.uses_binding_form() {
            self.configure_bindings(entry, file_form::FormMode::Insert, window, cx);
            self.retain_refused_library_action(entry, cx);
        } else if entry.is_control() {
            self.configure_control(entry, window, cx);
            self.retain_refused_library_action(entry, cx);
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
        if self.list_waits(cx) {
            return element;
        }
        let in_loop = target.in_loop();
        let workflow = target.slot.workflow.clone();
        let revision = target.slot.revision;
        // GPUI hitboxes already include canvas zoom, pan and clipping.
        element
            .drag_over::<LibraryDrag>(move |style, drag, window, _| {
                if !window.is_window_active()
                    || drag.workflow != workflow
                    || drag.revision != revision
                    || (drag.entry.needs_loop() && !in_loop)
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
            runs_only: self.library_runs_only(),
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
            || offer.runs_only != self.library_runs_only()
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
            .child(Icon::Info.glyph(theme.ink).size(px(14.)))
            .when(!single, |button| button.child(caption))
            .on_action(cx.listener(move |studio, _: &ActivateChoice, w, c| {
                studio.open_library_query_fields(&key, w, c);
            }))
            .on_click(cx.listener(move |studio, _, w, c| {
                studio.open_library_query_fields(&offer, w, c);
            }))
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
        assert_eq!(
            widen(Locale::En, "Files & folders / browser.navigate"),
            Some("browser.navigate")
        );
        for refused in [
            "Unknown family / text.trim",
            "Files & folders /",
            "Files & folders / no-such-action",
            "Files & folders / browser.back",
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
            if row.id == crate::catalog::TRY_ID {
                // R3 has no entry of its own for a Try.
                assert_eq!(path, super::icons::glyph(row.id).unwrap().asset());
            } else if row.id == crate::catalog::LOOP_ID {
                assert_eq!(path, "refresh.svg");
            } else if row.compares_tables() {
                // It shares its Action with Join, but not its picture.
                assert_eq!(path, "equal.svg");
            } else if let Some(own) = super::icons::glyph(row.id) {
                // The catalog names "validate" for sums, lists and comparisons.
                assert_eq!(path, own.asset(), "{}", row.id);
                assert_ne!(path, "validate.svg", "{}", row.id);
            } else {
                let entry = lensweft_catalog::resolve(row.id, Some(row.version)).unwrap();
                if row.id == crate::catalog::BROWSER_LAUNCH_ID {
                    // The catalog's browser icon uses the bundled web glyph.
                    assert_eq!((entry.icon, path), ("browser", "globe.svg"));
                } else if row.http_get() {
                    assert_eq!((entry.icon, path), ("network", "globe.svg"));
                } else {
                    assert_eq!(path, format!("{}.svg", entry.icon), "{}", row.id);
                }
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
        assert_eq!(checked, 107); // 103 insertable and 4 view-only.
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
                    (Group::Browser, 9),
                    (Group::File, 12),
                    (Group::Excel, 7),
                    (Group::Pdf, 3),
                    (Group::Text, 25),
                    (Group::Data, 32),
                    (Group::Flow, 6),
                    (Group::Clipboard, 2),
                ]
            );
            assert!(
                entries
                    .iter()
                    .any(|entry| entry.group == Group::Data && entry.http_get())
            );
            let ids: Vec<_> = entries.iter().map(|e| (e.id, e.version)).collect();
            assert_eq!(
                ids.iter().collect::<std::collections::HashSet<_>>().len(),
                107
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
            let browser: Vec<_> = entries
                .iter()
                .filter(|entry| entry.group == Group::Browser)
                .map(|entry| {
                    (
                        entry.id,
                        entry.version,
                        entry.can_insert(),
                        super::RunSupport::of(entry),
                    )
                })
                .collect();
            use super::RunSupport::EditOnly;
            assert_eq!(
                browser,
                [
                    ("browser.launch", 1, true, EditOnly),
                    ("browser.wait", 1, true, EditOnly),
                    ("browser.get_text", 1, true, EditOnly),
                    ("browser.extract_table", 1, true, EditOnly),
                    ("browser.close", 1, true, EditOnly),
                    ("browser.navigate", 1, true, EditOnly),
                    ("browser.back", 1, false, EditOnly),
                    ("browser.forward", 1, false, EditOnly),
                    ("browser.reload", 1, false, EditOnly),
                ]
            );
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
                    (crate::catalog::SET_VARIABLE_ID, 3),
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
                    (
                        lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
                        lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION
                    ),
                    lensweft_editor::script::PYTHON_STEP,
                    ("data.join", lensweft_catalog::COMPARE_VERSION),
                    (
                        lensweft_catalog::HTTP_REQUEST_ID,
                        lensweft_catalog::HTTP_GET_VERSION,
                    ),
                    (
                        lensweft_catalog::HTTP_REQUEST_ID,
                        lensweft_catalog::HTTP_TABLE_VERSION,
                    ),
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
            assert_eq!(entries.iter().filter(|e| e.can_insert()).count(), 103);
            assert!(entries.iter().skip(1).all(|e| e.bind("sample").is_err()));
        }
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
#[path = "library/panel_test.rs"]
mod panel_test;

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

            // This action cannot be added, so it is not in the list at first.
            toggle_every_action(&studio, cx);
            cx.simulate_input("browser.back");
            settle(cx);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                let rows = s.library_results(c);
                let [entry] = rows.as_slice() else {
                    panic!("SETUP: exact view-only browser action match");
                };
                assert_eq!(entry.id, "browser.back");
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
                assert_eq!(s.library_search.value(c), "browser.back");
            });

            press(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            press(cx, "down");
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().expect("explicit row activation");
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
                w.focus(s.trigger(Side::Left, w), c);
                c.notify();
            });
            cx.run_until_parked();
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                cx.simulate_keystrokes("ctrl-b");
            }
            cx.simulate_keystrokes("ctrl-b");
            cx.simulate_input("unknown-library-entry-b614");
            cx.run_until_parked();
            let (search, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && !s.library_show_all);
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
            cx.simulate_input("browser.back");
            cx.simulate_keystrokes("home shift-right");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.library_results(c).is_empty());
                assert!(matches!(s.library_catalog_results(c).as_slice(), [entry]
                    if entry.id == "browser.back" && !entry.can_insert()));
            });
            assert!(cx.debug_bounds("library-clear-search").is_none());
            let show = cx
                .debug_bounds("library-show-view-only")
                .expect("a match that cannot run yet is offered back, not cleared");
            assert!(show.size.width > px(0.) && show.size.height > px(0.));
            assert!(show.right() <= px(width) && show.bottom() <= px(height));
            if dark {
                cx.simulate_click(show.center(), Default::default());
            } else {
                cx.simulate_keystrokes("tab tab enter");
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.library_search.focus_handle(c) == search);
                assert!(s.library_show_all && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "browser.back");
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert!(matches!(s.library_results(c).as_slice(), [entry]
                    if entry.id == "browser.back" && !entry.can_insert()));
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
    fn r3_library_filter_keeps_query_and_requires_explicit_typed_selection(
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
            // The whole list is there to browse and says no number.
            assert!(cx.debug_bounds("library-catalog-inventory").is_none());
            let runs = cx.update(|_, c| studio.read(c).library_results(c).len());
            toggle_every_action(&studio, cx);
            cx.update(|_, c| {
                let s = studio.read(c);
                let entries = s.library_results(c);
                assert!(runs > 0 && runs < entries.len());
                assert!(entries.iter().any(|entry| !entry.can_insert()));
            });
            assert!(cx.debug_bounds("library-catalog-inventory").is_none());
            cx.simulate_input("browser.navigate");
            press(cx, "home");
            press(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                assert!(
                    s.library_results(c)
                        .iter()
                        .any(|e| e.id == "browser.navigate"
                            && e.can_insert()
                            && RunSupport::of(e) == RunSupport::EditOnly)
                );
                let d = s.document.editable().unwrap();
                (
                    search,
                    d.target_after_selection().slot,
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            let control = cx
                .debug_bounds("library-filter")
                .expect("the one filter button of the panel");
            assert!(control.left() >= px(0.) && control.right() <= px(width));
            assert!(control.top() >= px(0.) && control.bottom() <= px(height));
            for on in [false, true, false] {
                toggle_every_action(&studio, cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert_eq!(s.library_results(c).is_empty(), !on);
                    assert!(s.picker.is_none());
                    assert_eq!(s.library_search.value(c), "browser.navigate");
                    assert_eq!(s.library_search.selection(c), Some((0, 1)));
                    assert_eq!(s.library_search.focus_handle(c), search);
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let all = locale.label(SHOW_ALL);
                    assert_eq!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            node["aria"]["role"] == "Button"
                                && node["aria"]["label"]
                                    .as_str()
                                    .is_some_and(|label| label.ends_with(all))
                                && !node["aria"]["expanded"].is_null()
                        }),
                        on,
                        "the filter button says what it adds"
                    );
                });
            }
            cx.update(|w, _| assert!(search.is_focused(w)));
            press(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            press(cx, "down");
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().expect("explicit row activation");
                let Phase::Bindings(form) = &p.phase else {
                    panic!("canonical typed Trim configuration");
                };
                assert!(!s.library_show_all && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none() && !s.library_show_all);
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
                cx.simulate_keystrokes("tab tab");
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
            Group::Flow => "library-pinned-family-Flow",
            Group::Clipboard => "library-pinned-family-Clipboard",
        };
        // A heading in view is not repeated above the list.
        assert!(cx.debug_bounds(marker(first)).is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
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
        cx.update(|w, c| {
            let s = studio.read(c);
            // It lies over the first row of the list, not in a strip of its own.
            let view = s.library_scroll.bounds();
            assert!(pinned.top() == view.top() && pinned.size.height < px(36.));
            assert!(search.is_focused(w) && s.picker.is_none());
        });
        cx.simulate_input("text.trim");
        cx.run_until_parked();
        assert!(cx.debug_bounds(marker(next)).is_none());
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
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                cx.simulate_keystrokes("ctrl-b");
                refresh(cx);
            }
            cx.simulate_keystrokes("ctrl-b");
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
