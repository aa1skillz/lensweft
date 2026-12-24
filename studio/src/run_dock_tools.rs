//! Tool tabs above the terminal Run report: Run, Problems and Data Lens.
//! Both extra views read the current draft and this visit's own report. They
//! show authored facts only, never a run value, and edit nothing.
use super::*;

/// The strip needs its own line. Shorter windows keep the report's room.
const MIN_WINDOW: f32 = 700.;
/// Each view stays bounded; Variables lists every declaration.
const ROWS: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Run,
    Problems,
    DataLens,
}

impl Tool {
    const ALL: [Self; 3] = [Self::Run, Self::Problems, Self::DataLens];

    fn selector(self) -> &'static str {
        match self {
            Self::Run => "run-dock-tool-run",
            Self::Problems => "run-dock-tool-problems",
            Self::DataLens => "run-dock-tool-data-lens",
        }
    }

    fn caption(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Run => Msg::Source("Run", "Chạy"),
            Self::Problems => Msg::Source("Problems", "Vấn đề"),
            Self::DataLens => Msg::Source("Data Lens", "Data Lens"),
        })
    }

    fn icon(self) -> Icon {
        match self {
            Self::Run => Icon::Start,
            Self::Problems => Icon::Warning,
            Self::DataLens => Icon::Table,
        }
    }
}

pub(super) struct Tools {
    chosen: Tool,
    tabs: [FocusHandle; 3],
    problems: Vec<FocusHandle>,
    scroll: ScrollHandle,
}

impl Tools {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            chosen: Tool::Run,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            problems: (0..ROWS)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            scroll: ScrollHandle::new(),
        }
    }

    /// A new run always opens on its own report.
    pub(super) fn reset(&mut self) {
        self.chosen = Tool::Run;
    }

    pub(super) fn focus(&self) -> &FocusHandle {
        &self.tabs[self.chosen as usize]
    }

    pub(super) fn all(&self) -> &[FocusHandle] {
        &self.tabs
    }
}

struct Problem {
    step: Option<Id>,
    text: String,
    run: bool,
    /// It did not end the run.
    passed: bool,
}

impl Panel {
    pub(super) fn tools_shown(&self, window: &Window) -> bool {
        self.report_ready()
            && !self.compact(window)
            && f32::from(window_frame::screen_size(window).height) >= MIN_WINDOW
    }

    /// A hidden strip cannot leave the report behind another view.
    pub(super) fn tool(&self, window: &Window) -> Tool {
        if self.tools_shown(window) {
            self.tools.chosen
        } else {
            Tool::Run
        }
    }
}

