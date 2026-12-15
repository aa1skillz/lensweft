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
