//! The files one run would read, each confirmed by the user in Run setup.
//! A path in the workflow only asks. The exact file that was open when the
//! user chose it is the one that the run may read, for this run alone.
use super::*;
use lensweft_runtime::{
    ReadError, SelectedFile,
    file_grants::FileGrants,
    runtime_v1::{NeededPath, RunKey, file_needs},
};
use lensweft_wait::StopSignal;
use std::sync::Arc;

const NOT_CHOSEN: Msg = Msg::Source(
    "Choose this file before running.",
    "Hãy chọn tệp này trước khi chạy.",
);
const DIALOG_FAILED: Msg = Msg::Source(
    "The system dialog could not open. Try again.",
    "Không mở được hộp thoại hệ thống. Hãy thử lại.",
);
const NOT_TEXT: Msg = Msg::Source(
    "That path cannot be used. Choose another file.",
    "Không dùng được đường dẫn đó. Hãy chọn tệp khác.",
);

enum Choice {
    Empty,
    /// The system dialog is open, or the chosen file is being opened.
    Opening(Rc<()>),
    Ready(SelectedFile),
    Refused(ReadError),
    Failed(Msg),
}

/// One path, with every step that asks for it.
struct Row {
    path: NeededPath,
    caption: String,
    steps: Vec<(Id, String)>,
    choice: Choice,
    confirm: FocusHandle,
    browse: FocusHandle,
}

impl Row {
    fn literal(&self) -> Option<&str> {
        match &self.path {
            NeededPath::Literal(path) => Some(path),
            NeededPath::Input(_) => None,
        }
    }

    fn first_focus(&self) -> &FocusHandle {
        if self.literal().is_some() {
            &self.confirm
        } else {
            &self.browse
        }
    }

    fn controls(&self) -> impl Iterator<Item = &FocusHandle> {
        self.literal()
            .is_some()
            .then_some(&self.confirm)
            .into_iter()
            .chain(Some(&self.browse))
    }
}

/// The grants, then ID, name and value of each Input a chosen file fills.
type Granted = (FileGrants, Vec<(Id, String, String)>);

#[derive(Default)]
pub(super) struct Files {
    rows: Vec<Row>,
    validate: bool,
}

impl Files {
    pub(super) fn of(draft: &Draft, locale: Locale, c: &App) -> Self {
        let document = draft.document();
        let names = file_form::name_counts(document.variables());
        let mut rows: Vec<Row> = Vec::new();
        for need in file_needs(document) {
            let title = draft
                .node(&need.node)
                .map_or(need.action, |node| draft.localized_title(node, locale))
                .to_owned();
            if let Some(row) = rows.iter_mut().find(|row| row.path == need.path) {
                row.steps.push((need.node, title));
                continue;
            }
            let caption = match &need.path {
                NeededPath::Literal(path) => run_results::readable(path),
                NeededPath::Input(id) => document
                    .variables()
                    .iter()
                    .find(|variable| &variable.id == id)
                    .map_or_else(
                        || id.as_str().to_owned(),
                        |variable| file_form::variable_label(variable, &names),
                    ),
            };
            rows.push(Row {
                path: need.path,
                caption,
                steps: vec![(need.node, title)],
                choice: Choice::Empty,
                confirm: c.focus_handle().tab_stop(true),
                browse: c.focus_handle().tab_stop(true),
            });
        }
        Self {
            rows,
            validate: false,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether choosing a file here also gives this Input its value.
    pub(super) fn covers(&self, input: &Id) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(&row.path, NeededPath::Input(id) if id == input))
    }

    pub(super) fn first_focus(&self) -> Option<FocusHandle> {
        Some(self.rows.first()?.first_focus().clone())
    }