impl Studio {
    fn choose_run_tool(
        &mut self,
        identity: RunIdentity,
        tool: Tool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && panel.tools_shown(w)
                    && panel
                        .active
                        .as_ref()
                        .is_some_and(|active| active.identity == identity)
            })
        {
            return;
        }
        let tools = &mut self.in_memory.as_mut().expect("checked Run visit").tools;
        if tools.chosen != tool {
            tools.chosen = tool;
            tools.scroll.set_offset(point(px(0.), px(0.)));
        }
        w.focus(&tools.tabs[tool as usize], c);
        c.notify();
    }

    /// The run's own failure first, then the fields the draft still needs.
    /// Simulator coverage is not a problem with the workflow.
    fn run_problems(&self, active: &Active, report: &RunReport) -> Vec<Problem> {
        let mut problems = Vec::new();
        if let Some(text) = run_results::native_problem(report, self.locale) {
            let failed = active.summary.as_ref().and_then(|s| s.failed_step());
            let step = report.rejected_node.as_ref().or(failed).cloned();
            let at = active.summary.as_ref().zip(step.as_ref());
            // A loop limit names its loop. A step inside a loop adds its item.
            let text = at
                .and_then(|(summary, step)| {
                    summary.loop_limit(report, step, self.locale).or_else(|| {
                        let progress = summary.progress(step)?;
                        Some(format!("{text} · {progress}"))
                    })
                })
                .unwrap_or_else(|| text.to_owned());
            problems.push(Problem {
                step,
                text,
                run: true,
                passed: false,
            });
        }
        problems.extend(report.caught.iter().map(|caught| Problem {
            step: Some(caught.step.clone()),
            text: run_results::caught_outcome(report.terminal, caught, self.locale).to_owned(),
            run: true,
            passed: true,
        }));
        if let Some(draft) = self.document.editable() {
            problems.extend(
                draft_test::setup_issues(draft, self.locale)
                    .into_iter()
                    .map(|(step, text)| Problem {
                        step,
                        text,
                        run: false,
                        passed: false,
                    }),
            );
        }
        problems
    }

    pub(super) fn reveal_run_problem(
        &mut self,
        identity: RunIdentity,
        index: usize,
        node: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.in_memory.as_ref().filter(|panel| {
            w.is_window_active() && panel.current(self) && panel.tool(w) == Tool::Problems
        }) else {
            return;
        };
        let painted = panel.tools.problems[index].clone();
        let current = panel
            .active
            .as_ref()
            .filter(|active| active.identity == identity)
            .and_then(|active| Some((active, active.report.as_ref()?)))
            .and_then(|(active, report)| self.run_problems(active, report).into_iter().nth(index));
        if painted.is_rendered(w) && current.is_some_and(|p| p.step.as_ref() == Some(node)) {
            self.reveal_reported_step(node, &painted, w, c);
        }
    }

    pub(super) fn run_tool_strip(
        &self,
        panel: &Panel,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<AnyElement> {
        let active = panel.active.as_ref()?;
        let report = active.report.as_ref()?;
        let identity = active.identity;
        let locale = self.locale;
        let count = self.run_problems(active, report).len();
        let tabs = Tool::ALL.into_iter().map(|tool| {
            let selected = panel.tools.chosen == tool;
            let tone = if selected { theme.accent } else { theme.muted };
            let caption = tool.caption(locale);
            let name = if tool == Tool::Problems {
                format!("{caption} ({})", locale.quantity(count))
            } else {
                caption.to_owned()
            };
            let focus = &panel.tools.tabs[tool as usize];
            let key_focus = focus.clone();
            let back = panel.controls.back.clone();
            run_rows::strip_tab(theme, (ElementId::from(focus), tool.selector()), selected)
                .debug_selector(move || tool.selector().into())
                .role(Role::Tab)
                .aria_selected(selected)
                .aria_label(name)
                .aria_keyshortcuts("Left Right Home End Enter Space")
                .track_focus(focus)
                .tab_stop(selected)
                .child(tool.icon().glyph(tone))
                .child(caption)
                .when(tool == Tool::Problems, |tab| {
                    tab.child(
                        div()
                            .px_1()
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .bg(rgb(theme.hover))
                            .text_size(px(metrics::CAPTION))
                            .child(locale.quantity(count)),
                    )
                })
                .capture_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                    if !key_focus.is_focused(w) || event.keystroke.modifiers.modified() {
                        return;
                    }
                    // Escape goes up one level: to the report, then to editing.
                    if tool == Tool::Run && event.keystroke.key == "escape" {
                        if !event.is_held {
                            s.invoke_in_memory_back(&back, true, w, c);
                        }
                        w.prevent_default();
                        c.stop_propagation();
                        return;
                    }
                    let at = tool as usize;
                    let next = match event.keystroke.key.as_str() {
                        "left" => (at + 2) % 3,
                        "right" => (at + 1) % 3,
                        "home" | "escape" => 0,
                        "end" => 2,
                        "enter" | "space" => at,
                        _ => return,
                    };
                    w.prevent_default();
                    c.stop_propagation();
                    if !event.is_held {
                        s.choose_run_tool(identity, Tool::ALL[next], w, c);
                    }
                }))
                .on_click(c.listener(move |s, _, w, c| s.choose_run_tool(identity, tool, w, c)))
        });
        // The report has its own Return to editing. The other views need one too.
        let way_back = (panel.tools.chosen != Tool::Run).then(|| {
            let back = panel.controls.back.clone();
            let click = back.clone();
            let key = back.clone();
            let name = locale.label(Msg::Source("Return to editing", "Quay lại chỉnh sửa"));
            button(theme, (ElementId::from(&back), "run-tool-back"))
                .debug_selector(|| "run-tool-back".into())
                .track_focus(&back)
                .aria_label(name)
                .ml_auto()
                .px_2()
                .text_color(rgb(theme.accent))
                .child(name)
                .on_click(c.listener(move |s, _, w, c| s.invoke_in_memory_back(&click, true, w, c)))
                .on_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "enter" | "space" if !event.is_held => {
                            s.invoke_in_memory_back(&key, true, w, c);
                        }
                        "escape" if !event.is_held => {
                            s.choose_run_tool(identity, Tool::Run, w, c);
                        }
                        _ => return,
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }))
        });
        Some(
            div()
                .id("run-dock-tools")
                .rounded_t(px(metrics::CARD_RADIUS))
                .debug_selector(|| "run-dock-tools".into())
                .flex()
                .flex_none()
                .h(px(metrics::BUTTON))
                .px_1()
                .gap_1()
                .bg(rgb(theme.panel))
                .border_b_1()
                .border_color(rgb(theme.border))
                .child(
                    div()
                        .id("run-dock-tabs")
                        .role(Role::TabList)
                        .aria_label(locale.label(Msg::Source("Run tools", "Công cụ lượt chạy")))
                        .flex()
                        .gap_1()
                        .children(tabs),
                )
                .children(way_back)
                .into_any_element(),
        )
    }

    /// The Problems or Data Lens body. None keeps the Run report.
    pub(super) fn run_tool_view(
        &self,
        panel: &Panel,
        window: &Window,
        c: &Context<Self>,
    ) -> Option<(AnyElement, DockNavigation)> {
        let active = panel.active.as_ref()?;
        let report = active.report.as_ref()?;
        let theme = self.theme();
        let tool = panel.tool(window);
        let (rows, links) = match tool {
            Tool::Run => return None,
            Tool::Problems => self.problem_rows(panel, active, report, window, c),
            Tool::DataLens => (self.data_lens_rows(theme), Vec::new()),
        };
        let identity = active.identity;
        let reading = panel.controls.reading.clone();
        let scroll = panel.tools.scroll.clone();
        let body = div()
            .id((ElementId::from(&reading), "run-tool-reading"))
            .debug_selector(|| "run-tool-reading".into())
            .role(Role::TabPanel)
            .aria_label(tool.caption(self.locale))
            .aria_keyshortcuts("PageUp PageDown Home End")
            .track_focus(&reading)
            .focus_visible(move |style| theme.focus_ring(style))
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .children(rows)
            .on_key_down(move |event, w, c| {
                if reading.is_focused(w)
                    && !event.is_held
                    && event.keystroke.modifiers == Modifiers::default()
                    && run_results::scroll_reading(&scroll, &event.keystroke.key, w)
                {
                    w.prevent_default();
                    c.stop_propagation();
                }
            });
        // Escape leaves this view for the Run report, one level at a time.
        let host = div()
            .size_full()
            .min_h_0()
            .on_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                {
                    if !event.is_held {
                        s.choose_run_tool(identity, Tool::Run, w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .child(body);
        let mut order = vec![panel.controls.reading.clone()];
        order.extend(links.iter().map(|(_, focus)| focus.clone()));
        order.push(panel.controls.back.clone());
        let mut navigation = DockNavigation::new(order);
        navigation.rows = Some((panel.tools.scroll.clone(), links));
        Some((host.into_any_element(), navigation))
    }

    /// The rows, and those that lead to a step now in the Designer.
    fn problem_rows(
        &self,
        panel: &Panel,
        active: &Active,
        report: &RunReport,
        window: &Window,
        c: &Context<Self>,
    ) -> (Vec<AnyElement>, Vec<(usize, FocusHandle)>) {
        let theme = self.theme();
        let identity = active.identity;
        let mut links = Vec::new();
        let locale = self.locale;
        let problems = self.run_problems(active, report);
        if problems.is_empty() {
            let text = if report.terminal == runtime_v1::Terminal::Succeeded {
                Msg::Source(
                    "No problems in this run or its draft.",
                    "Không có vấn đề trong lượt chạy hay bản nháp.",
                )
            } else {
                // Only a stopped or cancelled run gets here.
                Msg::Source(
                    "The run ended early. No problems were reported.",
                    "Lượt chạy kết thúc sớm. Không có vấn đề nào được báo.",
                )
            };
            let note = run_rows::note(theme, locale.label(text)).into_any_element();
            return (vec![note], links);
        }
        let titles = active
            .summary
            .as_ref()
            .map(run_summary::Summary::titles)
            .unwrap_or_default();
        let more = more_row(theme, locale, problems.len());
        let rows = problems
            .into_iter()
            .take(ROWS)
            .enumerate()
            .map(|(index, problem)| {
                let target = problem
                    .step
                    .clone()
                    .filter(|step| self.run_summary_reveal_bounds(step, window).is_some());
                let source = if problem.run {
                    Msg::Source("Run", "Chạy")
                } else {
                    Msg::Source("Draft", "Bản nháp")
                };
                let tone = if problem.run && !problem.passed {
                    theme.danger
                } else {
                    theme.warning
                };
                let source = locale.label(source);
                let step = problem.step.map(|id| {
                    titles
                        .iter()
                        .find(|(step, _)| *step == id)
                        .map_or_else(|| id.as_str().to_owned(), |(_, title)| title.clone())
                });
                let name = [Some(source), step.as_deref(), Some(problem.text.as_str())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                let row = if let Some(node) = target {
                    let focus = panel.tools.problems[index].clone();
                    let key_focus = focus.clone();
                    let key_node = node.clone();
                    links.push((index, focus.clone()));
                    let reveal = locale.label(Msg::Source(
                        "Reveal in Designer",
                        "Hiện trong trình thiết kế",
                    ));
                    button(theme, ("run-problem", index))
                        .debug_selector(move || format!("run-problem-{index}"))
                        .aria_label(format!("{name} · {reveal}"))
                        .aria_keyshortcuts("Enter Space")
                        .track_focus(&focus)
                        .h_auto()
                        .min_h(px(run_rows::ROW))
                        .min_w_0()
                        .px_2()
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .on_click(c.listener(move |s, _, w, c| {
                            s.reveal_run_problem(identity, index, &node, w, c)
                        }))
                        .capture_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                            if key_focus.is_focused(w)
                                && !event.keystroke.modifiers.modified()
                                && matches!(event.keystroke.key.as_str(), "enter" | "space")
                            {
                                w.prevent_default();
                                c.stop_propagation();
                                if !event.is_held {
                                    s.reveal_run_problem(identity, index, &key_node, w, c);
                                }
                            }
                        }))
                } else {
                    run_rows::row(("run-problem", index), format!("run-problem-{index}"), name)
                };
                row.child(Icon::Warning.glyph(tone))
                    .children(step.map(|step| {
                        div()
                            .flex_none()
                            .max_w(gpui::relative(0.4))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(step)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(problem.text),
                    )
                    .child(run_rows::badge(theme, source, tone))
                    .into_any_element()
            })
            .chain(more)
            .collect();
        (rows, links)
    }

    /// The selected step's bound fields, or every declaration when the step
    /// has none. Counts come from the same query as the full Data Lens.
    fn data_lens_rows(&self, theme: Theme) -> Vec<AnyElement> {
        let locale = self.locale;
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let entry = match draft.selected_node() {
            Some(Node::Action { action, .. }) => crate::catalog::binding_entry(action),
            _ => None,
        };
        let mut lenses: Vec<_> = entry
            .into_iter()
            .flat_map(|entry| entry.fields().enumerate())
            .filter_map(|(index, field)| {
                let label = locale.label(crate::catalog::binding_label(field)?);
                Some((Some(label), binding_lens_query::inspect(draft, index)?))
            })
            .collect();
        let mut more = None;
        let title = if lenses.is_empty() {
            more = more_row(theme, locale, draft.document().variables().len());
            let declared = draft.document().variables().iter().take(ROWS);
            lenses.extend(declared.filter_map(|variable| {
                binding_lens_query::inspect_declaration(draft, &variable.id)
                    .map(|lens| (None, lens))
            }));
            locale
                .label(Msg::Source("Workflow variables", "Biến của quy trình"))
                .to_owned()
        } else {
            draft
                .selected_node()
                .map(|node| draft.localized_title(node, locale).to_owned())
                .unwrap_or_default()
        };
        let note = locale.label(if lenses.is_empty() {
            Msg::Source("No variables yet.", "Chưa có biến nào.")
        } else {
            Msg::Source(
                "Where the workflow uses each value. Results of a run are under Run.",
                "Nơi quy trình dùng từng giá trị. Kết quả chạy nằm ở tab Chạy.",
            )
        });
        let mut rows = vec![run_rows::heading(theme, title, Some(note)).into_any_element()];
        rows.extend(
            lenses
                .into_iter()
                .enumerate()
                .map(|(index, (field, lens))| {
                    let variable = &lens.variable;
                    let kind = variables::type_label(variable.ty);
                    let uses = format!(
                        "{}: {}",
                        locale.label(Msg::Source("Uses", "Nơi dùng")),
                        locale.quantity(lens.total)
                    );
                    let name = [
                        field,
                        Some(variable.name.as_str()),
                        Some(variable.id.as_str()),
                        Some(kind),
                        Some(uses.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                    run_rows::row(("run-lens", index), format!("run-lens-{index}"), name)
                        .children(field.map(|field| {
                            div()
                                .flex_none()
                                .w(px(140.))
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .child(field)
                        }))
                        .child(Icon::Variable.glyph(theme.muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(variable.name.clone()),
                        )
                        .child(run_rows::badge(theme, kind, theme.muted))
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(uses),
                        )
                        .into_any_element()
                }),
        );
        rows.extend(more);
        rows
    }
}

/// Says how many rows a bounded view leaves out.
fn more_text(locale: Locale, total: usize) -> Option<String> {
    let more = total.checked_sub(ROWS).filter(|more| *more > 0)?;
    Some(format!(
        "{}: {}",
        locale.label(Msg::Source("Not shown", "Chưa hiển thị")),
        locale.quantity(more)
    ))
}

fn more_row(theme: Theme, locale: Locale, total: usize) -> Option<AnyElement> {
    let text = more_text(locale, total)?;
    Some(
        div()
            .debug_selector(|| "run-tool-more".into())
            .py_1()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .child(text)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bounded_view_names_what_it_leaves_out() {
        for total in [0, ROWS] {
            assert_eq!(more_text(Locale::En, total), None);
        }
        assert_eq!(
            more_text(Locale::En, ROWS + 1).as_deref(),
            Some("Not shown: 1")
        );
        assert_eq!(
            more_text(Locale::Vi, ROWS + 7).as_deref(),
            Some("Chưa hiển thị: 7")
        );
    }
}
