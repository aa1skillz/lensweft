//! Session-local navigation. No scanning, path persistence or secondary editor:
//! all replacements use the existing document, discard and Save As paths.
use super::{
    ChooseSetting, DraftPin, Studio, button_base,
    commands::tip,
    onboarding::Example,
    settings::{Settings, dialog_shell},
};
use crate::{
    catalog::{Msg, Pattern, fold_search},
    input::TextInput,
    model::{Document, Draft},
    style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};
use gpui::{
    Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding, KeyDownEvent, Modifiers,
    NoAction, Subscription, Window, div, prelude::*, px, rgb,
};
use std::{path::PathBuf, rc::Rc};

#[cfg(test)]
#[path = "workflow_manager_test.rs"]
mod tests;

const RECENT_LIMIT: usize = 6;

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

const AUTHORED_WORKFLOW_NAME: Msg = Msg::Source("Workflow name", "Tên quy trình");
const WORKFLOW_ID: Msg = Msg::Source("Workflow ID", "Mã quy trình");
const FIND: Msg = Msg::Source("Find workflows", "Tìm quy trình");
const NO_MATCH: Msg = Msg::Source("No matching workflows", "Không tìm thấy quy trình");

struct ManagerView {
    session: Rc<()>,
    draft: Option<DraftPin>,
    current: Option<PathBuf>,
    recent: Vec<PathBuf>,
    search: Option<Search>,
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

impl Settings {
    fn manager_view(&self) -> Option<&ManagerView> {
        self.rows.first()?.manager.as_deref()
    }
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

    pub(super) fn remember_workflow(&mut self) {
        let Some(path) = self.document.path() else {
            return;
        };
        self.recent_workflows.retain(|entry| entry != path);
        self.recent_workflows.insert(0, path.to_owned());
        self.recent_workflows.truncate(RECENT_LIMIT);
    }

