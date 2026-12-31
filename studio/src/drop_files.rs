//! A native file drop and the Home chooser share one cancellable authoring visit.
use super::*;
use futures_channel::oneshot;
use gpui::{AppContext, ExternalPaths};
use inspect::{Cancel, Outcome, Question, Source, Table, kinds};
use lensweft_editor::{InsertionSlot, workflow::typed_join::JoinCompare};
use lensweft_runtime::csv::DataTable;
use std::sync::Arc;
use table_form::matching::{self, Advice, Choice, Cloth};

#[path = "drop_files/author.rs"]
mod author;
#[path = "drop_files/inspect.rs"]
mod inspect;
#[path = "drop_files/view.rs"]
mod view;
pub(super) use view::Hint;

#[cfg(test)]
#[path = "drop_files/tests.rs"]
mod tests;

pub(super) const AFTER_THE_RUN: Msg = Msg::Source(
    "Drop the files again when the run has ended.",
    "Hãy thả lại các tệp khi lượt chạy kết thúc.",
);
const COMPARE: Msg = Msg::Source("Compare two files", "So sánh hai tệp");
const COUNT: Msg = Msg::Source(
    "Choose one or two files for a drop, or exactly two to compare.",
    "Thả một hoặc hai tệp, hoặc chọn đúng hai tệp để so sánh.",
);
const TYPE: Msg = Msg::Source(
    "Choose CSV or XLSX files only.",
    "Chỉ chọn tệp CSV hoặc XLSX.",
);
const CHANGED: Msg = Msg::Source(
    "A file changed or is no longer available. Choose the files again.",
    "Có tệp đã thay đổi hoặc không còn truy cập được. Hãy chọn lại các tệp.",
);
const UNREADABLE: Msg = Msg::Source(
    "Studio could not read a table from the selected file.",
    "Studio không đọc được bảng từ tệp đã chọn.",
);
const CANCELLED: Msg = Msg::Source("File inspection cancelled.", "Đã hủy xem tệp.");
const STALE: Msg = Msg::Source(
    "The workflow changed. Choose the files again.",
    "Quy trình đã thay đổi. Hãy chọn lại các tệp.",
);
const INSERT_FAILED: Msg = Msg::Source(
    "Studio could not add these steps at this position.",
    "Studio không thêm được các bước ở vị trí này.",
);

actions!(studio_drop_files, [CompareFiles]);

enum Destination {
    Home {
        focus: FocusHandle,
        pin: Option<DraftPin>,
    },
    Canvas {
        pin: DraftPin,
        gap: InsertionSlot,
    },
}

impl Destination {
    fn current(&self, studio: &Studio) -> bool {
        match self {
            Self::Home { focus, pin } => {
                studio.home_focus() == Some(focus)
                    && pin.as_ref().is_none_or(|pin| pin.same_steps(studio))
            }
            Self::Canvas { pin, gap } => {
                studio.home.is_none()
                    && pin.same_steps(studio)
                    && studio
                        .document
                        .editable()
                        .is_some_and(|draft| draft.document().id() == &gap.workflow)
            }
        }
    }
}

#[derive(Clone)]
enum Pick {
    Cancel,
    Separator(usize, lensweft_runtime::csv::Delimiter),
    Sheet(usize, String),
    Apply(Vec<Choice>),
    /// Ties more rows, or not.
    Rule,
    /// The value of this pair as text and not as a number, or back again.
    AsText([String; 2]),
    /// Shows the columns that are left out, or folds them.
    LeftOut,
    ReviewKey,
    UseSuggestion,
    KeyColumn(usize, String),
}

