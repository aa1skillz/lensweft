//! Session-local navigation. No scanning, path persistence or secondary editor:
//! all replacements use the existing document, discard and Save As paths.
use super::{
    Studio, button_base,
    commands::tip,
    onboarding::Example,
    settings::{Settings, dialog_shell},
};
use crate::{
    catalog::{Msg, Pattern},
    model::{Document, Draft},
    style::{Theme, metrics},
};
use gpui::{Context, FocusHandle, FontWeight, Window, div, prelude::*, px, rgb};
use std::path::PathBuf;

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

#[derive(Clone)]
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
}

pub(super) struct Item {
    label: String,
    detail: String,
    pub(super) intent: Intent,
}

impl Item {
    pub(super) fn new(label: impl Into<String>, detail: impl Into<String>, intent: Intent) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            intent,
        }
    }
}

impl Studio {
    pub(super) fn open_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_workspace(Page::Manager, window, cx);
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
                rows.extend([
                    Item::new(label(Msg::Welcome), label(Msg::ManagerNew), Intent::Welcome),
                    Item::new(
                        label(Msg::Resources),
                        label(Msg::SearchCommands),
                        Intent::Resources,
                    ),
                    Item::new(label(Msg::About), label(Msg::AboutTitle), Intent::About),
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
            Intent::Close => {}
        }
    }

    fn before_replacing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        replace: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.document.editable().is_some_and(Draft::is_dirty) {
            self.confirm_discard(
                self.locale.label(Msg::Source(
                    "Open another workflow? This draft has unsaved changes.",
                    "Mở quy trình khác? Bản nháp này có thay đổi chưa lưu.",
                )),
                true,
                window,
                cx,
                replace,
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

    pub(super) fn workspace_back_button(
        &self,
        to: Page,
        focus: &FocusHandle,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let back = self.locale.label(Msg::Back);
        button_base(theme, "workspace-back")
            .debug_selector(|| "workspace-back".into())
            .track_focus(focus)
            .aria_label(format!("{} · {}", back, self.locale.label(to.title())))
            .border_color(rgb(theme.control_outline))
            .px_4()
            .hover(move |d| d.bg(rgb(theme.hover)))
            .child(back)
            .on_click(cx.listener(|this, _, w, c| this.workspace_back(w, c)))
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
        let hint = match page {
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
        dialog_shell("workspace-dialog", title, theme)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .text_size(px(metrics::HEADING))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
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
                    .children(state.rows.iter().enumerate().map(|(i, item)| {
                        let accessible = format!("{} · {}", item.label, item.detail);
                        button_base(theme, ("workspace-row", i))
                            .debug_selector(move || format!("workspace-row-{i}"))
                            .track_focus(&state.controls[i])
                            .tooltip(tip(theme, &accessible))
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
                                    ),
                            )
                            .on_click(
                                cx.listener(move |this, _, w, c| this.choose_setting(i, w, c)),
                            )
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
                            .on_click(
                                cx.listener(|this, _, w, c| this.close_settings(false, w, c)),
                            ),
                    ),
            )
    }
}