    pub(super) fn workspace_items(&self, page: Page) -> Vec<Item> {
        let label = |msg| self.locale.label(msg);
        match page {
            Page::Welcome | Page::Resources => self.onboarding_items(page),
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
                    session: self.document_session.clone(),
                    draft: DraftPin::current(self),
                    current: self.document.path().map(PathBuf::from),
                    recent: self.recent_workflows.clone(),
                    search: None,
                }));
                rows.extend([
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

    fn before_replacing(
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
        if self.document.editable().is_some_and(Draft::is_dirty) {
            self.confirm_discard_with_cancel(
                self.locale.label(Msg::Source(
                    "Open another workflow? This draft has unsaved changes.",
                    "Mở quy trình khác? Bản nháp này có thay đổi chưa lưu.",
                )),
                true,
                window,
                cx,
                replace,
                cancel,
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

    // Only an ordinary dirty Browse Recent gets a Cancel continuation. Search,
    // a clean draft, and non-Recent workspace controls keep the existing route.
    pub(super) fn request_open_dirty_browse_recent(
        &mut self,
        index: usize,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &self.settings else {
            return false;
        };
        let Some(view) = state.manager_view() else {
            return false;
        };
        if view.search.is_some() || !self.document.editable().is_some_and(Draft::is_dirty) {
            return false;
        }
        if self.workspace_obscured()
            || self.file_busy
            || !view.current(self)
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

        let Some(mut held) = self.settings.take() else {
            return true;
        };
        // Settings is the allowed incumbent. Check the normal Studio gate
        // for any other modal before changing focus or offering the prompt.
        if self.blocked(cx) {
            self.settings = Some(held);
            return true;
        }
        let caller = held.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        let path = path.to_owned();
        let cancel_path = path.clone();
        self.before_replacing_with_cancel(
            window,
            cx,
            move |this, w, c| this.load_file(path, w, c),
            move |this, w, c| {
                if this.blocked(c)
                    || this.workspace_obscured()
                    || !caller.is_rendered(w)
                    || !caller.is_focused(w)
                    || !held.manager_view().is_some_and(|view| view.current(this))
                    || !matches!(
                        held.rows.get(index).map(|row| &row.intent),
                        Some(Intent::Recent(current)) if current == &cancel_path
                    )
                {
                    return;
                }
                // Keep the visit and Back trail, but retire every painted
                // handle and its pointer identity before rendering again.
                held.controls = (0..held.controls.len()).map(|_| c.focus_handle()).collect();
                held.scroll = gpui::ScrollHandle::new();
                w.focus(&held.controls[index], c);
                held.reveal_setting_row(w);
                this.settings = Some(held);
            },
        );
        true
    }

    pub(super) fn start_example(
        &mut self,
        example: Example,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        // Decode before asking to discard. A bad template must not disturb
        // the existing document or transfer ownership of a sample file.
        match example.draft() {
            Ok(workflow) if workflow.path().is_none() => {
                let document = Document::Editable(Box::new(Draft::from_template(workflow)));
                self.before_replacing(window, cx, move |this, w, c| {
                    this.replace_document(document, this.locale.label(Msg::ManagerStart), w, c);
                });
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
            view.search = Some(search);
        }
        let search = view.search.as_mut().expect("active Manager search");
        search.query = search.input.read(cx).value().to_owned();
        let needle = fold_search(search.query.trim());
        // The current editable workflow contributes search text only. Never
        // resolve an Open target from metadata or inspect inactive Recents.
        rows.retain(|row| {
            matches!(row.intent, Intent::Close | Intent::Recent(_))
                && (fold_search(&row.label).contains(&needle)
                    || fold_search(&row.detail).contains(&needle)
                    || row
                        .find_identity
                        .as_ref()
                        .is_some_and(|identity| identity.matches(&needle)))
        });
        let mut field = Item::new(self.locale.label(FIND), "", Intent::Search);
        let focus = search.input.focus_handle(cx);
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
                let field = search.input.read(cx);
                if field.is_composing() || field.value() != search.query {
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
        self.choose_setting(index, window, cx);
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
        if key.key == "f"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    ..Default::default()
                })
        {
            self.start_manager_search(origin, window, cx);
        } else if key.modifiers == Modifiers::default() && matches!(key.key.as_str(), "up" | "down")
        {
            if state
                .manager_view()
                .and_then(|view| view.search.as_ref())
                .is_some_and(|search| search.input.read(cx).is_composing())
            {
                return;
            }
            self.focus_step(key.key == "up", window, cx);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn workspace_back_button(
        &self,
        to: Page,
        focus: &FocusHandle,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let back = self.locale.label(Msg::Back);
        let painted = focus.clone();
        button_base(theme, "workspace-back")
            .debug_selector(|| "workspace-back".into())
            .track_focus(focus)
            .aria_label(format!("{} · {}", back, self.locale.label(to.title())))
            .border_color(rgb(theme.control_outline))
            .px_4()
            .hover(move |d| d.bg(rgb(theme.hover)))
            .child(back)
            .on_click(cx.listener(move |this, _, w, c| {
                if !this.workspace_obscured()
                    && painted.is_rendered(w)
                    && this.settings.as_ref().is_some_and(|s| {
                        s.back_target() == Some(to) && s.controls.contains(&painted)
                    })
                {
                    this.workspace_back(w, c);
                }
            }))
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
        let back = state.back_target();
        let last = state.rows.len() + usize::from(back.is_some());
        let search = state.manager_view().and_then(|m| m.search.as_ref());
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
        let hint = match page {
            Page::Manager if search.is_some() => None,
            Page::Templates => Some(Msg::ManagerStart),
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
        let close_focus = state.controls[last].clone();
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
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_size(px(metrics::HEADING))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .when(page == Page::Manager, |d| {
                                let origin = state.controls[0].clone();
                                let find = self.locale.label(FIND);
                                d.child(
                                    button_base(theme, "manager-find")
                                        .debug_selector(|| "manager-find".into())
                                        .aria_label(format!("{find} · Ctrl+F"))
                                        .tooltip(tip(theme, find))
                                        .px_2()
                                        .border_color(rgb(theme.control_outline))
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
                                            .id("manager-no-matches")
                                            .role(gpui::Role::Status)
                                            .aria_label(message)
                                            .debug_selector(|| "manager-no-matches".into())
                                            .py_2()
                                            .text_color(rgb(theme.muted))
                                            .child(message),
                                    )
                                })
                                .into_any_element();
                        }
                        let painted = state.controls[i].clone();
                        let intent = item.intent.clone();
                        let summary = format!("{} · {}", item.label, item.detail);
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
                        let id = if (page == Page::Manager
                            && search.is_none()
                            && matches!(&intent, Intent::Recent(_)))
                            || identity.is_some()
                        {
                            gpui::ElementId::from(&painted)
                        } else {
                            gpui::ElementId::from(("workspace-row", i))
                        };
                        button_base(theme, id)
                            .debug_selector(move || format!("workspace-row-{i}"))
                            .track_focus(&state.controls[i])
                            .tooltip(tip(theme, &summary))
                            .aria_label(accessible)
                            .w_full()
                            .h(gpui::auto())
                            .px_3()
                            .py_2()
                            .border_color(rgb(theme.border))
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
                                            .text_ellipsis()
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
                                            .child(item.detail.clone()),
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
                            }))
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .when_some(back, |d, to| {
                        d.child(self.workspace_back_button(
                            to,
                            &state.controls[last - 1],
                            theme,
                            cx,
                        ))
                    })
                    .child(
                        button_base(theme, "workspace-close")
                            .debug_selector(|| "workspace-close".into())
                            .track_focus(&state.controls[last])
                            .aria_label(close)
                            .border_color(rgb(theme.control_outline))
                            .px_4()
                            .hover(move |d| d.bg(rgb(theme.hover)))
                            .child(close)
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.choose_workspace_control(last, &close_focus, None, w, c)
                            })),
                    ),
            )
    }
}