pub(super) struct Visit {
    token: Rc<()>,
    destination: Destination,
    return_to: Option<FocusHandle>,
    cancel: Arc<Cancel>,
    sources: Vec<Source>,
    tables: Vec<Table>,
    advice: Option<Advice>,
    question: Option<Question>,
    manual_left: Option<String>,
    /// What was read, for a key that the user chooses.
    data: Arc<Vec<DataTable>>,
    /// Which rows find each other by the suggested key, and with its rule.
    cloths: [Option<Cloth>; 2],
    ruled: bool,
    /// The key that the user chose, and what it finds. That is counted away
    /// from the window, so it can come later.
    manual: Option<(Choice, Option<Cloth>)>,
    as_text: Vec<[String; 2]>,
    shows_left_out: Option<bool>,
    page: view::Page,
}

impl Visit {
    /// The values to compare, each as the user left it.
    fn suggested_values(&self) -> Vec<Choice> {
        let values = self.advice.iter().flat_map(|advice| &advice.values);
        values
            .map(|(names, how)| match self.as_text.contains(names) {
                true => (names.clone(), inspect::EXACT),
                false => (names.clone(), *how),
            })
            .collect()
    }

    fn has_suggestion(&self) -> bool {
        self.advice
            .as_ref()
            .is_some_and(|advice| !advice.keys.is_empty() || advice.rule.is_some())
            || matches!(self.tables.as_slice(), [left, right] if inspect::guess([left, right]).is_some())
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.cancel.stop();
    }
}

impl Studio {
    fn intake_destination(&self, gap: Option<InsertionSlot>, cx: &App) -> Option<Destination> {
        if self.blocked(cx) || self.drop_visit.is_some() || self.editing_inline() {
            return None;
        }
        if let Some(focus) = self.home_focus() {
            return Some(Destination::Home {
                focus: focus.clone(),
                pin: DraftPin::current(self),
            });
        }
        if self.is_covered() {
            return None;
        }
        let draft = self.document.editable()?;
        let gap = gap.unwrap_or_else(|| draft.target_after_selection().slot);
        (gap.revision == draft.document().revision() && &gap.workflow == draft.document().id())
            .then(|| Destination::Canvas {
                pin: DraftPin::for_draft(&self.document_session, draft),
                gap,
            })
    }

