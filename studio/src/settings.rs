// Workspace preferences are independent of the workflow and its command history.
use super::workflow_manager::{Intent, Item, Page as WorkspacePage};
use super::{
    DraftPin, Studio, button_base,
    palette::Command,
    preferences::Access,
    run_presentation::{self as run, PresentationPreference, RunPresentation, RunSettings},
    toggled,
};
use crate::{
    catalog::{Locale, Msg, Pattern},
    style::{Icon, Theme, metrics},
};
use gpui::{
    Context, FocusHandle, FontWeight, KeyBinding, MouseButton, NoAction, Pixels, Point, Role,
    Window, div, prelude::*, px, rgb,
};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Choice {
    Language(Locale),
    Dark(bool),
    Comfortable(bool),
    Cancel,
    Apply,
    Recover,
}

// Languages lead the keyboard order. The trailing actions stay stable
// relative to the last language, including the optional recovery action.
const THEME: usize = Locale::ALL.len();
const DENSITY: usize = THEME + 2;
pub(super) const CANCEL: usize = DENSITY + 2;
const APPLY: usize = CANCEL + 1;
pub(super) const RECOVER: usize = APPLY + 1;

fn choice(index: usize) -> Choice {
    match index {
        THEME => Choice::Dark(false),
        DENSITY => Choice::Comfortable(false),
        CANCEL => Choice::Cancel,
        APPLY => Choice::Apply,
        RECOVER => Choice::Recover,
        n if n == THEME + 1 => Choice::Dark(true),
        n if n == DENSITY + 1 => Choice::Comfortable(true),
        n => Choice::Language(Locale::ALL[n]),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Execution,
    #[cfg(test)]
    LabRun,
    About,
    Operations,
    Workspace(WorkspacePage),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WorkspaceBackTarget {
    Page(WorkspacePage),
    Operations,
}

struct Visit {
    from: WorkspacePage,
    to: Page,
    starter_details: Option<StarterDetailsReturn>,
    list_offset: Option<(Rc<()>, Point<Pixels>)>,
}

// A supported starter shelf round trip can carry only disclosure.
// A paint and focus handle are never preserved here.
struct StarterDetailsReturn {
    session: Rc<()>,
    draft: Option<DraftPin>,
}

impl StarterDetailsReturn {
    fn accepts(from: WorkspacePage, to: Page) -> bool {
        matches!(
            (from, to),
            (
                WorkspacePage::Templates,
                Page::Workspace(WorkspacePage::Resources | WorkspacePage::Manager)
            ) | (
                WorkspacePage::Resources,
                Page::Workspace(WorkspacePage::Templates)
            )
        )
    }

    fn matches(&self, studio: &Studio) -> bool {
        Rc::ptr_eq(&self.session, &studio.document_session)
            && match &self.draft {
                Some(pin) => pin.matches(studio),
                None => studio.document.editable().is_none(),
            }
    }
}

fn destination(intent: &Intent) -> Option<Page> {
    Some(match intent {
        Intent::Manager => Page::Workspace(WorkspacePage::Manager),
        Intent::Templates => Page::Workspace(WorkspacePage::Templates),
        Intent::Welcome => Page::Workspace(WorkspacePage::Welcome),
        Intent::Resources => Page::Workspace(WorkspacePage::Resources),
        Intent::Settings => Page::Appearance,
        Intent::ExecutionSettings => Page::Execution,
        Intent::About => Page::About,
        _ => return None,
    })
}

fn is_lab_page(page: Page) -> bool {
    #[cfg(test)]
    {
        page == Page::LabRun
    }
    #[cfg(not(test))]
    {
        let _ = page;
        false
    }
}

pub(super) const TEMPLATE_DETAILS_KEY_CONTEXT: &str = "TemplatesDetails";

struct TemplateDetailsKeys;
impl gpui::Global for TemplateDetailsKeys {}

pub(super) struct TemplateDetails {
    pub(super) paint: FocusHandle,
    pub(super) expanded: bool,
}

impl TemplateDetails {
    fn for_page(page: Page, cx: &mut Context<Studio>) -> Option<Self> {
        matches!(
            page,
            Page::Workspace(WorkspacePage::Templates | WorkspacePage::Resources)
        )
        .then(|| {
            if !cx.has_global::<TemplateDetailsKeys>() {
                // The inherited Settings action is for list rows. On this
                // button only, let GPUI synthesize a click for the exact
                // focus generation at native key release.
                cx.bind_keys([
                    KeyBinding::new("enter", NoAction, Some(TEMPLATE_DETAILS_KEY_CONTEXT)),
                    KeyBinding::new("space", NoAction, Some(TEMPLATE_DETAILS_KEY_CONTEXT)),
                    KeyBinding::new("escape", NoAction, Some(TEMPLATE_DETAILS_KEY_CONTEXT)),
                ]);
                cx.set_global(TemplateDetailsKeys);
            }
            Self {
                paint: cx.focus_handle(),
                expanded: false,
            }
        })
    }
}

pub(super) struct Settings {
    page: Page,
    trail: Vec<Visit>,
    operations_resource_return: Option<OperationsReturn>,
    restore: FocusHandle,
    pub(super) controls: Vec<FocusHandle>,
    pub(super) rows: Vec<Item>,
    pub(super) template_details: Option<TemplateDetails>,
    pub(super) run: RunSettings,
    #[cfg(test)]
    launch: Option<super::lab_run::Launch>,
    pub(super) scroll: gpui::ScrollHandle,
    locale: Locale,
    dark: bool,
    /// Dark or light was pressed on this page, whatever is shown now.
    theme_chosen: bool,
    comfortable: bool,
}

pub(super) struct ResourcesSearchReturn {
    visit: Settings,
    index: usize,
    session: Rc<()>,
    draft: Option<DraftPin>,
}

fn density_height(comfortable: bool) -> f32 {
    if comfortable {
        metrics::ROW_COMFORTABLE
    } else {
        metrics::ROW_COMPACT
    }
}

// A suspended passive visit retains no observation or execution state.
pub(super) struct OperationsReturn {
    restore: FocusHandle,
    scroll: gpui::ScrollHandle,
    document: std::rc::Rc<()>,
}

impl OperationsReturn {
    pub(super) fn matches(&self, studio: &Studio) -> bool {
        std::rc::Rc::ptr_eq(&self.document, &studio.document_session)
    }
}

impl Settings {
    pub(super) fn system_theme_changed(&mut self, dark: bool) {
        if !self.theme_chosen {
            self.dark = dark;
        }
    }

    // Sample only the staged values. Keep the dialog, Kit and Hero on the
    // committed appearance until Apply, including the language of Cancel.
    fn appearance_sample(&self) -> gpui::Div {
        let (theme, icon, mode) = if self.dark {
            (Theme::DARK, Icon::Moon, Msg::Dark)
        } else {
            (Theme::LIGHT, Icon::Sun, Msg::Light)
        };
        let density = if self.comfortable {
            Msg::Comfortable
        } else {
            Msg::Compact
        };
        let caption = format!(
            "{} · {} · {}",
            self.locale.name(),
            self.locale.label(mode),
            self.locale.label(density),
        );
        div()
            .debug_selector(|| "appearance-sample".into())
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .h(px(density_height(self.comfortable)))
            .px_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .bg(rgb(theme.panel))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(icon.glyph(theme.ink))
            .child(
                div()
                    .id("appearance-sample-caption")
                    .min_w_0()
                    .truncate()
                    .tooltip(super::commands::tip(theme, &caption))
                    .child(caption),
            )
    }

    pub(super) fn close_focus(&self, fallback: &FocusHandle, window: &Window) -> FocusHandle {
        // A resize can remove the palette caller (for example a dock splitter).
        if self.restore.is_rendered(window) {
            self.restore.clone()
        } else {
            fallback.clone()
        }
    }

    pub(super) fn back_target(&self) -> Option<WorkspacePage> {
        self.trail.last().map(|visit| visit.from)
    }

    pub(super) fn is_manager_workspace(&self) -> bool {
        self.page == Page::Workspace(WorkspacePage::Manager)
    }

    pub(super) fn workspace_back_target(&self) -> Option<WorkspaceBackTarget> {
        self.back_target()
            .map(WorkspaceBackTarget::Page)
            .or_else(|| {
                (self.page == Page::Workspace(WorkspacePage::Resources)
                    && self.operations_resource_return.is_some())
                .then_some(WorkspaceBackTarget::Operations)
            })
    }

    pub(super) fn execution_back(&self) -> Option<WorkspacePage> {
        // Only the settings page opened by an actual Workspace row owns
        // this route; a nested preview must close back into settings first.
        (self.page == Page::Execution && self.run.preview.is_none())
            .then(|| self.back_target())
            .flatten()
    }

    pub(super) fn is_lab_run(&self) -> bool {
        is_lab_page(self.page)
    }

    // Preserve the existing Cancel/Apply slots. A nested Back precedes the
    // optional recovery handle in storage; keyboard order moves recovery first.
    fn appearance_back(&self) -> Option<(WorkspacePage, usize)> {
        (self.page == Page::Appearance)
            .then(|| self.back_target().map(|page| (page, RECOVER)))
            .flatten()
    }

    pub(super) fn has_recovery(&self) -> bool {
        self.page == Page::Appearance
            && self.controls.len() == RECOVER + 1 + usize::from(self.appearance_back().is_some())
    }

    fn recovery_index(&self) -> Option<usize> {
        self.has_recovery().then(|| self.controls.len() - 1)
    }

    pub(super) fn reveal_setting_row(&self, window: &Window) {
        if self.page == Page::Appearance {
            let Some(index) = self
                .controls
                .iter()
                .position(|handle| handle.is_focused(window))
            else {
                return;
            };
            let language_rows = THEME.div_ceil(2);
            let row = if index < THEME {
                index / 2
            } else if index < DENSITY {
                language_rows
            } else if index < CANCEL {
                language_rows + 1
            } else if self.recovery_index() == Some(index) {
                // Recovery follows the status row; footer controls never scroll.
                language_rows + 3
            } else {
                return;
            };
            self.scroll.scroll_to_item(row);
            return;
        }
        let count = match self.page {
            #[cfg(test)]
            Page::LabRun => run::PREVIEW_CANCEL,
            Page::Execution if self.run.preview.is_some() => run::PREVIEW_CANCEL,
            Page::Execution => run::CANCEL,
            _ => self.rows.len(),
        };
        if let Some(index) = self
            .controls
            .iter()
            .take(count)
            .position(|handle| handle.is_focused(window))
        {
            self.scroll.scroll_to_item(index);
        }
    }
}

impl Studio {
    fn appearance_control_count(&self) -> usize {
        RECOVER + usize::from(self.preference_access() == Access::Corrupt)
    }

    pub(super) fn open_workspace(
        &mut self,
        page: WorkspacePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        self.open_page(Page::Workspace(page), restore, window, cx);
    }

    pub(super) fn open_operations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operations_blocked_by_live() {
            return;
        }
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        self.open_page(Page::Operations, restore, window, cx);
    }

    fn open_live_from_passive_operations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.take() else {
            return;
        };
        debug_assert!(settings.page == Page::Operations);
        let visit = OperationsReturn {
            restore: settings.restore.clone(),
            scroll: settings.scroll.clone(),
            document: self.document_session.clone(),
        };
        self.open_live_presentation(Some(visit.restore.clone()), window, cx);
        if self.live_presentation.is_none() {
            self.settings = Some(settings);
        } else {
            self.retain_passive_operations_return(visit, cx);
        }
    }

    fn open_resources_from_passive_operations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.take() else {
            return;
        };
        debug_assert!(settings.page == Page::Operations);
        let visit = OperationsReturn {
            restore: settings.restore.clone(),
            scroll: settings.scroll.clone(),
            document: self.document_session.clone(),
        };
        self.open_page(
            Page::Workspace(WorkspacePage::Resources),
            visit.restore.clone(),
            window,
            cx,
        );
        if let Some(resources) = &mut self.settings {
            // Like an ordinary Workspace Back, occupy the slot before Close.
            resources
                .controls
                .insert(resources.rows.len(), cx.focus_handle());
            resources.operations_resource_return = Some(visit);
        } else {
            self.settings = Some(settings);
        }
    }

    pub(super) fn resume_passive_operations(
        &mut self,
        visit: OperationsReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_operations_visit(visit, super::operations::LIVE, window, cx);
    }

    fn restore_operations_visit(
        &mut self,
        visit: OperationsReturn,
        opener: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || self.operations_blocked_by_live() || !visit.matches(self) {
            return;
        }
        // Reuse the normal page factory for a fresh target/focus mount. Keep
        // only the originating caller and source-status scroll, not controls.
        self.open_page(Page::Operations, visit.restore, window, cx);
        if let Some(settings) = &mut self.settings {
            settings.scroll = visit.scroll;
            window.focus(&settings.controls[opener], cx);
        }
    }

    /// Retire the current dormant Operations modal before an existing Live
    /// handoff can take focus. Drop its painted controls without restoring
    /// the old opener over the Live route. No Queue connection exists here.
    pub(super) fn retire_operations_for_live(&mut self) {
        if self
            .settings
            .as_ref()
            .is_some_and(|s| s.page == Page::Operations)
        {
            self.settings = None;
        }
    }

    pub(super) fn is_current_operations_control(
        &self,
        index: usize,
        painted: &FocusHandle,
        window: &Window,
    ) -> bool {
        !self.operations_blocked_by_live()
            && painted.is_rendered(window)
            && self.settings.as_ref().is_some_and(|s| {
                s.page == Page::Operations && s.controls.get(index) == Some(painted)
            })
    }

    pub(super) fn choose_painted_operations_control(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_current_operations_control(index, painted, window) {
            self.choose_setting(index, window, cx);
        }
    }

    pub(super) fn row_height(&self) -> f32 {
        density_height(self.comfortable)
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self.file_trigger.clone();
        self.open_settings_for(restore, window, cx)
    }

    pub(super) fn open_settings_for(
        &mut self,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_page(Page::Appearance, restore, window, cx)
    }

    pub(super) fn open_execution_settings(
        &mut self,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_page(Page::Execution, restore, window, cx);
    }

    #[cfg(test)]
    pub(super) fn open_lab_run(
        &mut self,
        launch: super::lab_run::Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.lab_run.is_some()
            || self.debugger.is_some()
            || self.live_presentation.is_some()
            || self.test_panel.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
        {
            return;
        }
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        self.open_page(Page::LabRun, restore, window, cx);
        self.settings.as_mut().expect("guarded open").launch = Some(launch);
    }

    pub(super) fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        self.open_page(Page::About, restore, window, cx)
    }

    fn open_page(
        &mut self,
        page: Page,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        self.cancel_resize();
        cx.stop_active_drag(window);
        // Snapshot both the visible labels and their exact targets. A keyboard
        // or pointer selection always resolves the row the user actually saw.
        let mut rows = Vec::new();
        let default = self.run_presentation_preference();
        let (count, first) = match page {
            Page::Appearance => (self.appearance_control_count(), self.locale.index()),
            Page::Execution => (run::APPLY + 1, default.index()),
            #[cfg(test)]
            Page::LabRun => (
                run::PREVIEW_CANCEL + 1 + usize::from(default != PresentationPreference::Ask),
                usize::from(default == PresentationPreference::Visible),
            ),
            Page::About => (1, 0),
            Page::Operations => (super::operations::CLOSE + 1, super::operations::CLOSE),
            Page::Workspace(page) => {
                rows = self.workspace_items(page);
                (rows.len() + 1, 0)
            }
        };
        let controls: Vec<_> = (0..count).map(|_| cx.focus_handle()).collect();
        window.focus(&controls[first], cx);
        self.settings = Some(Settings {
            page,
            trail: Vec::new(),
            operations_resource_return: None,
            restore,
            controls,
            rows,
            template_details: TemplateDetails::for_page(page, cx),
            run: RunSettings {
                default,
                preview: if is_lab_page(page) {
                    Some(run::Preview {
                        mode: match default {
                            PresentationPreference::Ask => None,
                            PresentationPreference::Visible => Some(RunPresentation::Visible),
                            PresentationPreference::Hidden => Some(RunPresentation::Hidden),
                        },
                        remember: false,
                    })
                } else {
                    None
                },
            },
            #[cfg(test)]
            launch: None,
            scroll: gpui::ScrollHandle::new(),
            locale: self.locale,
            dark: self.dark,
            theme_chosen: false,
            comfortable: self.comfortable,
        });
        self.check_recents(window, cx);
        cx.notify();
    }

    pub(super) fn close_settings(
        &mut self,
        apply: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(settings) = &mut self.settings
            && settings.page == Page::Execution
            && settings.run.preview.take().is_some()
        {
            let count = run::WORKSPACE_BACK + usize::from(settings.execution_back().is_some());
            settings.controls = (0..count).map(|_| cx.focus_handle()).collect();
            settings.scroll = gpui::ScrollHandle::new();
            window.focus(&settings.controls[run::PREVIEW], cx);
            settings.reveal_setting_row(window);
            cx.notify();
            return;
        }
        let Some(settings) = self.settings.take() else {
            return;
        };
        if apply && settings.page == Page::Appearance {
            let locale = self.locale != settings.locale;
            let density = self.comfortable != settings.comfortable;
            let theme =
                self.dark != settings.dark || self.follows_system_theme && settings.theme_chosen;
            self.note_appearance_edit(locale, density, theme);
            self.locale = settings.locale;
            self.comfortable = settings.comfortable;
            self.follows_system_theme &= !settings.theme_chosen;
            self.apply_theme(settings.dark, cx);
            self.results_change_language(window, cx);
            if locale || density || theme {
                self.save_preferences(true);
            }
        }
        if apply && settings.page == Page::Execution {
            self.save_run_presentation(settings.run.default);
        }
        window.focus(&settings.close_focus(&self.focus, window), cx);
        cx.notify();
    }

    fn navigate_workspace(
        &mut self,
        from: WorkspacePage,
        next: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let starter_details = (StarterDetailsReturn::accepts(from, next)
            && self.settings.as_ref().is_some_and(|settings| {
                settings.page == Page::Workspace(from)
                    && settings
                        .template_details
                        .as_ref()
                        .is_some_and(|details| details.expanded)
            }))
        .then(|| StarterDetailsReturn {
            session: self.document_session.clone(),
            draft: DraftPin::current(self),
        });
        let Some(settings) = &mut self.settings else {
            return;
        };
        if settings.page == next {
            return;
        }
        if let Some(at) = settings
            .trail
            .iter()
            .position(|visit| Page::Workspace(visit.from) == next)
        {
            // Selecting a previously visited page (for example Templates →
            // Manager) is a return, not another level in a cyclic trail.
            let visit = settings.trail.remove(at);
            settings.trail.truncate(at);
            return self.return_workspace_visit(visit, window, cx);
        }
        // Preserve the browsing context only on these passive round trips.
        // Other destinations, particularly Manager, keep their own receipts.
        let remember_offset = matches!(
            (from, next),
            (WorkspacePage::Resources, Page::About)
                | (
                    WorkspacePage::Welcome,
                    Page::Workspace(WorkspacePage::Resources)
                )
        );
        let list_offset =
            remember_offset.then(|| (self.document_session.clone(), settings.scroll.offset()));
        settings.trail.push(Visit {
            from,
            to: next,
            starter_details,
            list_offset,
        });
        self.replace_workspace_page(next, None, false, None, window, cx);
    }

    pub(super) fn workspace_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .settings
            .as_ref()
            .and_then(Settings::workspace_back_target)
            == Some(WorkspaceBackTarget::Operations)
        {
            if !window.is_window_active()
                || self.operations_blocked_by_live()
                || self.wave_k_observation.is_some()
                || self.file_busy
                || self.binding_lens.is_some()
                || self.variables.is_some()
                || self.test_panel.is_some()
                || self.debugger.is_some()
                || !self.settings.as_ref().is_some_and(|resources| {
                    resources
                        .operations_resource_return
                        .as_ref()
                        .is_some_and(|visit| visit.matches(self))
                })
            {
                return;
            }
            if let Some(mut resources) = self.settings.take() {
                if self.blocked(cx) {
                    self.settings = Some(resources);
                } else if let Some(visit) = resources.operations_resource_return.take() {
                    self.restore_operations_visit(visit, super::operations::RESOURCES, window, cx);
                }
            }
            return;
        }
        let Some(visit) = self
            .settings
            .as_mut()
            .and_then(|settings| settings.trail.pop())
        else {
            return;
        };
        self.return_workspace_visit(visit, window, cx);
    }

    fn return_workspace_visit(
        &mut self,
        visit: Visit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let restore_details = StarterDetailsReturn::accepts(visit.from, visit.to)
            && visit.starter_details.is_some_and(|pin| pin.matches(self));
        let list_offset = visit.list_offset.and_then(|(session, offset)| {
            Rc::ptr_eq(&session, &self.document_session).then_some(offset)
        });
        self.replace_workspace_page(
            Page::Workspace(visit.from),
            Some(visit.to),
            restore_details,
            list_offset,
            window,
            cx,
        );
    }

    pub(super) fn restore_manager_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = Page::Workspace(WorkspacePage::Manager);
        if self
            .settings
            .as_ref()
            .is_some_and(|state| state.page == page)
        {
            self.replace_workspace_page(page, None, false, None, window, cx);
        }
    }

    fn replace_workspace_page(
        &mut self,
        page: Page,
        opener: Option<Page>,
        restore_details: bool,
        list_offset: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = match page {
            Page::Workspace(page) => self.workspace_items(page),
            Page::About | Page::Appearance | Page::Execution => Vec::new(),
            _ => return,
        };
        let appearance = self.appearance_control_count();
        let run_default = (page == Page::Execution).then(|| self.run_presentation_preference());
        let Some(settings) = &mut self.settings else {
            return;
        };
        let back = usize::from(
            !settings.trail.is_empty()
                || page == Page::Workspace(WorkspacePage::Resources)
                    && settings.operations_resource_return.is_some(),
        );
        let (count, first) = if page == Page::Appearance {
            (appearance + back, self.locale.index())
        } else if let Some(default) = run_default {
            settings.run = RunSettings {
                default,
                preview: None,
            };
            (run::WORKSPACE_BACK + back, default.index())
        } else {
            let first = opener
                .and_then(|target| {
                    rows.iter()
                        .position(|item| destination(&item.intent) == Some(target))
                })
                .unwrap_or(0);
            (rows.len() + 1 + back, first)
        };
        settings.controls = (0..count).map(|_| cx.focus_handle()).collect();
        settings.page = page;
        settings.rows = rows;
        settings.template_details = TemplateDetails::for_page(page, cx).map(|mut details| {
            details.expanded = restore_details;
            details
        });
        // Back is a navigation action, not Apply. Reentering Appearance always
        // starts from the current committed preference, not a discarded stage.
        (settings.locale, settings.dark, settings.comfortable) =
            (self.locale, self.dark, self.comfortable);
        settings.theme_chosen = false;
        settings.scroll = gpui::ScrollHandle::new();
        if let Some(offset) = list_offset {
            settings.scroll.set_offset(offset);
        }
        window.focus(&settings.controls[first], cx);
        // GPUI still minimally reveals the exact opener and clamps the
        // scroll during paint, including after a narrower-window reflow.
        settings.reveal_setting_row(window);
        self.check_recents(window, cx);
        cx.notify();
    }

    pub(super) fn choose_focused_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .settings
            .as_ref()
            .and_then(|s| s.controls.iter().position(|f| f.is_focused(window)))
        {
            self.choose_setting(index, window, cx);
        }
    }

    pub(super) fn resume_resources_after_search(
        &mut self,
        receipt: ResourcesSearchReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !window.is_window_active()
            || self.blocked(cx)
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.live_presentation.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
            || !Rc::ptr_eq(&receipt.session, &self.document_session)
            || match &receipt.draft {
                Some(pin) => !pin.matches(self),
                None => self.document.editable().is_some(),
            }
        {
            return false;
        }
        let mut visit = receipt.visit;
        let parked_offset = visit.scroll.offset();
        visit.controls = (0..visit.controls.len())
            .map(|_| cx.focus_handle())
            .collect();
        if let Some(details) = &mut visit.template_details {
            details.paint = cx.focus_handle();
        }
        visit.scroll = gpui::ScrollHandle::new();
        visit.scroll.set_offset(parked_offset);
        window.focus(&visit.controls[receipt.index], cx);
        // The remounted viewport clamps the remembered position and reveals
        // the exact opener only as needed, including a compact reflow.
        visit.reveal_setting_row(window);
        self.settings = Some(visit);
        true
    }

    fn resource_command_search(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = self.settings.take() else {
            return;
        };
        if self.blocked(cx)
            || !window.is_window_active()
            || !visit.controls[index].is_rendered(window)
        {
            self.settings = Some(visit);
            return;
        }
        let session = self.document_session.clone();
        let draft = DraftPin::current(self);
        let caller = visit.close_focus(&self.focus, window);
        window.focus(&caller, cx);
        self.open_palette(None, window, cx);
        let receipt = ResourcesSearchReturn {
            visit,
            index,
            session,
            draft,
        };
        if let Some(palette) = &mut self.palette {
            palette.resources_return = Some(receipt);
        } else {
            self.resume_resources_after_search(receipt, window, cx);
            cx.notify();
        }
    }

    pub(super) fn choose_setting(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings
            .as_ref()
            .is_some_and(|s| s.page == Page::Operations)
            && self.operations_blocked_by_live()
        {
            return;
        }
        let Some(settings) = &mut self.settings else {
            return;
        };
        if index >= settings.controls.len() {
            return;
        }
        if let Page::Workspace(from) = settings.page {
            let intent = settings.rows.get(index).map(|row| row.intent.clone());
            if index == settings.rows.len() && settings.workspace_back_target().is_some() {
                return self.workspace_back(window, cx);
            }
            if from == WorkspacePage::Resources && intent == Some(Intent::Commands) {
                return self.resource_command_search(index, window, cx);
            }
            if let Some(next) = intent.as_ref().and_then(destination) {
                return self.navigate_workspace(from, next, window, cx);
            }
            if (from == WorkspacePage::Welcome
                || (from == WorkspacePage::Manager && self.document.editable().is_none()))
                && intent == Some(Intent::Open)
                && self.request_open_from_workspace(from, index, window, cx)
            {
                return;
            }
            if let Some(Intent::Recent(path)) = &intent
                && from == WorkspacePage::Manager
                && self.request_open_manager_recent(index, path, window, cx)
            {
                return;
            }
            if let Some(Intent::Example(example)) = &intent
                && matches!(from, WorkspacePage::Templates | WorkspacePage::Resources)
                && self.request_starter_cancel_visit(from, index, *example, window, cx)
            {
                return;
            }
            self.close_settings(false, window, cx);
            if let Some(intent) = intent {
                self.activate_workspace(intent, window, cx);
            }
            return;
        }
        if settings.page == Page::About {
            if index == 0 && settings.back_target().is_some() {
                return self.workspace_back(window, cx);
            }
            return self.close_settings(false, window, cx);
        }
        if settings.page == Page::Operations {
            use super::operations::{LIVE, RESOURCES, STATUSES};

            if index == STATUSES {
                return; // This focus target only scrolls read-only status text.
            }
            let restore = settings.restore.clone();
            let passive = self.wave_k_observation.is_none();
            #[cfg(test)]
            let passive = passive && self.lab_run.is_none() && !self.lab_summary_guarded();
            if index == LIVE && passive {
                return self.open_live_from_passive_operations(window, cx);
            }
            if index == RESOURCES && passive {
                return self.open_resources_from_passive_operations(window, cx);
            }
            self.close_settings(false, window, cx);
            match index {
                RESOURCES => self.open_resources(window, cx),
                LIVE => self.open_live_presentation(Some(restore), window, cx),
                _ => {}
            }
            return;
        }
        if index == run::WORKSPACE_BACK && settings.execution_back().is_some() {
            return self.workspace_back(window, cx);
        }
        window.focus(&settings.controls[index], cx);
        #[cfg(test)]
        if settings.is_lab_run() && index == run::LAB_CONFIRM {
            let Some(preview) = &settings.run.preview else {
                return;
            };
            let Some(mode) = preview.mode else { return };
            let remember = preview.remember;
            let launch = settings.launch.take();
            self.close_settings(false, window, cx);
            // Consume the retained test-only broker before invoking it. The
            // broker returns one passive attachment, not the source/owner.
            let admitted = launch
                .and_then(|launch| launch())
                .and_then(|active| super::lab_run::Run::new(active, mode));
            if let Some(admitted) = admitted {
                self.set_wave_k_observation(Some(admitted.active().observation()), cx);
                self.lab_run = Some(admitted);
                if remember {
                    self.save_run_presentation(match mode {
                        RunPresentation::Hidden => PresentationPreference::Hidden,
                        RunPresentation::Visible => PresentationPreference::Visible,
                    });
                }
            } else {
                self.set_notice(Msg::RunPresentationLabRefused, true);
            }
            cx.notify();
            return;
        }
        if settings.page == Page::Execution || settings.is_lab_run() {
            let in_lab = settings.is_lab_run();
            if let Some(preview) = &mut settings.run.preview {
                match index {
                    0 => preview.mode = Some(RunPresentation::Hidden),
                    1 => preview.mode = Some(RunPresentation::Visible),
                    run::REMEMBER => preview.remember = !preview.remember,
                    run::PREVIEW_CANCEL => return self.close_settings(false, window, cx),
                    _ => return,
                }
                #[cfg(test)]
                if in_lab && preview.mode.is_some() && settings.controls.len() == run::LAB_CONFIRM {
                    settings.controls.push(cx.focus_handle());
                }
                #[cfg(not(test))]
                let _ = in_lab;
            } else {
                match index {
                    run::PREVIEW => {
                        settings.run.preview = Some(run::Preview::default());
                        settings.controls = (0..=run::PREVIEW_CANCEL)
                            .map(|_| cx.focus_handle())
                            .collect();
                        settings.scroll = gpui::ScrollHandle::new();
                        window.focus(&settings.controls[0], cx);
                    }
                    run::CANCEL => return self.close_settings(false, window, cx),
                    run::APPLY => return self.close_settings(true, window, cx),
                    n => settings.run.default = PresentationPreference::ALL[n],
                }
            }
            cx.notify();
            return;
        }
        if settings
            .appearance_back()
            .is_some_and(|(_, back)| index == back)
        {
            return self.workspace_back(window, cx);
        }
        match choice(index.min(RECOVER)) {
            Choice::Language(locale) => settings.locale = locale,
            Choice::Dark(dark) => {
                settings.dark = dark;
                settings.theme_chosen = true;
            }
            Choice::Comfortable(value) => settings.comfortable = value,
            Choice::Recover => {
                self.close_settings(false, window, cx);
                self.reset_preferences(window, cx);
                return;
            }
            Choice::Cancel => return self.close_settings(false, window, cx),
            Choice::Apply => return self.close_settings(true, window, cx),
        }
        cx.notify();
    }

    pub(super) fn appearance(
        &self,
        settings: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        if let Page::Workspace(page) = settings.page {
            return backdrop(self.workspace_dialog(page, settings, theme, cx));
        }
        if settings.page == Page::Execution || settings.is_lab_run() {
            return backdrop(self.execution_settings_dialog(settings, theme, cx));
        }
        if settings.page == Page::Operations {
            return backdrop(self.operations_dialog(settings, theme, cx));
        }
        if settings.page == Page::About {
            return backdrop(self.about_dialog(settings, theme, cx));
        }
        let locale = self.locale;
        let title = locale.label(Msg::AppearanceTitle);
        let back = settings.appearance_back();
        let control = |index: usize, label: &'static str| {
            let action = choice(index.min(RECOVER));
            let active = match action {
                Choice::Language(value) => Some(settings.locale == value),
                Choice::Dark(value) => Some(settings.dark == value),
                Choice::Comfortable(value) => Some(settings.comfortable == value),
                Choice::Cancel | Choice::Apply | Choice::Recover => None,
            };
            button_base(theme, ("appearance", index))
                .debug_selector(move || format!("appearance-control-{index}"))
                .track_focus(&settings.controls[index])
                .aria_label(label)
                .justify_center()
                .border_color(rgb(theme.button_edge))
                .when(index != APPLY, |item| {
                    item.hover(move |style| style.bg(rgb(theme.hover)))
                })
                .when_some(active, |item, selected| {
                    item.aria_toggled(toggled(selected)).when(selected, |item| {
                        item.bg(rgb(theme.selection))
                            .border_color(rgb(theme.accent))
                            .child(Icon::Check.glyph(theme.accent))
                    })
                })
                .child(label)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.choose_setting(index, window, cx)),
                )
        };
        let row = |label: &'static str, index, first, second: Option<&'static str>| {
            // Keep the choice pair together. At narrow widths the label
            // occupies its own line instead of squeezing or clipping controls.
            let option = |index, name| control(index, name).w(gpui::auto()).min_w_0().flex_1();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .flex_none()
                .when(!label.is_empty(), |d| {
                    d.child(div().flex_1().min_w(px(96.)).max_w_full().child(label))
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(if second.is_some() { 304. } else { 148. }))
                        .max_w_full()
                        .gap_2()
                        .child(option(index, first))
                        .when_some(second, |d, name| d.child(option(index + 1, name))),
                )
        };
        let dialog = dialog_shell("appearance-dialog", title, theme)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_4()
                    .py_2()
                    .child(
                        div()
                            .text_size(px(metrics::HEADING))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    // A fixed slot keeps the scroll viewport stable on density changes.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(metrics::ROW_COMFORTABLE))
                            .child(settings.appearance_sample()),
                    ),
            )
            .child(
                div()
                    .id("appearance-options")
                    .debug_selector(|| "appearance-options-body".into())
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&settings.scroll)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .children(Locale::ALL.chunks(2).enumerate().map(|(i, choices)| {
                        row(
                            if i == 0 {
                                locale.label(Msg::Language)
                            } else {
                                ""
                            },
                            i * 2,
                            choices[0].name(),
                            choices.get(1).copied().map(Locale::name),
                        )
                    }))
                    .child(row(
                        locale.label(Msg::Theme),
                        THEME,
                        locale.label(Msg::Light),
                        Some(locale.label(Msg::Dark)),
                    ))
                    .child(row(
                        locale.label(Msg::Density),
                        DENSITY,
                        locale.label(Msg::Compact),
                        Some(locale.label(Msg::Comfortable)),
                    ))
                    .child(
                        div()
                            .text_color(rgb(theme.muted))
                            .child(locale.label(self.preference_access().notice())),
                    )
                    .when_some(settings.recovery_index(), |d, index| {
                        d.child(control(index, locale.label(Msg::PrefsRecover)).w_full())
                    }),
            )
            .child(
                crate::ui::dialog::footer()
                    .p_4()
                    .when_some(back, |d, (to, index)| {
                        d.child(self.workspace_back_button(
                            to,
                            &settings.controls[index],
                            theme,
                            cx,
                        ))
                    })
                    .child(crate::ui::dialog::secondary(
                        theme,
                        control(CANCEL, locale.label(Msg::Cancel)),
                    ))
                    .child(crate::ui::dialog::primary(
                        theme,
                        control(APPLY, locale.label(Msg::Apply)),
                    )),
            );
        backdrop(dialog)
    }

    fn about_dialog(
        &self,
        settings: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let title = Command::About.label(locale);
        let dismiss = locale.label(Msg::Close);
        let back = settings.back_target();
        let close = &settings.controls[usize::from(back.is_some())];
        // GPUI's svg() tints masks. img() loads this embedded, outlined
        // lockup in full color, only while the user is viewing About.
        let lockup = if self.dark {
            "lockup-horizontal_color-on-dark.svg"
        } else {
            "lockup-horizontal_color-on-light.svg"
        };
        dialog_shell("about-dialog", title, theme)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(Msg::About)),
            )
            .child(
                div()
                    .id("about-details")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_start()
                    .p_5()
                    .gap_3()
                    .child(
                        // GPUI 0.3 Img doesn't expose its own aria node. Give
                        // the fixed-size container the accessible image name.
                        div()
                            .id("about-lockup")
                            .debug_selector(|| "about-lockup".into())
                            .role(Role::Image)
                            .aria_label("Lensweft")
                            .flex_none()
                            .max_w_full()
                            .w(px(202.))
                            .h(px(40.))
                            .child(gpui::img(lockup).size_full()),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::HEADING))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(gpui::text!(
                                id = "about-subtitle",
                                locale.label(Msg::AboutSubtitle)
                            )),
                    )
                    .child(div().text_color(rgb(theme.muted)).child(gpui::text!(
                        id = "about-package-version",
                        locale.format(Pattern::AboutVersion {
                            version: env!("CARGO_PKG_VERSION"),
                        })
                    ))),
            )
            .child(
                crate::ui::dialog::footer()
                    .p_4()
                    .when_some(back, |d, to| {
                        d.child(self.workspace_back_button(to, &settings.controls[0], theme, cx))
                    })
                    .child(
                        button_base(theme, "about-close")
                            .debug_selector(|| "about-close".into())
                            .track_focus(close)
                            .aria_label(dismiss)
                            .border_color(rgb(theme.button_edge))
                            .hover(move |style| style.bg(rgb(theme.hover)))
                            .justify_center()
                            .min_w(px(88.))
                            .px_3()
                            .child(dismiss)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_settings(false, window, cx)
                            })),
                    ),
            )
    }
}

