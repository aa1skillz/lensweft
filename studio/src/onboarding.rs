//! Optional, on-demand guides in the shared workspace dialog. Only the
//! workspace handler changes documents, after checking for unsaved edits.
use super::{
    Context, Locale, Msg, Studio, Window,
    workflow_manager::{Intent, Item, Page},
};

#[path = "onboarding_examples.rs"]
mod examples;
pub(super) use examples::Example;

impl Example {
    pub(super) fn title(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Blank => Msg::StartBlank,
            Self::Review => Msg::StartReview,
            Self::OrderCode => Msg::StartOrderCode,
            Self::Trace => Msg::StartTrace,
        })
    }

    pub(super) fn description(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Blank => Msg::StartBlankHint,
            Self::Review => Msg::StartReviewHint,
            Self::OrderCode => Msg::StartOrderCodeHint,
            Self::Trace => Msg::StartTraceHint,
        })
    }
}

impl Studio {
    pub(super) fn open_welcome(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_workspace(Page::Welcome, w, cx);
    }

    pub(super) fn open_resources(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_workspace(Page::Resources, w, cx);
    }

    pub(super) fn onboarding_items(&self, page: Page) -> Vec<Item> {
        let locale = self.locale;
        let row = |title, hint, intent| Item::new(locale.label(title), locale.label(hint), intent);
        let example = |sample: Example| {
            Item::new(
                sample.title(locale),
                sample.description(locale),
                Intent::Example(sample),
            )
        };
        match page {
            Page::Welcome => vec![
                example(Example::Blank),
                row(Msg::OpenWorkflow, Msg::StartOpenHint, Intent::Open),
                example(Example::Review),
                row(
                    Msg::NavTemplates,
                    Msg::StartTemplatesHint,
                    Intent::Templates,
                ),
                row(Msg::Resources, Msg::StartHelpHint, Intent::Resources),
                row(Msg::Manager, Msg::ManagerReturn, Intent::Manager),
                // Preserve the established Welcome shortcuts and return positions.
                // Direct examples share the same guarded draft route as Templates.
                example(Example::OrderCode),
                example(Example::Trace),
            ],
            Page::Resources => vec![
                example(Example::Review),
                example(Example::OrderCode),
                example(Example::Trace),
                row(
                    Msg::SearchCommands,
                    Msg::StartCommandsHint,
                    Intent::Commands,
                ),
                row(Msg::NavSettings, Msg::StartSettingsHint, Intent::Settings),
                row(
                    Msg::RunPresentationMenu,
                    Msg::StartExecutionHint,
                    Intent::ExecutionSettings,
                ),
                row(Msg::AboutTitle, Msg::AboutSubtitle, Intent::About),
                row(Msg::Manager, Msg::ManagerReturn, Intent::Manager),
                row(
                    Msg::NavTemplates,
                    Msg::StartTemplatesHint,
                    Intent::Templates,
                ),
            ],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use super::super::{Msg, Studio, bind_keys};
    use gpui::{TestAppContext, px, size};

    #[gpui::test]
    fn welcome_opens_trace_and_guards_replacement_with_order_code(cx: &mut TestAppContext) {
        use super::{Example, Intent};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.simulate_keystrokes("ctrl-k w e l c o m e enter");
        studio.read_with(cx, |s, _| {
            let rows = &s.settings.as_ref().unwrap().rows;
            assert!(rows[6].intent == Intent::Example(Example::OrderCode));
            assert!(rows[7].intent == Intent::Example(Example::Trace));
        });
        cx.simulate_keystrokes("tab tab tab tab tab tab tab enter");
        cx.run_until_parked();
        let before = studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().id().as_str(), "typed_provenance");
            assert!(draft.is_dirty() && draft.path().is_none());
            draft.workflow_bytes()
        });