    pub(super) fn choose_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(destination @ Destination::Home { .. }) = self.intake_destination(None, cx) else {
            return;
        };
        if self.drop_chooser.is_some() {
            return;
        }
        let receipt = Rc::new(());
        self.drop_chooser = Some(receipt.clone());
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(self.locale.label(COMPARE).into()),
        });
        cx.spawn_in(window, async move |studio, cx| {
            let answer = selection.await;
            studio
                .update_in(cx, |studio, window, cx| {
                    if !studio
                        .drop_chooser
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, &receipt))
                    {
                        return;
                    }
                    studio.drop_chooser = None;
                    if !destination.current(studio) || studio.blocked(cx) {
                        studio.intake_notice(STALE, cx);
                        return;
                    }
                    match answer {
                        Ok(Ok(Some(paths))) => {
                            studio.start_intake(paths, true, destination, window, cx)
                        }
                        Ok(Ok(None)) => {}
                        _ => studio.intake_notice(
                            Msg::Source(
                                "The file dialog could not open.",
                                "Không mở được hộp thoại chọn tệp.",
                            ),
                            cx,
                        ),
                    }
                })
                .ok();
        })
        .detach();
    }

    fn drop_paths(
        &mut self,
        paths: &ExternalPaths,
        gap: Option<InsertionSlot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_hint = None;
        if self.drop_chooser.is_some() {
            return;
        }
        if let Some(destination) = self.intake_destination(gap, cx) {
            self.start_intake(paths.paths().to_vec(), false, destination, window, cx);
        } else if { self.in_memory.as_ref() }.is_some_and(in_memory_run::Panel::is_running) {
            self.intake_notice(AFTER_THE_RUN, cx);
        }
    }

    fn start_intake(
        &mut self,
        paths: Vec<PathBuf>,
        pair: bool,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = kinds(&paths, pair).and_then(|kinds| {
            paths
                .into_iter()
                .zip(kinds)
                .map(|(path, kind)| Source::new(path, kind))
                .collect::<Result<Vec<_>, _>>()
        });
        let sources = match sources {
            Ok(sources) => sources,
            Err(words) => return self.intake_notice(words, cx),
        };
        let page = view::Page::reading(&sources, self.locale, cx);
        self.drop_visit = Some(Visit {
            token: Rc::new(()),
            destination,
            return_to: window.focused(cx),
            cancel: Arc::default(),
            sources,
            tables: vec![],
            advice: None,
            question: None,
            manual_left: None,
            data: Arc::default(),
            cloths: [None, None],
            ruled: false,
            manual: None,
            as_text: Vec::new(),
            shows_left_out: None,
            page,
        });
        self.inspect_intake(window, cx);
    }

    fn inspect_intake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(visit) = self.drop_visit.as_mut() else {
            return;
        };
        visit.page = view::Page::reading(&visit.sources, self.locale, cx);
        visit.page.focus(window, cx);
        let mut sources = visit.sources.clone();
        let cancel = visit.cancel.clone();
        let token = visit.token.clone();
        let locale = self.locale;
        let (early, first) = oneshot::channel();
        let task = cx.background_spawn(async move {
            let outcome = inspect::inspect(&mut sources, locale, &cancel, |line| {
                let _ = early.send(line.to_owned());
            });
            (sources, outcome)
        });
        cx.notify();
        cx.spawn_in(window, async move |studio, cx| {
            if let Ok(line) = first.await {
                let _ = studio.update_in(cx, |studio, window, cx| {
                    if studio.intake_is_current(&token, window, cx) {
                        let visit = studio.drop_visit.as_mut().unwrap();
                        visit.page =
                            view::Page::checking_values(&visit.sources, line, studio.locale, cx);
                        visit.page.focus(window, cx);
                        cx.notify();
                    }
                });
            }
            let (sources, outcome) = task.await;
            studio
                .update_in(cx, |studio, window, cx| {
                    if !studio.intake_is_current(&token, window, cx) {
                        return;
                    }
                    let visit = studio.drop_visit.as_mut().unwrap();
                    visit.sources = sources;
                    match outcome {
                        Ok(Outcome::Ask(question)) => {
                            visit.question = Some(question.clone());
                            visit.page = view::Page::question(
                                question,
                                &visit.sources,
                                studio.locale,
                                None,
                                cx,
                            );
                        }
                        Ok(Outcome::Ready(ready)) => {
                            visit.question = None;
                            visit.tables = ready.tables;
                            visit.advice = ready.advice;
                            visit.data = Arc::new(ready.data);
                            visit.cloths = ready.cloths;
                            if visit.tables.len() == 1 {
                                studio.apply_intake(vec![], window, cx);
                                return;
                            }
                            visit.page = view::Page::review(visit, studio.locale, cx);
                        }
                        Err(UNREADABLE) if visit.question.is_some() => {
                            visit.page = view::Page::question(
                                visit.question.clone().unwrap(),
                                &visit.sources,
                                studio.locale,
                                Some(UNREADABLE),
                                cx,
                            );
                        }
                        Err(words) => return studio.end_intake(words, window, cx),
                    }
                    visit.page.focus(window, cx);
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn intake_is_current(
        &mut self,
        token: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(visit) = self.drop_visit.as_ref() else {
            return false;
        };
        if !Rc::ptr_eq(&visit.token, token) {
            return false;
        }
        if !visit.destination.current(self) || self.blocked(cx) {
            self.end_intake(STALE, window, cx);
            return false;
        }
        true
    }

    fn intake_pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(visit) = self.drop_visit.as_ref() else {
            return;
        };
        let Some(pick) = visit.page.pick(index) else {
            return;
        };
        let token = visit.token.clone();
        if !self.intake_is_current(&token, window, cx) {
            return;
        }
        let visit = self.drop_visit.as_mut().unwrap();
        match pick {
            Pick::Cancel => self.end_intake(CANCELLED, window, cx),
            Pick::Separator(at, separator) => {
                visit.sources[at].separator = Some(separator);
                self.inspect_intake(window, cx);
            }
            Pick::Sheet(at, sheet) => {
                visit.sources[at].sheet = Some(sheet);
                self.inspect_intake(window, cx);
            }
            Pick::Apply(key) => self.apply_intake(key, window, cx),
            Pick::Rule | Pick::AsText(_) | Pick::LeftOut => {
                match &pick {
                    Pick::AsText(names) => {
                        match visit.as_text.iter().position(|text| text == names) {
                            Some(at) => _ = visit.as_text.remove(at),
                            None => visit.as_text.push(names.clone()),
                        }
                    }
                    Pick::LeftOut => visit.shows_left_out = Some(!visit.page.shows_left_out()),
                    _ => visit.ruled = !visit.ruled,
                }
                visit.page = view::Page::review(visit, self.locale, cx);
                visit.page.focus_same(&pick, window, cx);
                cx.notify();
            }
            Pick::ReviewKey => {
                visit.manual_left = None;
                visit.page = view::Page::key(visit, 0, self.locale, cx);
                visit.page.focus(window, cx);
                cx.notify();
            }
            Pick::UseSuggestion => {
                visit.manual_left = None;
                visit.manual = None;
                visit.page = view::Page::review(visit, self.locale, cx);
                visit.page.focus(window, cx);
                cx.notify();
            }
            Pick::KeyColumn(0, column) => {
                visit.manual_left = Some(column);
                visit.page = view::Page::key(visit, 1, self.locale, cx);
                visit.page.focus(window, cx);
                cx.notify();
            }
            Pick::KeyColumn(_, column) => {
                if let Some(left) = visit.manual_left.take() {
                    visit.manual = Some((([left, column], inspect::EXACT), None));
                    visit.page = view::Page::review(visit, self.locale, cx);
                    visit.page.focus(window, cx);
                    self.count_manual_key(window, cx);
                    cx.notify();
                }
            }
        }
    }

    /// What the chosen key finds is seen before anything is added.
    fn count_manual_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(visit) = self.drop_visit.as_ref() else {
            return;
        };
        let Some((key, None)) = visit.manual.clone() else {
            return;
        };
        let (data, cancel) = (visit.data.clone(), visit.cancel.clone());
        let token = visit.token.clone();
        let wanted = key.clone();
        let task = cx.background_spawn(async move {
            match data.as_slice() {
                [left, right] => matching::cloth([left, right], &[key], cancel.flag()),
                _ => None,
            }
        });
        cx.spawn_in(window, async move |studio, cx| {
            let found = task.await;
            studio
                .update_in(cx, |studio, window, cx| {
                    let locale = studio.locale;
                    let Some(visit) = studio.drop_visit.as_mut() else {
                        return;
                    };
                    // Another key, or other files, came in between.
                    let same = Rc::ptr_eq(&visit.token, &token) && visit.page.is_review();
                    match &mut visit.manual {
                        Some((key, cloth)) if same && *key == wanted => *cloth = found,
                        _ => return,
                    }
                    let held = visit.page.focused(window);
                    visit.page = view::Page::review(visit, locale, cx);
                    match held {
                        Some(pick) => visit.page.focus_same(&pick, window, cx),
                        None => visit.page.focus(window, cx),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn apply_intake(&mut self, key: Vec<Choice>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(visit) = self.drop_visit.as_mut() else {
            return;
        };
        visit.page = view::Page::reading(&visit.sources, self.locale, cx);
        visit.page.focus(window, cx);
        let sources = visit.sources.clone();
        let cancel = visit.cancel.clone();
        let token = visit.token.clone();
        let task = cx.background_spawn(async move { inspect::verify(&sources, &cancel) });
        cx.notify();
        cx.spawn_in(window, async move |studio, cx| {
            let checked = task.await;
            studio
                .update_in(cx, |studio, window, cx| {
                    if !studio.intake_is_current(&token, window, cx) {
                        return;
                    }
                    if let Err(words) = checked {
                        studio.end_intake(words, window, cx);
                        return;
                    }
                    let visit = studio.drop_visit.take().unwrap();
                    if let Err(words) = studio.publish_intake(&visit, &key, window, cx) {
                        if let Some(focus) = &visit.return_to {
                            window.focus(focus, cx);
                        }
                        studio.intake_notice(words, cx);
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn publish_intake(
        &mut self,
        visit: &Visit,
        key: &[Choice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Msg> {
        let values = visit.suggested_values();
        let values = values.as_slice();
        match &visit.destination {
            Destination::Canvas { gap, .. } => {
                let draft = self.document.editable_mut().ok_or(STALE)?;
                let ids = author::author(
                    draft,
                    gap.clone(),
                    &visit.sources,
                    &visit.tables,
                    key,
                    values,
                    self.locale,
                )?;
                self.intake_published(visit, &ids, window, cx);
            }
            Destination::Home { .. } => {
                let workflow = onboarding::Example::Blank
                    .draft()
                    .map_err(|_| INSERT_FAILED)?;
                let mut draft = Draft::from_template(workflow);
                let gap = draft.root().target(0).slot;
                let ids = author::author(
                    &mut draft,
                    gap,
                    &visit.sources,
                    &visit.tables,
                    key,
                    values,
                    self.locale,
                )?;
                if self.nothing_open {
                    self.replace_document(Document::Editable(Box::new(draft)), "", window, cx);
                    self.intake_published(visit, &ids, window, cx);
                    if !key.is_empty() {
                        self.compare_once(Self::intake_files(visit, &ids), window, cx);
                    }
                } else {
                    let choices = Self::intake_files(visit, &ids);
                    let (locale, compares) = (self.locale, !key.is_empty());
                    let options = gpui::WindowOptions {
                        titlebar: Some(gpui::TitlebarOptions {
                            title: Some("Lensweft Studio".into()),
                            appears_transparent: window_frame::OWN_FRAME,
                            ..Default::default()
                        }),
                        window_min_size: Some(size(px(640.), px(430.))),
                        ..Default::default()
                    };
                    let open = cx.open_window(options, move |window, cx| {
                        cx.new(|cx| {
                            let mut studio = Self::with_defaults(window, cx);
                            studio.load_local_history(window, cx);
                            studio.locale = locale;
                            studio.replace_document(
                                Document::Editable(Box::new(draft)),
                                "",
                                window,
                                cx,
                            );
                            studio.read_file_choices.extend(choices.clone());
                            studio.focus_selection(window, cx);
                            if compares {
                                studio.compare_once(choices, window, cx);
                            }
                            studio
                        })
                    });
                    cx.spawn(async move |studio, cx| {
                        if open.await.is_err() {
                            studio
                                .update(cx, |studio, cx| studio.intake_notice(INSERT_FAILED, cx))
                                .ok();
                        }
                    })
                    .detach();
                    if let Some(focus) = &visit.return_to {
                        window.focus(focus, cx);
                    }
                }
            }
        }
        Ok(())
    }

    fn intake_files(visit: &Visit, ids: &[Id]) -> Vec<(Id, lensweft_runtime::RememberedFile)> {
        ids.iter()
            .zip(&visit.sources)
            .filter_map(|(id, source)| Some((id.clone(), source.file.clone()?)))
            .collect()
    }

    fn intake_published(
        &mut self,
        visit: &Visit,
        ids: &[Id],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_file_choices
            .extend(Self::intake_files(visit, ids));
        self.focus_selection(window, cx);
    }

    fn intake_notice(&mut self, words: Msg, cx: &mut Context<Self>) {
        self.set_notice(words, true);
        cx.notify();
    }

    fn end_intake(&mut self, words: Msg, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(visit) = self.drop_visit.take() {
            if let Some(focus) = &visit.return_to {
                window.focus(focus, cx);
            }
            self.set_notice(words, !matches!(words, CANCELLED));
            cx.notify();
        }
    }
}