    /// Every control with the index of its row.
    pub(super) fn controls(&self) -> impl Iterator<Item = (usize, FocusHandle)> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(index, row)| row.controls().map(move |focus| (index, focus.clone())))
    }

    /// The first row without a file, marked for the user.
    pub(super) fn missing(&mut self) -> Option<(usize, FocusHandle)> {
        let index = self
            .rows
            .iter()
            .position(|row| !matches!(row.choice, Choice::Ready(_)))?;
        self.validate = true;
        Some((index, self.rows[index].first_focus().clone()))
    }

    /// Turn the choices into the grants of this very run and the values of the
    /// Inputs they stand for. The choices are used up, or none of them is.
    pub(super) fn grant(&mut self, run: RunKey) -> Result<Granted, FocusHandle> {
        let mut grants = FileGrants::for_run(run);
        let mut inputs = Vec::new();
        for row in &mut self.rows {
            let Choice::Ready(file) = &row.choice else {
                return Err(row.first_focus().clone());
            };
            let requested = match &row.path {
                NeededPath::Literal(path) => path.clone(),
                NeededPath::Input(id) => {
                    let value = file.scope().to_owned();
                    inputs.push((id.clone(), row.caption.clone(), value.clone()));
                    value
                }
            };
            let shared: Result<Vec<_>, _> = row.steps.iter().map(|_| file.share()).collect();
            match shared {
                Ok(files) => {
                    for ((node, _), file) in row.steps.iter().zip(files) {
                        grants.grant(node.clone(), requested.clone(), file);
                    }
                }
                Err(error) => {
                    row.choice = Choice::Refused(error);
                    return Err(row.first_focus().clone());
                }
            }
        }
        self.rows.clear();
        Ok((grants, inputs))
    }

    /// The row a painted control belongs to, and whether it confirms.
    fn target(&self, painted: &FocusHandle) -> Option<(usize, bool)> {
        self.rows.iter().enumerate().find_map(|(index, row)| {
            row.controls()
                .any(|focus| focus == painted)
                .then_some((index, painted == &row.confirm))
        })
    }
}

fn hold(scope: String) -> Result<SelectedFile, ReadError> {
    let stop = StopSignal::default();
    let deadline = Deadline::after(Duration::from_secs(2)).expect("valid fixed duration");
    SelectedFile::hold(scope, Arc::new(stop.control()), deadline)
}

impl Studio {
    fn choosable_files(&mut self) -> Option<&mut Files> {
        let panel = self.in_memory.as_ref()?;
        if panel.active.is_some() || panel.authored_check.is_some() || !panel.current(self) {
            return None;
        }
        Some(&mut self.in_memory.as_mut()?.files)
    }

