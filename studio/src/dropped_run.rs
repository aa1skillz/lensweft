//! The run of a comparison that asks nothing. "Compare" was pressed for two
//! files that were given a moment before, or a rule was chosen in the head of
//! their Results.
use super::{in_memory_run::Reach, *};
use lensweft_editor::{Action, Input, workflow::typed_join::saved_compare};
use lensweft_runtime::RememberedFile;
use std::time::Duration;

/// The file of each step that reads one.
pub(super) type GivenFiles = HashMap<Id, GivenFile>;

#[derive(Clone)]
pub(super) enum GivenFile {
    Known(RememberedFile),
    /// One that could not be remembered, so nobody can say that it is the same.
    Path(String),
}

impl GivenFile {
    pub(super) fn path(&self) -> &str {
        match self {
            Self::Known(file) => file.scope(),
            Self::Path(path) => path,
        }
    }
}

impl From<RememberedFile> for GivenFile {
    fn from(file: RememberedFile) -> Self {
        Self::Known(file)
    }
}

/// The permission for one start without questions. It holds what it was given
/// for: the workflow as it was, the files, and one attempt. It is looked at
/// again when the run starts and is used up by it. An edit, a file that is
/// changed, Stop, another run and closing the run all end it.
pub(super) struct Unasked {
    pin: DraftPin,
    files: GivenFiles,
    /// The Run of the setup that opened for it. A setup that came another way
    /// asks as always.
    setup: Option<FocusHandle>,
    /// A disk takes its time, so the setup shows what it waits for.
    slow: bool,
}

/// Longer than a disk of this computer needs to open two files.
const SOON: Duration = Duration::from_millis(500);

impl Studio {
    /// Two reads and the comparison of what they give, and nothing else.
    pub(super) fn only_compares_files(&self) -> bool {
        let body = { self.document.editable() }.map_or(&[][..], |draft| draft.document().body());
        let [first, second, last] = body else {
            return false;
        };
        let action = |node: &Node| match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => Some(action.clone()),
            _ => None,
        };
        let reads = [first, second].map(|node| {
            let action = action(node)?;
            let bindings = action.bindings();
            // Nothing but the file has to be given to it.
            let asked = |(name, input): (&String, &Input)| {
                name != "path" && matches!(input, Input::Variable(_))
            };
            let reads = matches!(
                Action::Catalog(action.clone()).id(),
                "csv.read" | "excel.read_file"
            );
            (reads && !bindings.inputs.iter().any(asked))
                .then(|| bindings.outputs.get("table").cloned())?
        });
        let ([Some(left), Some(right)], Some(compare)) = (reads, action(last)) else {
            return false;
        };
        let inputs = &compare.bindings().inputs;
        let takes = |side: &str, table: &Id| matches!(inputs.get(side), Some(Input::Variable(id)) if id == table);
        saved_compare(&compare).is_some() && takes("left", &left) && takes("right", &right)
    }

    /// Lets the workflow as it is now run once with these files. It starts on
    /// the next frame. A file that cannot be opened again is asked for.
    pub(super) fn allow_one_run(
        &mut self,
        files: impl IntoIterator<Item = (Id, impl Into<GivenFile>)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.unasked = DraftPin::current(self).map(|pin| Unasked {
            pin,
            files: { files.into_iter() }
                .map(|(step, file)| (step, file.into()))
                .collect(),
            setup: None,
            slow: false,
        });
        if self.unasked.is_some() {
            c.on_next_frame(w, Self::settle_one_run);
        }
    }

    /// The same, only where two files are compared and nothing else is done.
    pub(super) fn compare_once(
        &mut self,
        files: impl IntoIterator<Item = (Id, impl Into<GivenFile>)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.unasked = None;
        if self.only_compares_files() {
            self.allow_one_run(files, w, c);
        }
    }

    /// Goes on with it when a file is open, and when the window comes to the
    /// front: one that was opened just now is not there yet, and nothing runs
    /// behind another one.
    pub(super) fn settle_one_run(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !w.is_window_active() || self.settle_pressed_run(w, c) {
            return;
        }
        let Some(mut allowed) = self.unasked.take().filter(|one| one.pin.same_steps(self)) else {
            return;
        };
        if allowed.setup.is_none() {
            if self.in_memory.is_some() {
                return;
            }
            self.run_with(Reach::All, None, Some(&allowed.files), w, c);
            allowed.setup = self.in_memory.as_ref().map(|panel| panel.launch().clone());
            let setup = allowed.setup.clone();
            let soon = c.background_executor().timer(SOON);
            c.spawn(async move |studio, cx| {
                soon.await;
                let _ = studio.update(cx, |studio, cx| {
                    let waits = studio.unasked.as_mut().filter(|one| one.setup == setup);
                    if let Some(one) = waits {
                        one.slow = true;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let Some(panel) = { self.in_memory.as_ref() }
            .filter(|panel| allowed.setup.as_ref() == Some(panel.launch()))
        else {
            return;
        };
        if panel.opens_files() {
            self.unasked = Some(allowed);
        } else if panel.can_start() {
            self.start_in_memory(w, c);
        }
    }

    /// The setup that is open now asks nothing, so it is not shown.
    pub(super) fn asks_nothing(&self, panel: &in_memory_run::Panel) -> bool {
        { self.unasked_for(panel) }.is_some_and(|one| !one.slow)
    }

    pub(super) fn starts_by_itself(&self, panel: &in_memory_run::Panel) -> bool {
        panel.is_pressed() || self.unasked_for(panel).is_some()
    }

    fn unasked_for(&self, panel: &in_memory_run::Panel) -> Option<&Unasked> {
        { self.unasked.as_ref() }.filter(|one| one.setup.as_ref() == Some(panel.launch()))
    }
}
