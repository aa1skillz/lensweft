//! Run sheet state and the reserved height used by the run progress view.
use super::*;

/// The run outcome and page switcher.
pub(super) const HEAD: f32 = metrics::BAR;
const VIEWER_BAR: f32 = 48.;
const LEAST: f32 = 168.;
/// What the workflow above keeps, and what it keeps in a low window.
const ABOVE: [f32; 2] = [220., 160.];
pub(super) struct Sheet {
    /// The tab Results is open. Data knows by itself.
    pub(super) results: bool,
    pub(super) last: lower_panel::Tab,
    /// A newly delivered run has not yet been inspected.
    pub(super) unread: bool,
    /// The user gave it the room of the workflow too.
    pub(super) full: bool,
    /// The window is too low for both.
    pub(super) low: bool,
    /// Escape already closed the full table on this key press.
    pub(super) table_escape_down: bool,
    /// Picking a value by hand pauses following on that tab only.
    pub(super) follow: [bool; 2],
    pub(super) panel: FocusHandle,
    pub(super) tabs: [FocusHandle; 2],
    pub(super) chip: FocusHandle,
}

impl Sheet {
    pub(super) fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            results: false,
            last: lower_panel::Tab::Data,
            unread: false,
            full: false,
            low: false,
            table_escape_down: false,
            follow: [true; 2],
            panel: cx.focus_handle(),
            tabs: std::array::from_fn(|_| stop()),
            chip: stop(),
        }
    }
}

/// `rows` and `items` are the most that the results can show at once, so the
/// height stays while the user looks from one table to the next.
fn natural(rows: usize, items: usize, screen: f32) -> f32 {
    let most = (screen * 0.42).clamp(260., 440.);
    // The names of the columns, and room for the bar that scrolls sideways.
    let table = VIEWER_BAR + (rows + 1) as f32 * metrics::ROW_COMPACT + 14.;
    let list = 40. + items as f32 * (results::ITEM + 2.);
    (HEAD + table.max(list)).clamp(208., most).floor()
}

fn most(screen: f32) -> f32 {
    let above = ABOVE[usize::from(screen < 800.)];
    (screen - above).min(screen * 0.72).max(LEAST).floor()
}

impl Studio {
    /// Results has one line of words to show.
    fn lower_is_line(&self) -> bool {
        self.lower_tab() == Some(lower_panel::Tab::Results)
            && match &self.results {
                Some(results) => results.is_empty() && !results.shows_pages(),
                None => !self.has_run_list(),
            }
    }

    pub(super) fn lower_height(&self, window: &Window) -> f32 {
        let screen = f32::from(window_frame::screen_size(window).height);
        let results = self.results.as_ref().filter(|_| !self.data_open());
        if self.lower_is_line() {
            // It needs no room of a table.
            108.
        } else if let Some(chosen) = self.choices.sheet {
            f32::from(chosen).clamp(LEAST, most(screen))
        } else if let Some(results) = results.filter(|results| !results.shows_pages()) {
            let (rows, items) = results.extent();
            natural(rows, items, screen)
        } else {
            (screen * 0.42).clamp(260., 440.).floor()
        }
    }
}

