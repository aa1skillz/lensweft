//! The rows beside an open form: what the step would give with the settings as
//! they stand now. The steps before it run once and stay in memory while the
//! form is open, so a change of the form runs only this step again. Nothing in
//! the workflow changes, and nothing here is saved or written to a log.
use super::*;
use crate::ui::rows::RowsView;
use gpui::AnyWindowHandle;
use in_memory_run::files::Files;
use lensweft_editor::{
    Scope,
    workflow::{
        OpenedWorkflow,
        column_identity::{authoring_provider::StagedWire, saved::decode_for_run},
    },
};
use lensweft_runtime::{
    csv::DataTable,
    file_grants::FileGrants,
    runtime_v1::{
        ColumnSummary, Failure, Host, Request, RunKey, StepPreview, Terminal, Value,
        column_summary, preview_step,
    },
};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Typing goes on for a moment before rows are worth making.
const PAUSE: Duration = Duration::from_millis(250);
/// A file of the largest size takes seconds to read.
const LONGEST: Duration = Duration::from_secs(30);

pub(super) const CHOOSE_FILE: Msg = Msg::Source(
    "Choose the file to see its rows here. Only the steps before this one run.",
    "Chọn tệp để xem các hàng ở đây. Chỉ các bước trước bước này được chạy.",
);
const ASKS: Msg = Msg::Source(
    "The steps before this one ask for a value when the workflow starts, so there are no rows to show yet.",
    "Các bước trước bước này cần một giá trị khi quy trình bắt đầu, nên chưa có hàng để xem.",
);
const NOT_REACHED: Msg = Msg::Source(
    "The steps before this one did not come to it, so there are no rows to show.",
    "Các bước trước không đi tới bước này, nên không có hàng để xem.",
);
const NO_ROWS: Msg = Msg::Source(
    "The rows cannot be shown here. Run the workflow to see what stops it.",
    "Không xem được các hàng ở đây. Hãy chạy quy trình để biết điều gì chặn lại.",
);

/// The three things that can happen to a row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::studio) enum Pile {
    Stay,
    Go,
    /// A rule could not read its cell there.
    Unread,
}

pub(super) enum State {
    /// Nothing has been asked yet.
    Waiting,
    /// A file on the way is not chosen.
    Files,
    Working,
    Shown,
    /// Why there are no rows.
    None(SharedString),
}

pub(super) struct Shown {
    /// The rows that come into the step.
    pub(super) source: usize,
    pub(super) stay: Option<(usize, RowsView)>,
    pub(super) go: Option<(usize, RowsView)>,
    /// Cells that a rule cannot read, and the first rows with one.
    pub(super) unread: Option<(usize, RowsView)>,
    /// Every row, as long as no rule is finished.
    pub(super) every: RowsView,
}

