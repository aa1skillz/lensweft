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
    scroll: ScrollHandle,
}

impl Tools {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            chosen: Tool::Run,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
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
}

impl Panel {
    pub(super) fn tools_shown(&self, window: &Window) -> bool {
        self.report_ready()
            && !self.compact(window)
            && f32::from(window.viewport_size().height) >= MIN_WINDOW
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
            problems.push(Problem {
                step: report.rejected_node.as_ref().or(failed).cloned(),
                text: text.into(),
                run: true,
            });
        }
        if let Some(draft) = self.document.editable() {
            problems.extend(
                draft_test::setup_issues(draft, self.locale)
                    .into_iter()
                    .map(|(step, text)| Problem {
                        step,
                        text,
                        run: false,
                    }),
            );
        }
        problems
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
            button(theme, (ElementId::from(focus), tool.selector()))
                .debug_selector(move || tool.selector().into())
                .role(Role::Tab)
                .aria_selected(selected)
                .aria_label(name)
                .aria_keyshortcuts("Left Right Home End Enter Space")
                .track_focus(focus)
                .tab_stop(selected)
                .relative()
                .h_full()
                .px_2()
                .text_color(rgb(tone))
                .when(selected, |tab| tab.child(run_rows::tab_mark(theme)))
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
        Some(
            div()
                .id("run-dock-tools")
                .debug_selector(|| "run-dock-tools".into())
                .role(Role::TabList)
                .aria_label(locale.label(Msg::Source("Run tools", "Công cụ lượt chạy")))
                .flex()
                .flex_none()
                .h(px(metrics::BUTTON))
                .px_1()
                .gap_1()
                .bg(rgb(theme.panel))
                .border_b_1()
                .border_color(rgb(theme.border))
                .children(tabs)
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
        let rows = match tool {
            Tool::Run => return None,
            Tool::Problems => self.problem_rows(active, report, theme),
            Tool::DataLens => self.data_lens_rows(theme),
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
        Some((
            host.into_any_element(),
            DockNavigation::new(vec![panel.controls.reading.clone()]),
        ))
    }

    fn problem_rows(&self, active: &Active, report: &RunReport, theme: Theme) -> Vec<AnyElement> {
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
            return vec![run_rows::note(theme, locale.label(text)).into_any_element()];
        }
        let titles = active
            .summary
            .as_ref()
            .map(run_summary::Summary::titles)
            .unwrap_or_default();
        let more = more_row(theme, locale, problems.len());
        problems
            .into_iter()
            .take(ROWS)
            .enumerate()
            .map(|(index, problem)| {
                let (tone, source) = if problem.run {
                    (theme.danger, Msg::Source("Run", "Chạy"))
                } else {
                    (theme.warning, Msg::Source("Draft", "Bản nháp"))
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
                run_rows::row(
                    theme,
                    ("run-problem", index),
                    format!("run-problem-{index}"),
                    name,
                )
                .child(Icon::Warning.glyph(tone))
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
            .collect()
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
            Msg::Source("No variables are declared.", "Chưa khai báo biến nào.")
        } else {
            Msg::Source(
                "Authored bindings. Run values are under Run.",
                "Liên kết đã soạn. Giá trị lượt chạy nằm ở tab Chạy.",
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
                    run_rows::row(
                        theme,
                        ("run-lens", index),
                        format!("run-lens-{index}"),
                        name,
                    )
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
fn more_row(theme: Theme, locale: Locale, total: usize) -> Option<AnyElement> {
    let more = total.checked_sub(ROWS).filter(|more| *more > 0)?;
    let text = format!(
        "{}: {}",
        locale.label(Msg::Source("Not shown", "Chưa hiển thị")),
        locale.quantity(more)
    );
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