impl Studio {
    /// Give the reader the workspace while retaining the exact Results view
    /// underneath, including its selected item, scroll handles and focus.
    pub(super) fn results_table_screen(
        &self,
        shell: &adaptive::Shell,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let appearance = self.results.as_ref()?.table_view.as_ref()?.view.clone();
        appearance.update(cx, |view, cx| view.set_appearance(self.locale, theme, cx));
        let results = self.results.as_ref()?;
        let table = results.table_view.as_ref()?;
        let locale = self.locale;
        // Compare tables keeps its two ways to read the result here too, on
        // the same grid: the kind of row and the place are not lost.
        let compared = results.differences();
        let pairs = compared.filter(|_| !self.plain_comparison);
        let dimensions = match pairs {
            Some(pairs) => pairs.caption(locale, cx),
            None => table.view.read(cx).dimensions().to_string(),
        };
        let compares = compared.is_some();
        let shows_pairs = pairs.is_some();
        let bar = compared.map(|_| {
            self.differences_bar(compared, theme, cx)
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(theme.border))
        });
        let body = match pairs {
            Some(pairs) => pairs.view(&table.title, theme, cx),
            None => table.view.clone().into_any_element(),
        };
        let part = ui::parts::Parts::new(theme, ui::parts::Density::Compact);
        let close = table_view::toolbar_button(
            part,
            "result-close-full-view",
            locale.label(Msg::Close),
            Icon::Close,
            Some("Esc"),
            theme,
        )
        .track_focus(&table.close);
        let focus_view = table.view.clone();
        let save = results
            .open_table()
            .map(|_| self.result_csv_button(results, theme, cx));
        let save_focus = results.open_table().map(|_| results.export_focus());
        let close_focus = table.close.clone();
        let feedback = results.open_table().and_then(|at| {
            self.result_export
                .feedback_for((results.run_identity(), at))
        });
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(rgb(theme.workspace))
                .text_color(rgb(theme.ink))
                .font(crate::style::interface_font())
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .capture_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                    let key = &event.keystroke;
                    if key.modifiers == gpui::Modifiers::default() && key.key == "escape" {
                        if !event.is_held {
                            let closed_find = !shows_pairs
                                && focus_view.update(cx, |view, cx| view.close_find(w, cx));
                            if !closed_find {
                                s.sheet.table_escape_down = true;
                                s.close_results_table(w, cx);
                            }
                        }
                    } else if key.modifiers.control
                        && !key.modifiers.alt
                        && !key.modifiers.shift
                        && !key.modifiers.platform
                        && key.key == "f"
                    {
                        // The differences have no search of their own.
                        if !shows_pairs {
                            focus_view.update(cx, |view, cx| view.open_find(w, cx));
                        }
                    } else if key.key == "tab"
                        && !key.modifiers.control
                        && !key.modifiers.alt
                        && !key.modifiers.platform
                        && compares
                    {
                        // Only this screen is drawn, so its own order is a loop.
                        if key.modifiers.shift {
                            w.focus_prev(cx);
                        } else {
                            w.focus_next(cx);
                        }
                    } else if key.key == "tab"
                        && !key.modifiers.control
                        && !key.modifiers.alt
                        && !key.modifiers.platform
                    {
                        let stops: Vec<_> = save_focus
                            .iter()
                            .cloned()
                            .chain([close_focus.clone()])
                            .chain(focus_view.read(cx).tab_stops(cx))
                            .collect();
                        let next =
                            stops
                                .iter()
                                .position(|focus| focus.is_focused(w))
                                .map_or(0, |at| {
                                    (at + if key.modifiers.shift {
                                        stops.len() - 1
                                    } else {
                                        1
                                    }) % stops.len()
                                });
                        w.focus(&stops[next], cx);
                    } else {
                        return;
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }))
                // A separate screen: a painted cover leaves native focus and
                // accessibility actions on the workbench underneath alive.
                .child(
                    div()
                        .h(px(shell.layout.chrome.tabs as f32))
                        .relative()
                        .children(self.bar_drag_area())
                        .flex_none()
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(rgb(theme.titlebar))
                        .child("Lensweft Studio"),
                )
                .child(
                    div()
                        .id("result-full-table")
                        .debug_selector(|| "result-full-table".into())
                        .role(Role::Dialog)
                        .aria_label(format!("{} · {dimensions}", table.title))
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_3()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(rgb(theme.border))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .id("result-full-table-title")
                                                .role(Role::Heading)
                                                .aria_label(table.title.clone())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(metrics::TITLE))
                                                .line_height(px(metrics::TITLE_LINE))
                                                .truncate()
                                                .child(table.title.clone()),
                                        )
                                        .child(part.caption(dimensions))
                                        .children(
                                            table.detail.clone().map(|detail| part.note(detail)),
                                        ),
                                )
                                .children(save)
                                .child(in_memory_run::pressed(
                                    close,
                                    cx,
                                    Self::close_results_table,
                                )),
                        )
                        .children(feedback.map(|(words, error)| {
                            div()
                                .id("run-export-status")
                                .debug_selector(|| "run-export-status".into())
                                .role(Role::Status)
                                .aria_label(words.clone())
                                .truncate()
                                .px_3()
                                .text_color(rgb(if error { theme.danger } else { theme.muted }))
                                .child(words)
                        }))
                        .children(bar)
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                // Room for the ring of the grid's focus.
                                .when(shows_pairs, |body| body.p(px(3.)))
                                .child(body),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{most, natural};

    #[cfg(all(target_os = "linux", debug_assertions))]
    fn table_result(
        app: &mut gpui::TestAppContext,
    ) -> (gpui::Entity<super::Studio>, &mut gpui::VisualTestContext) {
        use super::*;
        use lensweft_editor::{
            Bindings, EditorSession, Input, Scalar, Scope, Variable, WorkflowDocument,
            workflow::WorkflowDraft,
        };
        use lensweft_runtime::runtime_v1::Value;
        use std::time::Duration;
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |key| Id::new(key).unwrap();
        let action = Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(" done ".into()))].into(),
                outputs: [("text".into(), id("first"))].into(),
            },
        )
        .unwrap();
        let doc = WorkflowDocument::with_variables(
            id("flow"),
            0,
            vec![Node::Action {
                id: id("trim"),
                action,
            }],
            vec![Variable {
                id: id("first"),
                name: "Answer".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            }],
        )
        .unwrap();
        let draft = Draft::new(WorkflowDraft::new("Flow", EditorSession::new(doc)));
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        test.run_until_parked();
        test.simulate_keystrokes("ctrl-f5");
        for _ in 0..40 {
            test.run_until_parked();
            if studio.read_with(test, |s, _| s.last_report().is_some()) {
                break;
            }
            test.executor().advance_clock(Duration::from_millis(20));
        }
        assert!(studio.read_with(test, |s, _| s.last_report().is_some()));
        results::tests::give(
            &studio,
            test,
            vec![(
                "first",
                Value::Table(result_export::tests::read_table(b"Item\nTea\n")),
            )],
        );
        (studio, test)
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn full_table_background_cannot_receive_focus_or_run(app: &mut gpui::TestAppContext) {
        use super::*;
        use gpui::Modifiers;
        let (studio, test) = table_result(app);
        studio.update_in(test, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("trim").unwrap());
            s.camera = Camera::Manual(1.25);
            s.workbench.prefs[0].open = false;
            c.notify();
        });
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        let snapshot = |s: &Studio, _: &App| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.workbench.clone(),
                s.camera,
                s.scroll.offset(),
            )
        };
        let before = studio.read_with(test, snapshot);
        let background_run = test.debug_bounds("runtime-v1-run").unwrap().center();
        let at = test.debug_bounds("result-open-full-view").unwrap().center();
        test.simulate_click(at, Modifiers::default());
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        studio.read_with(test, |s, _| {
            assert!(s.results.as_ref().unwrap().table_view.is_some());
        });
        assert!(
            test.debug_bounds("runtime-v1-run").is_none(),
            "background Run is still mounted"
        );
        // Mouse and a stale native focus handle cannot invoke the old bar.
        test.simulate_click(background_run, Modifiers::default());
        studio.update_in(test, |s, w, c| {
            assert!(!s.runtime_run_trigger.is_rendered(w));
            w.focus(&s.runtime_run_trigger, c);
        });
        test.simulate_keystrokes("enter ctrl-f5 ctrl-z delete");
        test.run_until_parked();
        studio.read_with(test, |s, _| assert!(s.in_memory.is_none()));
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(!tree.contains("Run in memory"));
            assert!(!tree.contains("Chạy trong bộ nhớ"));
        });
        studio.update_in(test, |s, w, c| {
            let view = &s
                .results
                .as_ref()
                .unwrap()
                .table_view
                .as_ref()
                .unwrap()
                .view;
            w.focus(&view.read(c).focus_handle(), c);
        });
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        let after = studio.read_with(test, snapshot);
        assert_eq!(before.0, after.0, "workflow bytes");
        assert_eq!(before.1, after.1, "undo history");
        assert_eq!(before.2, after.2, "selection");
        assert_eq!(before.3, after.3, "open panels");
        assert!(before.4 == after.4, "camera zoom");
        assert_eq!(before.5, after.5, "canvas position");
        assert!(test.debug_bounds("runtime-v1-run").is_some());
        // An active run cannot be replaced by a table visit, and keeps Stop.
        studio.update_in(test, |s, w, c| s.run_and_hold(w, c));
        test.run_until_parked();
        let generation = studio.read_with(test, |s, _| s.in_memory_generation);
        test.simulate_keystrokes("ctrl-enter");
        studio.read_with(test, |s, _| {
            assert!(s.results.as_ref().is_none_or(|r| r.table_view.is_none()));
            assert_eq!(s.in_memory_generation, generation);
            assert!(s.run_goes_on());
        });
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_some());
        studio.read_with(test, |s, _| s.let_run_end());
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn full_table_held_escape_closes_only_find_and_fresh_escape_restores_opener(
        app: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (studio, test) = table_result(app);
        let opener = test.update(|w, c| w.focused(c).expect("result reader focus"));
        test.simulate_keystrokes("ctrl-enter");
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        assert!(test.debug_bounds("result-full-table").is_some());
        test.simulate_keystrokes("ctrl-f");
        test.simulate_input("Tea");
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        // Appearance changes retain the visit and current selection.
        studio.update_in(test, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            s.results_change_language(w, c);
            c.notify();
        });
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        test.update(|w, _| assert!(w.debug_a11y_tree_json().unwrap().contains("1 hàng")));
        let keystroke = gpui::Keystroke::parse("escape").unwrap();
        for is_held in [false, true] {
            test.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            });
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            assert!(
                test.debug_bounds("result-full-table").is_some(),
                "one held Escape must leave the table open"
            );
            assert!(test.debug_bounds("table-view-next").is_none());
        }
        test.simulate_event(gpui::KeyUpEvent { keystroke });
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        assert!(test.debug_bounds("result-full-table").is_none());
        assert!(test.update(|w, _| opener.is_focused(w)));
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    #[gpui::test]
    fn full_table_held_escape_preserves_results_and_restores_opener(
        app: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (studio, test) = table_result(app);
        for full in [false, true] {
            studio.update_in(test, |s, w, c| {
                if full {
                    s.open_results_over(w, c);
                }
                assert_eq!(s.lower_is_full(), full);
            });
            let opener = test.update(|w, c| w.focused(c).expect("result reader focus"));
            test.simulate_keystrokes("ctrl-enter");
            test.run_until_parked();
            assert!(studio.read_with(test, |s, _| {
                s.results.as_ref().unwrap().table_view.is_some()
            }));

            let keystroke = gpui::Keystroke::parse("escape").unwrap();
            for is_held in [false, true, true] {
                test.simulate_event(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                test.run_until_parked();
                studio.read_with(test, |s, _| {
                    assert!(s.results.as_ref().unwrap().table_view.is_none());
                    assert_eq!(s.lower_tab(), Some(lower_panel::Tab::Results));
                    assert_eq!(s.lower_is_full(), full);
                });
                assert!(test.update(|w, _| opener.is_focused(w)));
            }
            // The next physical press must also work if the first key-up was lost.
            if full {
                test.simulate_event(gpui::KeyUpEvent { keystroke });
            }
            test.simulate_keystrokes("escape");
            test.run_until_parked();
            studio.read_with(test, |s, _| {
                assert_eq!(s.lower_tab(), full.then_some(lower_panel::Tab::Results));
                assert!(!s.lower_is_full());
            });
        }
    }

    #[test]
    fn few_rows_take_little_room_and_many_rows_not_all_of_it() {
        assert_eq!(natural(1, 0, 1000.), 208.);
        assert!(natural(6, 0, 1000.) > natural(4, 0, 1000.));
        assert_eq!(natural(10_000, 2, 1000.), 420.);
        assert_eq!(natural(2, 40, 700.), 294.);
        assert_eq!(most(1040.), 748.);
        assert_eq!(most(640.), 460.);
    }
}