pub(super) fn dialog_shell(
    id: &'static str,
    title: &'static str,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Dialog)
        .aria_label(title)
        .flex()
        .flex_col()
        .w(px(520.))
        .max_w_full()
        .max_h_full()
        .bg(rgb(theme.workspace))
        .border_1()
        .border_color(rgb(theme.border))
        .rounded(px(metrics::DIALOG_RADIUS))
        .shadow_lg()
}

fn backdrop(dialog: impl IntoElement) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(dialog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, size};

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn resources_command_search_cancel_preserves_scrolled_workspace_aperture(
        cx: &mut TestAppContext,
    ) {
        use gpui::{App, Modifiers, ScrollDelta, ScrollEvent, VisualTestContext, point};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let paint = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        for (locale, width, height) in [(Locale::En, 640., 430.), (Locale::Vi, 352., 320.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            };
            let before = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
                w.focus(&s.search_trigger, app);
                snapshot(s, app)
            });
            paint(cx);
            cx.simulate_keystrokes("ctrl-k");
            paint(cx);
            cx.simulate_input("help.resources");
            cx.simulate_keystrokes("enter");
            paint(cx);
            cx.simulate_keystrokes("tab tab tab");
            paint(cx);
            let (index, viewport, initial, old, nudge) = cx.update(|w, app| {
                let s = studio.read(app);
                let resources = s.settings.as_ref().unwrap();
                let index = resources
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::Commands)
                    .unwrap();
                let focus = resources.controls[index].clone();
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                let viewport = resources.scroll.bounds();
                let offset = resources.scroll.offset();
                let row = resources.scroll.bounds_for_item(index).unwrap();
                let room = (row.top() + offset.y - viewport.top())
                    .min(resources.scroll.max_offset().y + offset.y);
                assert!(
                    room > px(8.),
                    "room to wheel-scroll while Commands stays visible"
                );
                (index, viewport, offset, focus, (room - px(4.)).min(px(22.)))
            });
            cx.simulate_event(ScrollEvent {
                position: viewport.center(),
                modifiers: Modifiers::default(),
                delta: ScrollDelta::Pixels(point(px(0.), -nudge)),
                ..Default::default()
            });
            paint(cx);
            let parked = studio.read_with(cx, |s, _| {
                let resources = s.settings.as_ref().unwrap();
                let offset = resources.scroll.offset();
                let bounds = resources.scroll.bounds_for_item(index).unwrap();
                assert!(
                    offset.y < initial.y,
                    "setup: real wheel moved beyond focus reveal"
                );
                assert!(bounds.top() + offset.y >= viewport.top());
                assert!(bounds.bottom() + offset.y <= viewport.bottom());
                offset
            });
            cx.simulate_keystrokes("enter");
            paint(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.settings.is_none() && s.palette.is_some());
            });
            cx.simulate_input("draft.test");
            paint(cx);
            cx.simulate_keystrokes("escape");
            paint(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let resources = s.settings.as_ref().expect("return to Resources");
                assert!(s.palette.is_none() && s.test_panel.is_none());
                assert!(resources.page == Page::Workspace(WorkspacePage::Resources));
                assert!(resources.rows[index].intent == Intent::Commands);
                let focus = &resources.controls[index];
                assert!(focus != &old && focus.is_focused(w) && focus.is_rendered(w));
                assert_eq!(
                    resources.scroll.offset(),
                    parked,
                    "RESOURCE_COMMAND_CANCEL_LOST_SCROLL_APERTURE",
                );
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn welcome_resources_return_keeps_the_wheeled_viewport_and_exact_opener(
        cx: &mut TestAppContext,
    ) {
        use gpui::{App, Modifiers, ScrollDelta, ScrollEvent, VisualTestContext, point};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let paint = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        for (locale, width, height) in [(Locale::En, 640., 430.), (Locale::Vi, 352., 320.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            };
            let (session, before) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
                w.focus(&s.search_trigger, app);
                (s.document_session.clone(), snapshot(s, app))
            });
            paint(cx);
            cx.simulate_keystrokes("ctrl-k");
            paint(cx);
            cx.simulate_input("help.welcome");
            cx.simulate_keystrokes("enter");
            paint(cx);
            cx.simulate_keystrokes("tab tab tab tab");
            paint(cx);
            let (index, viewport, initial, old, nudge) = cx.update(|w, app| {
                let s = studio.read(app);
                let welcome = s.settings.as_ref().unwrap();
                assert!(welcome.page == Page::Workspace(WorkspacePage::Welcome));
                let index = welcome
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::Resources)
                    .unwrap();
                let focus = welcome.controls[index].clone();
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                let viewport = welcome.scroll.bounds();
                let offset = welcome.scroll.offset();
                let row = welcome.scroll.bounds_for_item(index).unwrap();
                let room = (row.top() + offset.y - viewport.top())
                    .min(welcome.scroll.max_offset().y + offset.y);
                assert!(room > px(8.), "real wheel room from the Resources opener");
                (index, viewport, offset, focus, (room - px(4.)).min(px(22.)))
            });
            cx.simulate_event(ScrollEvent {
                position: viewport.center(),
                modifiers: Modifiers::default(),
                delta: ScrollDelta::Pixels(point(px(0.), -nudge)),
                ..Default::default()
            });
            paint(cx);
            let parked = studio.read_with(cx, |s, _| {
                let welcome = s.settings.as_ref().unwrap();
                let offset = welcome.scroll.offset();
                let bounds = welcome.scroll.bounds_for_item(index).unwrap();
                assert!(offset.y < initial.y, "wheel moved beyond first row reveal");
                assert!(bounds.top() + offset.y >= viewport.top());
                assert!(bounds.bottom() + offset.y <= viewport.bottom());
                offset
            });
            cx.simulate_keystrokes("enter");
            paint(cx);
            studio.read_with(cx, |s, _| {
                let resources = s.settings.as_ref().unwrap();
                assert!(resources.page == Page::Workspace(WorkspacePage::Resources));
                assert!(resources.back_target() == Some(WorkspacePage::Welcome));
            });
            if locale == Locale::En {
                let back = cx.debug_bounds("workspace-back").unwrap();
                cx.simulate_click(back.center(), Modifiers::default());
            } else {
                // The explicit Welcome link is a cyclic return and must use
                // the same parked Welcome visit, not create a new page.
                cx.simulate_keystrokes("tab tab tab tab tab tab tab tab");
                paint(cx);
                cx.update(|w, app| {
                    let s = studio.read(app);
                    let resources = s.settings.as_ref().unwrap();
                    let welcome = resources
                        .rows
                        .iter()
                        .position(|row| row.intent == Intent::Welcome)
                        .unwrap();
                    assert!(resources.controls[welcome].is_focused(w));
                });
                cx.simulate_keystrokes("enter");
            }
            paint(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let welcome = s.settings.as_ref().unwrap();
                assert!(welcome.page == Page::Workspace(WorkspacePage::Welcome));
                assert!(welcome.back_target().is_none());
                assert!(welcome.rows[index].intent == Intent::Resources);
                let fresh = &welcome.controls[index];
                assert!(fresh != &old && fresh.is_focused(w) && fresh.is_rendered(w));
                assert_eq!(
                    welcome.scroll.offset(),
                    parked,
                    "WELCOME_RESOURCES_RETURN_LOST_SCROLL_APERTURE",
                );
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(snapshot(s, app), before);
                assert!(!s.file_busy && s.palette.is_none() && s.test_panel.is_none());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn resources_about_back_preserves_the_actual_workspace_viewport(cx: &mut TestAppContext) {
        use gpui::{Modifiers, ScrollDelta, ScrollEvent, VisualTestContext, point};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(640.), px(430.))
            });
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
                cx.run_until_parked();
            };
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            repaint(cx);
            cx.simulate_keystrokes("ctrl-k");
            repaint(cx);
            cx.simulate_input("help.resources");
            cx.simulate_keystrokes("enter");
            repaint(cx);
            cx.simulate_keystrokes("tab tab tab tab tab tab");
            repaint(cx);
            let (body, initial, opened) = cx.update(|w, c| {
                let s = studio.read(c);
                let settings = s.settings.as_ref().unwrap();
                let index = settings
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::About)
                    .unwrap();
                let focus = settings.controls[index].clone();
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                (settings.scroll.bounds(), settings.scroll.offset(), focus)
            });
            // Move beyond the minimum reveal without leaving the real About row.
            cx.simulate_event(ScrollEvent {
                position: body.center(),
                modifiers: Modifiers::default(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-28.))),
                ..Default::default()
            });
            repaint(cx);
            let scrolled = studio.read_with(cx, |s, _| {
                let settings = s.settings.as_ref().unwrap();
                let scroll = &settings.scroll;
                let index = settings
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::About)
                    .unwrap();
                let bounds = scroll.bounds_for_item(index).unwrap();
                let offset = scroll.offset();
                assert!(offset.y < initial.y, "setup: real wheel advances Resources");
                assert!(bounds.top() + offset.y >= body.top());
                assert!(bounds.bottom() + offset.y <= body.bottom());
                offset
            });
            cx.simulate_keystrokes("enter");
            repaint(cx);
            assert!(cx.debug_bounds("about-dialog").is_some());
            if compact {
                cx.simulate_keystrokes("enter"); // focused About Back
            } else {
                let back = cx.debug_bounds("workspace-back").unwrap();
                cx.simulate_click(back.center(), Modifiers::default());
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let settings = s.settings.as_ref().expect("actual restored Resources");
                assert!(settings.page == Page::Workspace(WorkspacePage::Resources));
                let index = settings
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::About)
                    .unwrap();
                let fresh = &settings.controls[index];
                assert_ne!(fresh, &opened);
                assert!(fresh.is_rendered(w) && fresh.is_focused(w));
                assert_eq!(
                    settings.scroll.offset(),
                    scrolled,
                    "RESOURCES_ABOUT_BACK_LOST_SCROLL_APERTURE",
                );
                assert_eq!(snapshot(s, c), before);
            });
            cx.simulate_keystrokes("escape");
            repaint(cx);
            cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn dialog_footer_keeps_cancel_and_apply_aligned_and_keyboard_operable(
        app: &mut TestAppContext,
    ) {
        app.update(super::super::bind_keys);
        for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                s.open_settings(w, c);
                w.focus(&s.settings.as_ref().unwrap().controls[CANCEL], c);
            });
            cx.run_until_parked();
            let cancel = cx.debug_bounds("appearance-control-6").unwrap();
            let apply = cx.debug_bounds("appearance-control-7").unwrap();
            assert_eq!(apply.top(), cancel.top());
            assert_eq!(apply.size.height, px(metrics::BUTTON));
            assert_eq!(apply.size.height, cancel.size.height);
            assert!(apply.left() > cancel.right() && apply.right() <= px(width));
            cx.simulate_keystrokes("tab");
            cx.update(|w, c| {
                assert!(studio.read(c).settings.as_ref().unwrap().controls[APPLY].is_focused(w))
            });
            cx.simulate_keystrokes("shift-tab enter");
            assert!(studio.read_with(cx, |s, _| s.settings.is_none()));
        }
    }

    #[gpui::test]
    fn palette_appearance_preserves_its_caller_and_stages_preferences(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        for (locale, exit, applied) in [
            (Locale::En, "escape", false),
            (Locale::Vi, "shift-tab enter", false),
            (Locale::Vi, "enter", true),
        ] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(false, c);
                c.notify();
            });
            cx.run_until_parked();
            let before = cx.update(|w, c| {
                let s = studio.read(c);
                w.focus(&s.search_trigger.clone(), c);
                studio.read(c).document.editable().unwrap().workflow_bytes()
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input(if locale == Locale::En {
                "theme"
            } else {
                "giao dien"
            });
            cx.simulate_keystrokes("enter");
            if locale == Locale::Vi {
                cx.simulate_keystrokes("shift-tab");
            }
            cx.simulate_keystrokes("tab tab tab space tab tab tab tab");
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.settings.as_ref().unwrap();
                assert!(page.page == Page::Appearance && page.controls[7].is_focused(w));
                assert!(page.dark && !s.dark);
            });
            cx.simulate_keystrokes(exit);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.search_trigger.is_focused(w));
                assert!(s.palette.is_none() && s.settings.is_none() && !s.file_busy);
                assert_eq!((s.locale, s.dark), (locale, applied));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn manager_appearance_keeps_choices_in_view_at_narrow_width(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));

        for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                c.notify();
            });
            cx.run_until_parked();
            let before = cx.update(|w, c| {
                let opener = studio.read(c).file_trigger.clone();
                w.focus(&opener, c);
                let draft = studio.read(c).document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.manager");
            cx.simulate_keystrokes("enter tab tab tab enter");
            cx.run_until_parked();
            let sample = cx.debug_bounds("appearance-sample").unwrap();
            let body = cx.debug_bounds("appearance-options-body").unwrap();
            assert_eq!(sample.size.height, px(metrics::ROW_COMPACT));
            assert!(sample.bottom() <= body.top());
            assert!(sample.left() >= body.left() && sample.right() <= body.right());
            let apply = cx.debug_bounds("appearance-control-7").unwrap();
            // Both choices in each pair remain horizontal, inside the scroll
            // viewport, even when the label wraps onto its own line.
            for (left, right) in [
                ("appearance-control-0", "appearance-control-1"),
                ("appearance-control-2", "appearance-control-3"),
                ("appearance-control-4", "appearance-control-5"),
            ] {
                let a = cx.debug_bounds(left).unwrap();
                let b = cx.debug_bounds(right).unwrap();
                assert!(a.left() >= body.left() && b.right() <= body.right());
                assert!(a.right() <= b.left() && a.top() == b.top());
            }

            for _ in locale.index()..DENSITY + 1 {
                cx.simulate_keystrokes("tab");
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let settings = studio.read(c).settings.as_ref().unwrap();
                assert!(settings.controls[DENSITY + 1].is_focused(w));
                let scroll = &settings.scroll;
                let row = scroll.bounds_for_item(THEME.div_ceil(2) + 1).unwrap();
                let dy = scroll.offset().y;
                let bounds = scroll.bounds();
                assert!(row.top() + dy >= bounds.top());
                assert!(row.bottom() + dy <= bounds.bottom());
            });
            assert_eq!(cx.debug_bounds("appearance-control-7").unwrap(), apply);
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            let staged = cx.debug_bounds("appearance-sample").unwrap();
            assert_eq!(staged.size.height, px(metrics::ROW_COMFORTABLE));
            assert_eq!(cx.debug_bounds("appearance-options-body").unwrap(), body);
            assert_eq!(cx.debug_bounds("appearance-control-7").unwrap(), apply);
            studio.read_with(cx, |s, _| assert!(!s.comfortable));
            cx.simulate_keystrokes("escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
                assert_eq!((s.locale, s.dark, s.comfortable), (locale, dark, false));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before.0);
                assert_eq!(draft.editor().history_state(), before.1);
            });
        }
    }

    #[gpui::test]
    fn appearance_falls_back_when_the_calling_dock_collapses(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1366.), px(768.)));
        cx.run_until_parked();
        let splitter = studio.read_with(cx, |s, _| s.separators[0].clone());
        cx.update(|w, c| {
            assert!(splitter.is_rendered(w));
            w.focus(&splitter, c);
        });
        cx.simulate_keystrokes("ctrl-k t h e m e enter");
        cx.update(|_, c| assert!(studio.read(c).settings.as_ref().unwrap().restore == splitter));
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        cx.update(|w, _| assert!(!splitter.is_rendered(w)));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
    }

    #[gpui::test]
    fn about_is_on_demand_localized_and_returns_to_its_caller(cx: &mut TestAppContext) {
        cx.update(|c| {
            gpui_component::init(c);
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_accessibility_activation();
        for (locale, dark, query, dismiss) in [
            (Locale::En, false, "about", "escape"),
            (Locale::Vi, true, "gioi thieu", "enter"),
            (Locale::En, true, "version", "space"),
            (Locale::Vi, false, "phien ban", "escape"),
        ] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                c.notify();
            });
            cx.simulate_resize(size(px(640.), px(430.)));
            cx.run_until_parked();
            let before = cx.update(|w, c| {
                let s = studio.read(c);
                w.focus(&s.search_trigger.clone(), c);
                studio.read(c).document.editable().unwrap().workflow_bytes()
            });
            #[cfg(debug_assertions)]
            assert!(cx.debug_bounds("about-lockup").is_none());
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input(query);
            cx.simulate_keystrokes("enter tab shift-tab ctrl-s ctrl-k");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.settings.as_ref().unwrap();
                assert!(page.page == Page::About);
                assert_eq!(page.controls.len(), 1);
                assert!(page.controls[0].is_focused(w));
                assert!(!s.file_busy && s.palette.is_none());
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for (role, label) in [
                    ("Dialog", Command::About.label(locale)),
                    ("Image", "Lensweft"),
                    ("Button", locale.label(Msg::Close)),
                ] {
                    assert!(
                        nodes
                            .values()
                            .any(|n| n["aria"]["role"] == role && n["aria"]["label"] == label),
                        "missing {role}: {label}"
                    );
                }
            });
            #[cfg(debug_assertions)]
            {
                let logo = cx.debug_bounds("about-lockup").unwrap();
                let button = cx.debug_bounds("about-close").unwrap();
                assert_eq!(logo.size, size(px(202.), px(40.)));
                assert!(
                    logo.top() >= px(0.)
                        && logo.bottom() < button.top()
                        && button.bottom() <= px(430.)
                );
            }
            cx.simulate_keystrokes(dismiss);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
                assert_eq!((s.locale, s.dark), (locale, dark));
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            });
        }
    }
}
