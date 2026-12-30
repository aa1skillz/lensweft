//! Optional, on-demand guides in the shared workspace dialog. Only the
//! workspace handler changes documents, after checking for unsaved edits.
use super::{
    Context, Locale, Msg, Studio, Window,
    workflow_manager::{Intent, Item, Page},
};

#[path = "onboarding_examples.rs"]
mod examples;
pub(super) use examples::{Example, is_shared_id};

impl Example {
    pub(super) fn title(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Blank => Msg::StartBlank,
            Self::Review => Msg::StartReview,
            Self::OrderCode => Msg::StartOrderCode,
            Self::Trace => Msg::StartTrace,
            Self::CleanCode => Msg::Source("Clean up an order code", "Làm sạch mã đơn hàng"),
            Self::DueDate => Msg::Source("Count the days left", "Đếm số ngày còn lại"),
            Self::EachItem => Msg::Source("Loop through a list", "Lặp qua danh sách"),
            Self::Bill => Msg::Source("Add up a bill", "Tính tổng hóa đơn"),
            Self::ReadJson => Msg::Source("Read one value from JSON", "Lấy một giá trị từ JSON"),
        })
    }

    pub(super) fn description(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Blank => Msg::StartBlankHint,
            Self::Review => Msg::Source(
                "A fixed Boolean selects the branch. No file is read.",
                "Giá trị Boolean cố định chọn nhánh. Mẫu không đọc tệp.",
            ),
            Self::OrderCode => Msg::StartOrderCodeHint,
            Self::Trace => Msg::StartTraceHint,
            Self::CleanCode => Msg::Source(
                "Turns “ ord-2026-08 ” into ORD202608.",
                "Đổi “ ord-2026-08 ” thành ORD202608.",
            ),
            Self::DueDate => Msg::Source(
                "Counts days from a date you choose to the invoice due date.",
                "Tính số ngày từ ngày bạn chọn đến hạn thanh toán.",
            ),
            Self::EachItem => Msg::Source(
                "Repeats one step for each name.",
                "Lặp lại một bước cho từng tên.",
            ),
            Self::Bill => Msg::Source(
                "Price times quantity, plus delivery.",
                "Đơn giá nhân số lượng, cộng phí giao hàng.",
            ),
            Self::ReadJson => Msg::Source(
                "Reads the customer name from an order.",
                "Tìm tên khách hàng trong một đơn hàng.",
            ),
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
                row(Msg::Welcome, Msg::ManagerNew, Intent::Welcome),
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
            assert!(s.check_open());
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
                    Intent::Welcome,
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
                resources.controls[9].clone()
            });
            cx.simulate_keystrokes("tab tab tab tab tab tab tab tab tab");
            cx.run_until_parked();
            cx.update(|w, _| assert!(opener.is_focused(w)));
            if dark {
                cx.simulate_keystrokes("enter");
            } else {
                let center = cx.debug_bounds("workspace-row-9").unwrap().center();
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
                let restored = &resources.controls[9];
                assert!(resources.back_target().is_none());
                assert!(resources.rows[9].intent == Intent::Templates);
                assert!(restored != &opener && restored.is_rendered(w) && restored.is_focused(w));
                assert!(Rc::ptr_eq(&s.document_session, &session));
            });
            let row = cx.debug_bounds("workspace-row-9").unwrap();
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

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn resources_welcome_starters_return_to_exact_openers_without_replacing(
        cx: &mut TestAppContext,
    ) {
        use super::{Intent, Locale, Page};
        use gpui::VisualTestContext;
        use std::rc::Rc;
        cx.update(|app| {
            gpui_component::init(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_accessibility_activation();
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                    w.simulate_next_frame(app);
                });
            }
        };
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            assert!(d.is_dirty() && d.editor().can_undo());
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected_node().cloned(),
                s.recent_workflows.clone(),
            )
        };
        cx.simulate_keystrokes("a l o g enter x enter");
        settle(cx);
        for (locale, dark, width, height) in [
            (Locale::En, false, 960., 660.),
            (Locale::Vi, true, 352., 320.),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            settle(cx);
            let (session, before) =
                studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("help.resources");
            cx.simulate_keystrokes("enter");
            settle(cx);
            let index = studio.read_with(cx, |s, _| {
                let resources = s.settings.as_ref().unwrap();
                assert!(resources.back_target().is_none());
                resources
                    .rows
                    .iter()
                    .position(|r| r.intent == Intent::Welcome)
                    .expect("RESOURCES_MISSING_WELCOME_ROUTE")
            });
            assert_eq!(index, 8);
            cx.simulate_keystrokes("end up");
            settle(cx);
            let check_focus = |cx: &mut VisualTestContext, intent: Intent, back: Option<Page>| {
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let page = s.settings.as_ref().unwrap();
                    assert!(page.back_target() == back);
                    let i = page.rows.iter().position(|r| r.intent == intent).unwrap();
                    let row = &page.controls[i];
                    assert!(row.is_rendered(w) && row.is_focused(w));
                    let viewport = page.scroll.bounds();
                    let mut bounds = page.scroll.bounds_for_item(i).unwrap();
                    bounds.origin += page.scroll.offset();
                    assert!(
                        bounds.top() >= viewport.top() - px(1.)
                            && bounds.bottom() <= viewport.bottom() + px(1.)
                    );
                    assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
                    assert!(
                        !s.file_busy && s.open_file_request.is_none() && s.test_panel.is_none()
                    );
                    row.clone()
                })
            };
            let original_welcome = check_focus(cx, Intent::Welcome, None);
            if dark {
                cx.simulate_keystrokes("enter");
            } else {
                let row = cx.debug_bounds("workspace-row-8").unwrap();
                cx.simulate_click(row.center(), Default::default());
            }
            settle(cx);
            let templates = studio.read_with(cx, |s, _| {
                let welcome = s.settings.as_ref().unwrap();
                assert!(welcome.back_target() == Some(Page::Resources));
                welcome
                    .rows
                    .iter()
                    .position(|r| r.intent == Intent::Templates)
                    .unwrap()
            });
            for _ in 0..templates {
                cx.simulate_keystrokes("tab");
            }
            settle(cx);
            let original_templates = check_focus(cx, Intent::Templates, Some(Page::Resources));
            cx.simulate_keystrokes("enter");
            settle(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.settings.as_ref().unwrap().back_target() == Some(Page::Welcome))
            });
            let back = cx.debug_bounds("workspace-back").unwrap();
            cx.simulate_click(back.center(), Default::default());
            settle(cx);
            assert_ne!(
                original_templates,
                check_focus(cx, Intent::Templates, Some(Page::Resources))
            );
            let back = cx.debug_bounds("workspace-back").unwrap();
            cx.simulate_click(back.center(), Default::default());
            settle(cx);
            assert_ne!(original_welcome, check_focus(cx, Intent::Welcome, None));
            assert!(
                !cx.has_pending_prompt()
                    && !cx.did_prompt_for_paths()
                    && !cx.did_prompt_for_new_path()
            );
            cx.simulate_keystrokes("escape");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
                assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            });
        }
    }
}