        cx.simulate_keystrokes("ctrl-k w e l c o m e enter tab tab tab tab tab tab enter");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert!(draft.is_dirty() && draft.path().is_none());
            assert!(!draft.editor().can_undo() && s.test_panel.is_none() && !s.file_busy);
        });
    }

    #[gpui::test]
    fn welcome_starts_an_unsaved_checklist_then_f5_checks_it(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(760.), px(480.)));
        cx.simulate_keystrokes("ctrl-k w e l c o m e enter");
        assert!(studio.read_with(cx, |s, _| s.settings.is_some()));
        cx.simulate_keystrokes("tab tab enter");
        let initial = studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.path().is_none());
            assert_eq!(draft.document().id().as_str(), "route_request");
            draft.document().clone()
        });
        cx.simulate_keystrokes("f5");
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_some());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), &initial);
            assert!(!draft.editor().can_undo());
        });
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn resources_browses_templates_and_restores_its_opener(cx: &mut TestAppContext) {
        use super::{Example, Intent, Locale, Page};
        use std::rc::Rc;

        cx.update(|app| {
            gpui_component::init(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_accessibility_activation();
        for (locale, dark, width, height) in [
            (Locale::En, false, 960., 660.),
            (Locale::Vi, true, 352., 320.),
        ] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                c.notify();
            });
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let (caller, session, wire, path, selected, history, dirty, recent, density) = cx
                .update(|w, c| {
                    let caller = studio.read(c).search_trigger.clone();
                    assert!(caller.is_rendered(w));
                    w.focus(&caller, c);
                    let s = studio.read(c);
                    let draft = s.document.editable().unwrap();
                    (
                        caller,
                        s.document_session.clone(),
                        draft.workflow_bytes(),
                        draft.path().map(std::path::Path::to_owned),
                        draft.selected_node().cloned(),
                        draft.editor().history_state(),
                        draft.is_dirty(),
                        s.recent_workflows.clone(),
                        s.comfortable,
                    )
                });

            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("help.resources");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let opener = cx.update(|w, c| {
                let s = studio.read(c);
                let resources = s.settings.as_ref().unwrap();
                assert!(resources.back_target().is_none());
                assert!(resources.controls[0].is_focused(w));
                assert!(resources.rows.iter().map(|row| &row.intent).eq(&[
                    Intent::Example(Example::Review),
                    Intent::Example(Example::OrderCode),
                    Intent::Example(Example::Trace),
                    Intent::Commands,
                    Intent::Settings,
                    Intent::ExecutionSettings,
                    Intent::About,
                    Intent::Manager,
                    Intent::Templates,
                ]));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = format!(
                    "{} · {}",
                    locale.label(Msg::NavTemplates),
                    locale.label(Msg::StartTemplatesHint)
                );
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label.as_str()
                }));
                resources.controls[8].clone()
            });
            cx.simulate_keystrokes("tab tab tab tab tab tab tab tab");
            cx.run_until_parked();
            cx.update(|w, _| assert!(opener.is_focused(w)));
            if dark {
                cx.simulate_keystrokes("enter");
            } else {
                let center = cx.debug_bounds("workspace-row-8").unwrap().center();
                cx.simulate_click(center, Default::default());
            }
            cx.run_until_parked();
            let (manager, resources, back) = cx.update(|w, c| {
                let s = studio.read(c);
                let templates = s.settings.as_ref().unwrap();
                assert!(templates.back_target() == Some(Page::Resources));
                assert!(templates.rows.iter().map(|row| &row.intent).eq(&[
                    Intent::Example(Example::Blank),
                    Intent::Example(Example::Review),
                    Intent::Example(Example::OrderCode),
                    Intent::Example(Example::Trace),
                    Intent::Manager,
                    Intent::Resources,
                ]));
                assert!(templates.controls[0].is_focused(w));
                assert!(!s.file_busy && s.test_panel.is_none());
                (
                    templates.controls[4].clone(),
                    templates.controls[5].clone(),
                    templates.controls[templates.rows.len()].clone(),
                )
            });

            if dark {
                cx.simulate_keystrokes("tab tab tab tab");
                cx.run_until_parked();
                cx.update(|w, _| assert!(manager.is_rendered(w) && manager.is_focused(w)));
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
                cx.update(|w, _| assert!(resources.is_rendered(w) && resources.is_focused(w)));
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
                cx.update(|w, _| assert!(back.is_rendered(w) && back.is_focused(w)));
                cx.simulate_keystrokes("enter");
            } else {
                let center = cx.debug_bounds("workspace-back").unwrap().center();
                cx.simulate_click(center, Default::default());
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let resources = s.settings.as_ref().unwrap();
                let restored = &resources.controls[8];
                assert!(resources.back_target().is_none());
                assert!(resources.rows[8].intent == Intent::Templates);
                assert!(restored != &opener && restored.is_rendered(w) && restored.is_focused(w));
                assert!(Rc::ptr_eq(&s.document_session, &session));
            });
            let row = cx.debug_bounds("workspace-row-8").unwrap();
            let footer = cx.debug_bounds("workspace-close").unwrap();
            assert!(row.top() >= px(0.) && row.bottom() <= footer.top());

            cx.simulate_keystrokes("escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert!(s.settings.is_none() && caller.is_focused(w));
                assert!(!s.file_busy && s.test_panel.is_none());
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.path(), path.as_deref());
                assert!(draft.selected_node() == selected.as_ref());
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(s.recent_workflows, recent);
                assert_eq!((s.locale, s.dark, s.comfortable), (locale, dark, density));
            });
        }
    }

    #[gpui::test]
    fn resources_opens_order_code_before_any_local_test(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(960.), px(660.)));
        cx.simulate_keystrokes("ctrl-k r e s o u r c e s enter tab enter");
        let initial = studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.test_panel.is_none());
            assert_ne!(
                s.status_text().as_ref(),
                s.locale.label(Msg::PortableTextComplete)
            );
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().id().as_str(), "test_portable_text");
            draft.document().clone()
        });
        cx.simulate_keystrokes("ctrl-k p o r t a b l e enter");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.status_text().as_ref(),
                s.locale.label(Msg::PortableTextComplete)
            );
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), &initial);
            assert!(draft.is_dirty() && draft.path().is_none());
            assert!(!draft.editor().can_undo());
        });
    }
}