pub(super) struct Preview {
    pub(super) files: Option<Files>,
    pub(super) state: State,
    pub(super) shown: Option<Shown>,
    pub(super) pile: Pile,
    pub(super) piles: [FocusHandle; 3],
    /// Another number after every new choice of a file.
    selection: u64,
    /// Whole tables of the user. The work has it while it runs, and it goes
    /// with the form.
    kept: Option<StepPreview>,
    visit: Rc<()>,
    /// The same as long as this form is open.
    own: Rc<()>,
    window: AnyWindowHandle,
    stop: StopSignal,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

struct Job {
    /// Every row, the rows that stay and the rows that go.
    wires: Vec<StagedWire>,
    grants: Vec<FileGrants>,
    workflow: Id,
    step: Id,
    output: Id,
    selection: u64,
    inputs: HashMap<Id, Value>,
    columns: Vec<(ColumnRef, String)>,
    /// The name of the column of each rule and how it is read.
    rules: Vec<(String, CellCompare)>,
    stop: StopSignal,
}

struct Made {
    tables: Vec<Arc<DataTable>>,
    unread: (usize, Vec<usize>),
}

enum Ending {
    Made(Made),
    NotReached,
    Failed(Failure),
    Stopped,
}

impl Job {
    fn run(mut self, kept: &mut StepPreview) -> Ending {
        let mut tables = Vec::with_capacity(self.wires.len());
        let deadline = Deadline::after(LONGEST).expect("valid fixed duration");
        let control = self.stop.control();
        for (wire, grants) in self.wires.iter().zip(&self.grants) {
            let request = Request {
                workflow: &wire.bytes,
                workflow_id: &self.workflow,
                revision: wire.revision,
                revision_hash: Sha256::digest(&wire.bytes).into(),
                generation: 1,
                inputs: &self.inputs,
                control: &control,
                deadline,
            };
            let host = Host {
                columns: &self.columns,
                files: grants,
                today: crate::today::today(),
                person: None,
            };
            let mut run = preview_step(request, host, &self.step, self.selection, kept, &|_| {});
            match run.report.terminal {
                Terminal::Succeeded => {}
                Terminal::Stopped | Terminal::Cancelled => return Ending::Stopped,
                Terminal::TimedOut => return Ending::Failed(Failure::Wait(WaitError::TimedOut)),
                Terminal::Rejected(failure) | Terminal::Failed(failure) => {
                    return Ending::Failed(failure);
                }
            }
            if !run.reached {
                return Ending::NotReached;
            }
            let mut outputs = run.report.outputs.drain(..);
            let table = outputs.find_map(|(id, value)| match value {
                Value::Table(table) if id == self.output => Some(table),
                _ => None,
            });
            let Some(table) = table else {
                return Ending::NotReached;
            };
            tables.push(Arc::new(table));
        }
        let stopped = || control.check().is_err();
        let mut unread = (0, Vec::new());
        let every = &tables[0];
        for (name, compare) in std::mem::take(&mut self.rules) {
            let Some(column) = every.columns().position(|column| column.name == name) else {
                continue;
            };
            let found: Result<ColumnSummary, _> = column_summary(every, column, compare, &stopped);
            let Ok(found) = found else { continue };
            unread.0 += found.unfit;
            unread.1.extend(found.unfit_rows);
        }
        unread.1.sort_unstable();
        unread.1.dedup();
        if stopped() {
            return Ending::Stopped;
        }
        Ending::Made(Made { tables, unread })
    }
}

impl Preview {
    pub(super) fn new(window: &Window, cx: &mut Context<Studio>) -> Self {
        Self {
            files: None,
            state: State::Waiting,
            shown: None,
            pile: Pile::Stay,
            piles: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            selection: 0,
            kept: Some(StepPreview::default()),
            visit: Rc::new(()),
            own: Rc::new(()),
            window: window.window_handle(),
            stop: StopSignal::default(),
        }
    }

    /// The rows for the pile that is open now.
    pub(super) fn rows(&self) -> Option<&RowsView> {
        let shown = self.shown.as_ref()?;
        let pile = match self.pile {
            Pile::Stay => &shown.stay,
            Pile::Go => &shown.go,
            Pile::Unread => &shown.unread,
        };
        Some(pile.as_ref().map_or(&shown.every, |(_, rows)| rows))
    }

    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let files = self.files.iter().filter(|files| !files.all_chosen());
        let files = files.flat_map(|files| files.controls().map(|(_, focus)| focus));
        let mut stops: Vec<_> = self.piles.iter().cloned().chain(files).collect();
        stops.extend(self.rows().map(|rows| rows.focus_handle(cx)));
        stops
    }
}

/// A Filter that every row passes, to see them before there is a rule.
fn every_row(column: &Column) -> TypedCondition {
    let rule = |operator| TypedRule {
        column: column.reference.clone(),
        compare: readings(column.kind)[0],
        operator,
        values: Vec::new(),
    };
    TypedCondition {
        rule_match: RuleMatch::Any,
        rows: MatchingRows::Keep,
        rules: vec![rule(RuleOperator::IsEmpty), rule(RuleOperator::IsNotEmpty)],
    }
}

impl Studio {
    pub(in crate::studio) fn preview_files(&mut self) -> Option<&mut Files> {
        let form = self.picker.as_mut()?.table_form.as_mut()?;
        form.preview.files.as_mut()
    }