    fn choose_run_file(&mut self, painted: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        if !w.is_window_active() || !painted.is_rendered(w) {
            return;
        }
        let locale = self.locale;
        let Some(files) = self.choosable_files() else {
            return;
        };
        let Some((index, confirms)) = files.target(painted) else {
            return;
        };
        let row = &mut files.rows[index];
        if matches!(row.choice, Choice::Opening(_)) {
            return;
        }
        let ticket = Rc::new(());
        let path = row.literal().filter(|_| confirms).map(str::to_owned);
        let before = std::mem::replace(&mut row.choice, Choice::Opening(ticket.clone()));
        let prompt = path.is_none().then(|| {
            c.stop_active_drag(w);
            c.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(
                    locale
                        .label(Msg::Source("Choose the file to read", "Chọn tệp cần đọc"))
                        .into(),
                ),
            })
        });
        c.notify();
        let executor = c.background_executor().clone();
        c.spawn_in(w, async move |this, cx| {
            let picked = match (path, prompt) {
                (Some(path), _) => Ok(path),
                (None, Some(prompt)) => match prompt.await {
                    // Cancelling the dialog keeps whatever was chosen before.
                    Ok(Ok(None)) => Err(before),
                    Ok(Ok(Some(paths))) => match paths.first() {
                        Some(path) => path
                            .to_str()
                            .map(str::to_owned)
                            .ok_or(Choice::Failed(NOT_TEXT)),
                        None => Err(before),
                    },
                    _ => Err(Choice::Failed(DIALOG_FAILED)),
                },
                (None, None) => return,
            };
            let choice = match picked {
                Err(choice) => choice,
                Ok(path) => match executor.spawn(async move { hold(path) }).await {
                    Ok(file) => Choice::Ready(file),
                    Err(error) => Choice::Refused(error),
                },
            };
            let _ = this.update_in(cx, |s, w, c| s.settle_run_file(&ticket, choice, w, c));
        })
        .detach();
    }

    /// Only the setup that asked can take the answer.
    fn settle_run_file(
        &mut self,
        ticket: &Rc<()>,
        choice: Choice,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(files) = self.choosable_files() else {
            return;
        };
        let Some(index) = files.rows.iter().position(
            |row| matches!(&row.choice, Choice::Opening(open) if Rc::ptr_eq(open, ticket)),
        ) else {
            return;
        };
        let ready = matches!(choice, Choice::Ready(_));
        files.rows[index].choice = choice;
        // Carry the keyboard on: the next file to choose, then Run.
        let held = files.rows[index]
            .controls()
            .any(|focus| focus.is_focused(w));
        let next = files
            .rows
            .iter()
            .find(|row| !matches!(row.choice, Choice::Ready(_)))
            .map(|row| row.first_focus().clone());
        if ready && held {
            let panel = self.in_memory.as_ref().expect("current run setup");
            // An Input field that comes first may still need its value.
            let launch = panel.launch.clone();
            w.focus(&next.unwrap_or(launch), c);
        }
        c.notify();
    }

    pub(super) fn run_file_heading(&self, theme: Theme) -> Stateful<Div> {
        let title = self.locale.label(Msg::Source(
            "Files this run will read",
            "Các tệp lượt chạy này sẽ đọc",
        ));
        let note = self.locale.label(Msg::Source(
            "The workflow only asks. Nothing is read until you choose the file and press Run.",
            "Quy trình chỉ yêu cầu. Chưa đọc gì cho tới khi bạn chọn tệp và nhấn Chạy.",
        ));
        div()
            .id("run-files-heading")
            .debug_selector(|| "run-files-heading".into())
            .role(Role::Group)
            .aria_label(title)
            .aria_description(note)
            .flex_none()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(run_rows::note(theme, note))
    }

    pub(super) fn run_file_rows(
        &self,
        files: &Files,
        theme: Theme,
        c: &Context<Self>,
    ) -> Vec<AnyElement> {
        files
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                self.run_file_row(index, row, files.validate, theme, c)
                    .into_any_element()
            })
            .collect()
    }

    fn run_file_row(
        &self,
        index: usize,
        row: &Row,
        validate: bool,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let l = self.locale;
        let steps = row
            .steps
            .iter()
            .map(|(_, title)| title.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let readers = format!(
            "{} {steps}",
            l.label(Msg::Source("Read by", "Được đọc bởi"))
        );
        let (state, tone, role) = match &row.choice {
            Choice::Ready(file) => (
                format!(
                    "{} {}",
                    l.label(Msg::Source("Ready:", "Sẵn sàng:")),
                    run_results::readable(file.scope())
                ),
                theme.success,
                Role::Status,
            ),
            Choice::Opening(_) => (
                l.label(Msg::Source("Opening…", "Đang mở…")).to_owned(),
                theme.muted,
                Role::Status,
            ),
            Choice::Refused(error) => (
                run_results::file_message(*error, l).to_owned(),
                theme.danger,
                Role::Alert,
            ),
            Choice::Failed(reason) => (l.label(*reason).to_owned(), theme.danger, Role::Alert),
            Choice::Empty if validate => {
                (l.label(NOT_CHOSEN).to_owned(), theme.danger, Role::Alert)
            }
            Choice::Empty => (
                l.label(Msg::Source("Not chosen yet", "Chưa chọn"))
                    .to_owned(),
                theme.muted,
                Role::Status,
            ),
        };
        let control = |focus: &FocusHandle, name: &'static str, text: &'static str| {
            let click = focus.clone();
            let key = focus.clone();
            button(theme, (ElementId::from(focus), name))
                .debug_selector(move || format!("{name}-{index}"))
                .track_focus(focus)
                .key_context("ActivateChoice")
                .aria_label(format!("{text} · {} · {steps}", row.caption))
                .px_2()
                .border_color(rgb(theme.control_outline))
                .child(text)
                .on_action(
                    c.listener(move |s, _: &ActivateChoice, w, c| s.choose_run_file(&key, w, c)),
                )
                .on_click(c.listener(move |s, _, w, c| s.choose_run_file(&click, w, c)))
        };
        div()
            .id(("run-file", index))
            .debug_selector(move || format!("run-file-{index}"))
            .role(Role::Group)
            .aria_label(format!("{} · {readers}", row.caption))
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(row.caption.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(readers),
                    )
                    .child(
                        div()
                            .id("run-file-state")
                            .debug_selector(move || format!("run-file-state-{index}"))
                            .role(role)
                            .aria_label(state.clone())
                            .whitespace_normal()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(tone))
                            .child(state),
                    ),
            )
            .when(row.literal().is_some(), |line| {
                line.child(control(
                    &row.confirm,
                    "run-file-confirm",
                    l.label(Msg::Source("Use this file", "Dùng tệp này")),
                ))
            })
            .child(control(
                &row.browse,
                "run-file-browse",
                l.label(Msg::Source("Choose file…", "Chọn tệp…")),
            ))
    }
}