    /// A file was chosen, or could not be opened.
    pub(in crate::studio) fn preview_file_settled(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.preview.selection += 1;
        }
        self.refresh_preview(cx);
    }

    /// Make the rows again, a moment after the last change.
    pub(super) fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let preview = &mut form.preview;
        let visit = Rc::new(());
        preview.visit = visit.clone();
        preview.stop.stop();
        let in_window = preview.window;
        let timer = cx.background_executor().timer(PAUSE);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = in_window.update(cx, |_, window, app| {
                this.update(app, |studio, cx| studio.make_preview(&visit, window, cx))
            });
        })
        .detach();
    }

    fn make_preview(&mut self, visit: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.table_form() else {
            return;
        };
        // While older work still has the tables, its end starts this again.
        if !Rc::ptr_eq(&form.preview.visit, visit) || form.preview.kept.is_none() {
            return;
        }
        let locale = form.offer.locale;
        let Some((wires, step, output)) = self.preview_wires(form, cx) else {
            return;
        };
        let Ok(OpenedWorkflow::Editable(staged)) = decode_for_run(&wires[0].bytes) else {
            return;
        };
        let Some(cut) = staged.editor().document().up_to(&step) else {
            return;
        };
        let draft = self.document.editable().expect("the form has a draft");
        let files = Files::of(draft, &cut, locale, cx);
        let asked = in_memory_run::referenced(cut.body());
        let mut variables = cut.variables().iter();
        let asks = variables.any(|variable| {
            variable.scope == Scope::Input
                && asked.contains(&variable.id)
                && !files.covers(&variable.id)
        });
        let columns = self.run_columns();
        let known = self.given_columns.chosen_files().clone();
        let (workflow, stop) = (cut.id().clone(), StopSignal::default());
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let rules = form.rules.iter().filter_map(|rule| {
            let chosen = rule.column.as_ref()?;
            let mut offered = form.columns.iter();
            let column = offered.find(|column| column.reference.same_column(chosen))?;
            Some((column.caption.clone(), rule.compare))
        });
        let rules = rules.collect();
        let preview = &mut form.preview;
        preview.stop = stop.clone();
        if preview
            .files
            .as_ref()
            .is_none_or(|old| !old.asks_like(&files))
        {
            let open: Vec<_> = files.known(&known).collect();
            preview.files = Some(files);
            if !open.is_empty() {
                // Chosen before in this session, so it only has to be opened.
                for row in open {
                    self.open_run_file(&row, window, cx);
                }
                return;
            }
        }
        if asks {
            preview.state = State::None(locale.label(ASKS).into());
            preview.shown = None;
            cx.notify();
            return;
        }
        let chosen = preview.files.as_mut().expect("just made");
        if !chosen.all_chosen() {
            preview.state = State::Files;
            preview.shown = None;
            cx.notify();
            return;
        }
        let mut inputs = HashMap::new();
        let mut grants = Vec::with_capacity(wires.len());
        for wire in &wires {
            let lent = chosen.lend(RunKey {
                workflow_id: workflow.clone(),
                revision: wire.revision,
                revision_hash: Sha256::digest(&wire.bytes).into(),
                generation: 1,
            });
            let Ok((granted, values)) = lent else {
                // The row says what is wrong with its file.
                preview.state = State::Files;
                cx.notify();
                return;
            };
            grants.push(granted);
            for value in values {
                let path = if value.folder {
                    Value::FolderPath(value.path)
                } else {
                    Value::FilePath(value.path)
                };
                inputs.insert(value.id, path);
            }
        }
        let job = Job {
            wires,
            grants,
            workflow,
            step,
            output,
            selection: preview.selection,
            inputs,
            columns,
            rules,
            stop,
        };
        let Some(mut kept) = preview.kept.take() else {
            return;
        };
        preview.state = State::Working;
        cx.notify();
        let work = cx.background_spawn(async move {
            let ending = job.run(&mut kept);
            (ending, kept)
        });
        let (visit, own) = (visit.clone(), preview.own.clone());
        cx.spawn_in(window, async move |this, cx| {
            let (ending, kept) = work.await;
            let _ = this.update_in(cx, |studio, window, cx| {
                studio.show_preview((&own, &visit), ending, kept, window, cx);
            });
        })
        .detach();
    }

    /// The workflow with the step in it, for each of the results to show.
    fn preview_wires(&self, form: &TableForm, cx: &App) -> Option<(Vec<StagedWire>, Id, Id)> {
        let locale = form.offer.locale;
        let every = every_row(form.columns.first()?);
        let mut conditions = vec![every];
        if let Ok(TypedTableConfig::Filter(now)) = form.config(locale, cx) {
            let other = match now.rows {
                MatchingRows::Keep => MatchingRows::Remove,
                MatchingRows::Remove => MatchingRows::Keep,
            };
            let gone = TypedCondition {
                rows: other,
                ..now.clone()
            };
            conditions.extend([now, gone]);
        }
        let draft = self.document.editable()?;
        // The name is not finished yet perhaps, and the rows do not need it.
        let (output, declare) = match &form.result.variable {
            Some(table) => (table.clone(), None),
            None => {
                let name = new_table_name(draft, locale);
                let revision = draft.document().revision();
                let table = draft.local_variable(revision, &name, Scalar::DataTable);
                (table.id.clone(), Some(table))
            }
        };
        let mut wires = Vec::with_capacity(3);
        let mut step = None;
        for condition in conditions {
            let config = TypedTableConfig::Filter(condition);
            let staged = self.stage_table_form(form, &output, declare.clone(), config);
            // Rules that are not finished have no rows of their own yet.
            let Ok((target, staged)) = staged else { break };
            step = Some(match target {
                TypedTableTarget::Insert { node_id, .. } => node_id,
                TypedTableTarget::Saved(target) => target.node_id,
            });
            let known = &self.tabular_metadata.as_ref()?.attachment;
            let wire = known.typed_table_wire(
                draft.workflow_draft(),
                &self.document_session,
                &form.visit,
                &form.lease,
                &staged,
            );
            wires.push(wire.ok()?);
        }
        if wires.len() == 2 {
            wires.pop();
        }
        Some((wires, step?, output))
    }

    fn show_preview(
        &mut self,
        (own, visit): (&Rc<()>, &Rc<()>),
        ending: Ending,
        kept: StepPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let locale = form.offer.locale;
        let preview = &mut form.preview;
        // Another form may be open by now. It has its own tables.
        if !Rc::ptr_eq(&preview.own, own) {
            return;
        }
        preview.kept = Some(kept);
        if !Rc::ptr_eq(&preview.visit, visit) {
            let newest = preview.visit.clone();
            self.make_preview(&newest, window, cx);
            return;
        }
        let none = |words: Msg| State::None(locale.label(words).into());
        (preview.state, preview.shown) = match ending {
            Ending::Stopped => return,
            Ending::NotReached => (none(NOT_REACHED), None),
            Ending::Failed(failure) => {
                let words = run_results::data_message(failure, locale);
                (
                    words.map_or_else(|| none(NO_ROWS), |words| State::None(words.into())),
                    None,
                )
            }
            Ending::Made(made) => {
                let mut view = |table: &Arc<DataTable>, rows: Option<Vec<usize>>| {
                    RowsView::new(table.clone(), rows, locale, window, cx)
                };
                let every = &made.tables[0];
                let mut pile = |at: usize| {
                    let table = made.tables.get(at)?;
                    Some((table.rows().len(), view(table, None)))
                };
                let (stay, go) = (pile(1), pile(2));
                let (cells, rows) = made.unread;
                let unread = (cells > 0).then(|| (cells, view(every, Some(rows))));
                if unread.is_none() && preview.pile == Pile::Unread {
                    preview.pile = Pile::Stay;
                }
                let shown = Shown {
                    source: every.rows().len(),
                    stay,
                    go,
                    unread,
                    every: view(every, None),
                };
                (State::Shown, Some(shown))
            }
        };
        cx.notify();
    }
}
