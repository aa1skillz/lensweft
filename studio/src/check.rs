//! What stops a run and what is worth a look, before anything runs. The list
//! lies in the right panel and each entry leads to its step. Nothing is opened,
//! run or changed here, and it follows the workflow by itself.
use super::*;
use crate::catalog::Msg;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::workflow::column_identity::ColumnRef;
use lensweft_editor::{Date, Input, Scalar};
use lensweft_runtime::ReadError;
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;
use lensweft_runtime::runtime_v1::{self, Failure, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// A longer list helps nobody: the first ones are fixed first. The number at
/// the top still counts all of them.
const LIMIT: usize = 64;

pub(super) const TITLE: Msg = Msg::Source("Check", "Kiểm tra");

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// The text that a Replace looks for.
    NothingToFind,
    /// Its bytes.
    TooLong(usize),
    /// The step reads this input, and no run can ask for a value like it.
    CannotAsk(String),
    /// The run would not begin, for this reason.
    Refused(Failure),
    EmptyText,
    EmptyIf,
    EmptyLoop,
    EmptyTry,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Finding {
    /// None when it is about the workflow as a whole.
    step: Option<Id>,
    /// The input that has to change, by its key.
    field: Option<&'static str>,
    what: What,
}

impl Finding {
    /// The run cannot begin with it.
    fn stops(&self) -> bool {
        !matches!(
            self.what,
            What::EmptyText | What::EmptyIf | What::EmptyLoop | What::EmptyTry
        )
    }

    /// Studio itself holds a run back for these. Everything else the run finds
    /// out by itself and says in its results.
    fn holds(&self) -> bool {
        matches!(self.what, What::NothingToFind | What::TooLong(_))
    }

    fn title(&self, locale: Locale) -> String {
        let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
        match &self.what {
            What::NothingToFind => say("The text to find is empty", "Đoạn chữ cần tìm đang trống"),
            What::TooLong(_) => say("The text is too long", "Văn bản quá dài"),
            What::EmptyText => say("The text is empty", "Văn bản đang trống"),
            What::EmptyIf => say("This If has no steps", "If này chưa có bước nào"),
            What::EmptyLoop => say("This loop has no steps", "Vòng lặp này chưa có bước nào"),
            What::EmptyTry => say("This Try has no steps", "Try này chưa có bước nào"),
            What::CannotAsk(name) => match locale {
                Locale::En => format!("A run cannot ask for {name}"),
                Locale::Vi => format!("Lượt chạy chưa hỏi được {name}"),
            },
            What::Refused(failure) => refused_title(*failure, locale),
        }
    }

    fn reason(&self, locale: Locale) -> Option<String> {
        let say = |en, vi| Some(locale.label(Msg::Source(en, vi)).to_owned());
        match &self.what {
            What::NothingToFind => say(
                "Type what the step has to look for.",
                "Hãy nhập đoạn mà bước này cần tìm.",
            ),
            What::TooLong(bytes) => {
                let (now, most) = (locale.quantity(*bytes), locale.quantity(MAX_TEXT_BYTES));
                Some(match locale {
                    Locale::En => format!("It has {now} bytes. A step takes at most {most}."),
                    Locale::Vi => format!("Đang có {now} byte. Một bước nhận tối đa {most}."),
                })
            }
            What::EmptyText => say(
                "The step works on nothing. That can be right.",
                "Bước này không có gì để xử lý. Có thể đó là chủ ý.",
            ),
            What::EmptyIf => say("Both ways do nothing.", "Cả hai nhánh đều không làm gì."),
            What::EmptyTry => say("There is nothing to try.", "Chưa có gì để thử."),
            What::EmptyLoop => say(
                "It goes over the items and does nothing with them.",
                "Vòng lặp đi qua các phần tử mà không làm gì.",
            ),
            What::CannotAsk(_) => say(
                "It can ask for texts, yes or no, whole numbers, dates and files. Give the step a value from a step before it.",
                "Lượt chạy hỏi được văn bản, có hay không, số nguyên, ngày và tệp. Hãy lấy giá trị từ một bước đứng trước.",
            ),
            What::Refused(failure) => run_results::refused_advice(*failure, locale),
        }
    }
}

fn refused_title(failure: Failure, locale: Locale) -> String {
    let (en, vi) = match failure {
        Failure::UnsupportedAction => (
            "This version cannot run this step",
            "Phiên bản này chưa chạy được bước này",
        ),
        Failure::InvalidBinding | Failure::MissingValue => (
            "A value is missing or of another type",
            "Thiếu một giá trị, hoặc giá trị sai kiểu",
        ),
        Failure::EmptyPattern => ("The text to find is empty", "Đoạn chữ cần tìm đang trống"),
        Failure::UnsupportedOption(_) => (
            "A setting of this step cannot be used",
            "Một thiết lập của bước này không dùng được",
        ),
        Failure::UnknownColumn => (
            "The columns of its table are not known",
            "Chưa biết các cột trong bảng của bước này",
        ),
        Failure::MissingColumn => ("A column is not in the table", "Bảng không có cột cần dùng"),
        Failure::ColumnCollision => ("Two columns would have one name", "Sẽ có hai cột trùng tên"),
        Failure::WaitsTooLong => ("The waits are too long", "Thời gian chờ quá dài"),
        Failure::NoDate => (
            "The date of today is not known",
            "Không biết hôm nay là ngày nào",
        ),
        Failure::NoPerson => (
            "This version cannot ask while it runs",
            "Phiên bản này chưa hỏi được trong lúc chạy",
        ),
        Failure::Limit | Failure::OverLimit(_) => (
            "The workflow is larger than a run can take",
            "Quy trình lớn hơn mức một lượt chạy nhận được",
        ),
        _ => ("The run would not begin", "Lượt chạy sẽ không bắt đầu được"),
    };
    locale.label(Msg::Source(en, vi)).to_owned()
}

/// The exact texts of Trim, Replace and Clean file name that a run refuses, and of Set variable.
/// No other step is judged here: the run itself does that.
fn known(draft: &Draft, found: &mut Vec<Finding>) {
    let mut pending: Vec<_> = draft.document().body().iter().rev().collect();
    while let Some(node) = pending.pop() {
        let mut add = |field, what| {
            found.push(Finding {
                step: Some(node.id().clone()),
                field,
                what,
            })
        };
        match node {
            Node::Action {
                action: action @ Action::Catalog(catalog),
                ..
            } => {
                if (action.id(), action.version()) == (lensweft_editor::SET_VARIABLE_ID, 1) {
                    if let Some((_, field, text)) = file_form::saved_set_text_literal_check(
                        action,
                        draft.document().variables(),
                    ) && text.len() > MAX_TEXT_BYTES
                    {
                        add(Some(field.key), What::TooLong(text.len()));
                    }
                    continue;
                }
                let keys: &[&'static str] = match (action.id(), action.version()) {
                    ("text.trim" | "text.sanitize_filename", 1) => &["text"],
                    ("text.replace", 1) => &["text", "from", "to"],
                    _ => &[],
                };
                for &field in keys {
                    match catalog.bindings().inputs.get(field) {
                        Some(Input::Text(text)) if text.len() > MAX_TEXT_BYTES => {
                            add(Some(field), What::TooLong(text.len()))
                        }
                        Some(Input::Text(text)) if text.is_empty() && field == "from" => {
                            add(Some(field), What::NothingToFind)
                        }
                        Some(Input::Text(text)) if text.is_empty() && field == "text" => {
                            add(Some(field), What::EmptyText)
                        }
                        _ => {}
                    }
                }
            }
            Node::Action { .. } => {}
            _ => {
                if node.arms().all(|(_, nodes)| nodes.is_empty()) {
                    add(
                        None,
                        match node {
                            Node::ForEach { .. } => What::EmptyLoop,
                            Node::Try { .. } => What::EmptyTry,
                            _ => What::EmptyIf,
                        },
                    );
                }
                let arms: Vec<_> = node.arms().map(|(_, nodes)| nodes).collect();
                pending.extend(arms.into_iter().rev().flat_map(|nodes| nodes.iter().rev()));
            }
        }
    }
}

/// What the run says when it is asked whether it would begin.
enum Answer {
    Begins,
    /// The first reason for which it would not.
    Refused(Finding),
    /// It gave no answer in time, so nobody knows.
    None,
}

/// The run is asked itself, so the two never differ. It is stopped at its first
/// step, gets no file and nobody to ask, and leaves nothing behind.
fn answer(draft: &Draft, columns: &[(ColumnRef, String)], limit: Duration) -> Answer {
    if draft.document().body().is_empty() {
        return Answer::Begins;
    }
    let Some((report, unasked)) = ask_the_run(draft, columns, limit) else {
        return Answer::None;
    };
    let failure = match report.terminal {
        // Nobody chose a file yet. That is a question, not a problem.
        Terminal::Rejected(Failure::File(ReadError::Denied)) => return Answer::Begins,
        Terminal::Rejected(failure) => failure,
        // Its first step says that it looked at every step before.
        _ if !report.events.is_empty() => return Answer::Begins,
        _ => return Answer::None,
    };
    let node = report.rejected_node.as_ref().and_then(|id| draft.node(id));
    let (field, what) = match node {
        Some(node) => refused_at(node, failure, &unasked),
        None => (None, What::Refused(failure)),
    };
    Answer::Refused(Finding {
        step: report.rejected_node,
        field,
        what,
    })
}

/// What the run reported until its first step, and the values that no run can
/// ask for.
fn ask_the_run<'a>(
    draft: &'a Draft,
    columns: &[(ColumnRef, String)],
    limit: Duration,
) -> Option<(runtime_v1::RunReport, Vec<&'a lensweft_editor::Variable>)> {
    let document = draft.document();
    let wire = draft.portable_test_wire().ok()?;
    let references = in_memory_run::referenced(document.body());
    // Any value of the right type: what is typed later is checked then.
    let inputs = document.variables().iter().filter(|variable| {
        variable.scope == lensweft_editor::Scope::Input && references.contains(&variable.id)
    });
    let mut values = std::collections::HashMap::new();
    let mut unasked = Vec::new();
    for input in inputs {
        let value = match input.ty {
            Scalar::Text => Value::Text("a".into()),
            Scalar::Boolean => Value::Boolean(true),
            Scalar::Integer => Value::Integer(1),
            Scalar::Date => Value::Date(Date::new(2000, 1, 1)?),
            Scalar::FilePath => Value::FilePath("a".into()),
            Scalar::FolderPath => Value::FolderPath("a".into()),
            // The run refuses the step that reads it, so the step is known.
            _ => {
                unasked.push(input);
                continue;
            }
        };
        values.insert(input.id.clone(), value);
    }
    let stop = StopSignal::default();
    let control = stop.control();
    let report = runtime_v1::run_with_waits(
        runtime_v1::Request {
            workflow: &wire,
            workflow_id: document.id(),
            revision: document.revision(),
            revision_hash: Sha256::digest(&wire).into(),
            generation: 1,
            inputs: &values,
            control: &control,
            deadline: Deadline::after(limit).ok()?,
        },
        runtime_v1::Host {
            columns,
            today: crate::today::today(),
            ..Default::default()
        },
        &|_| stop.stop(),
    );
    Some((report, unasked))
}

/// The run names the step. What it means there can be said closer.
fn refused_at(
    node: &Node,
    failure: Failure,
    unasked: &[&lensweft_editor::Variable],
) -> (Option<&'static str>, What) {
    let reads = in_memory_run::referenced(std::slice::from_ref(node));
    let field = |value: &dyn Fn(&Input) -> bool| {
        let Node::Action { action, .. } = node else {
            return None;
        };
        let Action::Catalog(catalog) = action else {
            return None;
        };
        let inputs = &catalog.bindings().inputs;
        let (key, value) = inputs.iter().find(|(_, one)| value(one))?;
        let key = binding_entry(action)
            .and_then(|entry| entry.fields().find(|field| field.key == key))
            .map(|field| field.key);
        Some((key, value))
    };
    match failure {
        Failure::InvalidBinding | Failure::MissingValue => {
            if let Some(one) = unasked.iter().find(|one| reads.contains(&one.id)) {
                let from = |value: &Input| matches!(value, Input::Variable(id) if *id == one.id);
                let key = field(&from).and_then(|(key, _)| key);
                return (key, What::CannotAsk(one.name.clone()));
            }
        }
        Failure::Limit => {
            let long =
                |value: &Input| matches!(value, Input::Text(text) if text.len() > MAX_TEXT_BYTES);
            if let Some((key, Input::Text(text))) = field(&long) {
                return (key, What::TooLong(text.len()));
            }
        }
        Failure::UnsupportedOption(key) => {
            let action = match node {
                Node::Action { action, .. } => binding_entry(action),
                _ => None,
            };
            let mut fields = action.iter().flat_map(|entry| entry.fields());
            let key = fields.find(|field| field.key == key).map(|field| field.key);
            return (key, What::Refused(failure));
        }
        _ => {}
    }
    (None, What::Refused(failure))
}

/// Everything there is to say about the workflow.
#[derive(Debug, Default, PartialEq)]
struct Look {
    found: Vec<Finding>,
    /// The run refused a step, and looked at none after it.
    refused: bool,
    /// The run gave no answer.
    unknown: bool,
}

fn look(draft: &Draft, columns: &[(ColumnRef, String)], limit: Duration) -> Look {
    let mut found = Vec::new();
    known(draft, &mut found);
    let answer = answer(draft, columns, limit);
    let unknown = matches!(answer, Answer::None);
    let stopped_there = matches!(answer, Answer::Refused(_));
    if let Answer::Refused(refused) = answer {
        let told = |one: &Finding| one.stops() && one.step == refused.step;
        if !found.iter().any(told) {
            found.push(refused);
        }
    }
    // In the order of the steps, what stops a run first.
    let place = |one: &Finding| {
        let step = one.step.as_ref();
        step.and_then(|id| Studio::step_number(draft, id))
    };
    found.sort_by_key(|one| (!one.stops(), place(one)));
    Look {
        found,
        refused: stopped_there,
        unknown,
    }
}

pub(super) struct Check {
    pin: Option<DraftPin>,
    columns: usize,
    found: Vec<Finding>,
    refused: bool,
    unknown: bool,
    /// How long the run has for its answer.
    limit: Duration,
    /// Look again, when it gave none.
    again: FocusHandle,
    /// "Open the step" of each entry.
    open: Vec<FocusHandle>,
    close: FocusHandle,
    /// The entry whose button has a key down on it.
    pressed: Option<usize>,
    /// The panel was hidden, so closing the list hides it again.
    brought_panel: bool,
    scroll: ScrollHandle,
}

impl Check {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            pin: None,
            brought_panel: false,
            pressed: None,
            columns: 0,
            found: Vec::new(),
            refused: false,
            unknown: false,
            limit: Duration::from_secs(1),
            again: cx.focus_handle().tab_stop(true),
            open: Vec::new(),
            close: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    fn stops(&self) -> usize {
        self.found.iter().filter(|one| one.stops()).count()
    }
}

/// "2 to fix before it can run, 1 to look at"
fn summary(fix: usize, look: usize, locale: Locale) -> String {
    let (fixes, looks) = (locale.quantity(fix), locale.quantity(look));
    match (locale, fix, look) {
        (Locale::En, 0, 0) => "Nothing to fix".into(),
        (Locale::Vi, 0, 0) => "Không có gì cần sửa".into(),
        (Locale::En, 0, _) => format!("Nothing to fix, {looks} to look at"),
        (Locale::Vi, 0, _) => format!("Không có gì cần sửa, {looks} chỗ nên xem lại"),
        (Locale::En, _, 0) => format!("{fixes} to fix before it can run"),
        (Locale::Vi, _, 0) => format!("{fixes} chỗ cần sửa trước khi chạy"),
        (Locale::En, ..) => format!("{fixes} to fix before it can run, {looks} to look at"),
        (Locale::Vi, ..) => {
            format!("{fixes} chỗ cần sửa trước khi chạy, {looks} chỗ nên xem lại")
        }
    }
}

impl Studio {
    /// Look again when the workflow is not the one that was looked at.
    pub(super) fn refresh_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            self.check.pin = None;
            self.check.found.clear();
            (self.check.refused, self.check.unknown) = (false, false);
            return;
        };
        let same = self.check.pin.as_ref().is_some_and(|pin| pin.matches(self));
        if same && self.check.columns == self.known_column_count() {
            return;
        }
        let look = look(draft, &self.run_columns(), self.check.limit);
        self.check.pin = DraftPin::current(self);
        self.check.columns = self.known_column_count();
        (self.check.refused, self.check.unknown) = (look.refused, look.unknown);
        self.check.found = look.found;
        let len = self.check.found.len().min(LIMIT);
        let open = &mut self.check.open;
        // An entry that goes away hands the keyboard to the first one.
        let gone = open.iter().skip(len).any(|open| open.is_focused(w))
            || (!self.check.unknown && self.check.again.is_focused(w));
        open.resize_with(len, || cx.focus_handle().tab_stop(true));
        if gone && self.check_open() {
            w.focus(&self.check_focus().clone(), cx);
        }
    }

    /// The number on the button. It lies over the corner, so the bar keeps its
    /// width when it comes and goes.
    pub(super) fn check_badge(&self, theme: Theme) -> Option<Stateful<Div>> {
        let count = self.check.stops();
        self.check_words().map(|words| {
            div()
                .id("check-count")
                .debug_selector(|| "check-count".into())
                .role(Role::Label)
                .aria_label(words)
                .absolute()
                .top(px(-2.))
                .right(px(-4.))
                .flex()
                .items_center()
                .justify_center()
                .h(px(16.))
                .min_w(px(16.))
                .px(px(3.))
                .rounded_full()
                .bg(rgb(theme.danger))
                .text_color(rgb(theme.panel))
                .text_size(px(10.))
                .line_height(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.locale.quantity(count))
        })
    }

    /// The number in words, for the name of the button.
    pub(super) fn check_words(&self) -> Option<String> {
        let count = self.check.stops();
        (count > 0).then(|| summary(count, 0, self.locale))
    }

    /// What the card of this step says, and a folded one for the steps in it.
    /// What is only worth a look is on the cards while the list is open.
    pub(super) fn check_mark(&self, node: &Node, folded: bool) -> Option<flowchart_card::RunMark> {
        if self.check.found.is_empty() {
            return None;
        }
        let open = self.check_open();
        let mut steps = vec![node.id()];
        let mut inside = vec![node];
        while let (true, Some(node)) = (folded, inside.pop()) {
            for (_, nodes) in node.arms() {
                steps.extend(nodes.iter().map(Node::id));
                inside.extend(nodes);
            }
        }
        let of_step = |one: &&Finding| one.step.as_ref().is_some_and(|id| steps.contains(&id));
        let mut own = self.check.found.iter().filter(of_step);
        let stops = own.clone().any(Finding::stops);
        if !stops && !(open && own.next().is_some()) {
            return None;
        }
        let theme = self.theme();
        let (words, tone) = if stops {
            (
                Msg::Source("To fix before it can run", "Cần sửa trước khi chạy"),
                theme.danger,
            )
        } else {
            (Msg::Source("Worth a look", "Nên xem lại"), theme.warning)
        };
        Some(flowchart_card::RunMark {
            kind: "check",
            label: self.locale.label(words),
            glyph: (Icon::Warning, tone),
            ended: stops,
        })
    }

    /// Run goes here first when it cannot begin. True when it did.
    pub(super) fn check_holds_run(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        self.refresh_check(w, c);
        let holds = self.check.found.iter().any(Finding::holds);
        if holds {
            self.open_check(w, c);
        }
        holds
    }

    pub(super) fn open_check(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.document.editable().is_none() || self.blocked(c) {
            return;
        }
        self.leave_results(w, c);
        self.refresh_check(w, c);
        if !self.show_panel(Panel::Properties, w) {
            self.toggle_panel(Panel::Properties, w, c);
            self.check.brought_panel = true;
        } else if !self.check_open() {
            self.check.brought_panel = false;
        }
        self.choose_check_tab();
        self.check.scroll.set_offset(Point::default());
        w.focus(&self.check_focus().clone(), c);
        c.notify();
    }

    pub(super) fn check_focus(&self) -> &FocusHandle {
        // An entry about the whole workflow has no button.
        let first = self.check.found.iter().position(|one| one.step.is_some());
        let first = first.and_then(|at| self.check.open.get(at));
        first.unwrap_or(match self.check.unknown {
            true => &self.check.again,
            false => &self.check.close,
        })
    }

    fn check_again(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.check.pin = None;
        self.refresh_check(w, c);
        c.notify();
    }

    /// The panel went away with the list in it, so the list is closed too.
    pub(super) fn check_lost_its_panel(&mut self, w: &Window) -> bool {
        let lost = self.check_open() && !self.show_panel(Panel::Properties, w);
        self.check.brought_panel &= !lost;
        lost
    }

    /// Put the panel back as it was. False when the list was not open.
    pub(super) fn close_check(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        let open = self.check_open();
        if open {
            self.show_properties_tab();
            let brought = std::mem::take(&mut self.check.brought_panel);
            if brought && self.show_panel(Panel::Properties, w) {
                self.toggle_panel(Panel::Properties, w, c);
            }
            let back = if self.test_trigger.is_rendered(w) {
                &self.test_trigger
            } else {
                &self.focus
            };
            w.focus(&back.clone(), c);
            c.notify();
        }
        open
    }

    /// Show the step of an entry on the canvas and keep the list.
    fn point_at_finding(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        let step = self.check.found.get(at).and_then(|one| one.step.clone());
        let (Some(step), true) = (step, self.check_open() && !self.blocked(c)) else {
            return;
        };
        if let Some(draft) = self.document.editable_mut() {
            draft.additional_steps.clear();
            draft.selected = Some(step);
        }
        // The list belongs to this choice now.
        self.choose_check_tab();
        self.show_chosen_step(w, c);
        w.focus(&self.check.open[at].clone(), c);
        c.notify();
    }

    /// The step with its Properties, at the input that has to change.
    fn open_finding(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        self.point_at_finding(at, w, c);
        let Some(finding) = self.check.found.get(at).filter(|one| one.step.is_some()) else {
            return;
        };
        let key = finding.field;
        self.show_properties_tab();
        w.focus(&self.focus, c);
        let pin = DraftPin::current(self);
        // The input has to be drawn before it can take the keyboard.
        c.on_next_frame(w, move |_, w, c| {
            c.on_next_frame(w, move |s, w, c| {
                if !pin.is_some_and(|pin| pin.matches(s)) || !s.focus.is_focused(w) {
                    return;
                }
                let field = s.finding_input(key).filter(|field| field.is_rendered(w));
                if let Some(field) = field.cloned() {
                    w.focus(&field, c);
                }
                c.notify();
            });
            c.notify();
        });
        c.notify();
    }

    /// The input of the chosen step. None keeps the keyboard on the canvas, at
    /// the step: an If or a loop without steps needs a step, not a value.
    fn finding_input(&self, key: Option<&str>) -> Option<&FocusHandle> {
        let node = self.document.editable()?.selected_node()?;
        let Node::Action { action, .. } = node else {
            return None;
        };
        if (action.id(), action.version()) == (lensweft_editor::SET_VARIABLE_ID, 1) {
            // Its first row is the variable, its second the value.
            return self.file_focus.get(1);
        }
        let mut fields = binding_entry(action)?.fields();
        let place = key.and_then(|key| fields.position(|field| field.key == key));
        self.file_focus.get(place.unwrap_or(0))
    }

    pub(super) fn check_panel(&self, draft: &Draft, theme: Theme, c: &Context<Self>) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let check = &self.check;
        let fix = check.stops();
        let words = match (check.unknown, check.found.len()) {
            (true, 0) => say("Not looked at to the end", "Chưa xem được đến cuối").into(),
            (_, found) => summary(fix, found - fix, locale),
        };
        let close = parts
            .button(
                "check-close",
                Button::Icon,
                say("Close Check", "Đóng Kiểm tra"),
                Some(Icon::Close),
            )
            .debug_selector(|| "check-close".into())
            .flex_none()
            .track_focus(&check.close);
        let close = in_memory_run::pressed(close, c, |s, w, c| {
            s.close_check(w, c);
        });
        let heading = |words: &'static str| {
            div()
                .id(words)
                .role(Role::Heading)
                .aria_level(3)
                .aria_label(words)
                .pt_2()
                .text_size(px(metrics::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let note = |words: String| {
            div()
                .id(SharedString::from(words.clone()))
                .role(Role::Label)
                .aria_label(words.clone())
                .pt_1()
                .whitespace_normal()
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let mut list = div()
            .id("check-list")
            .debug_selector(|| "check-list".into())
            .role(Role::List)
            .aria_label(words.clone())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&check.scroll)
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3();
        if fix > 0 {
            list = list.child(heading(say("Fix first", "Sửa trước")));
        }
        for (at, finding) in check.found.iter().take(LIMIT).enumerate() {
            if at == fix {
                list = list.child(heading(say("Look at", "Nên xem lại")));
            }
            list = list.child(self.finding_card(at, finding, draft, theme, c));
        }
        if check.unknown {
            let words = say(
                "Studio could not look at every step just now, so there can be more to fix.",
                "Lúc này Studio chưa xem được hết các bước, nên có thể còn chỗ cần sửa.",
            );
            let again = parts
                .button(
                    "check-again",
                    Button::Secondary,
                    say("Look again", "Xem lại"),
                    None,
                )
                .debug_selector(|| "check-again".into())
                .flex_none()
                .self_start()
                .track_focus(&check.again)
                .on_click(c.listener(|s, _, w, c| s.check_again(w, c)));
            list = list.child(note(words.into())).child(again);
        }
        if check.refused {
            // The run stops looking at the first step it refuses.
            let words = say(
                "More can show up when this one is fixed.",
                "Sửa xong chỗ này, có thể còn chỗ khác hiện ra.",
            );
            list = list.child(note(words.into()));
        }
        let more = check.found.len().saturating_sub(LIMIT);
        if more > 0 {
            let more = locale.quantity(more);
            list = list.child(note(match locale {
                Locale::En => format!("{more} more show up here as these are fixed."),
                Locale::Vi => format!("Còn {more} chỗ nữa, sẽ hiện ra khi sửa bớt."),
            }));
        }
        if check.found.is_empty() && !check.unknown {
            let words = if draft.document().body().is_empty() {
                say(
                    "There are no steps yet. Add one, and what needs a look shows up here.",
                    "Chưa có bước nào. Khi thêm bước, những chỗ cần xem sẽ hiện ở đây.",
                )
            } else {
                say(
                    "The steps fit together. Files and answers are looked at when it runs.",
                    "Các bước khớp với nhau. Tệp và câu trả lời sẽ được xem khi chạy.",
                )
            };
            list = list.child(note(words.into()));
        }
        div()
            // Delete and the other keys of a step never act from this list.
            .key_context("VariablesTab")
            .debug_selector(|| "check-panel".into())
            .flex()
            .flex_col()
            .size_full()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap_2()
                    .pl_3()
                    .pr(px(6.))
                    .pt_2()
                    .pb_1()
                    .child(
                        div()
                            .id("check-summary")
                            .role(Role::Status)
                            .aria_label(words.clone())
                            .flex_1()
                            .min_w_0()
                            .pt(px(4.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(locale.label(TITLE)),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "check-summary".into())
                                    .whitespace_normal()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(words),
                            ),
                    )
                    .child(close),
            )
            .child(list)
    }

    fn finding_card(
        &self,
        at: usize,
        finding: &Finding,
        draft: &Draft,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let title = finding.title(locale);
        let reason = finding.reason(locale);
        let node = finding.step.as_ref().and_then(|id| draft.node(id));
        let place = finding.step.as_ref().zip(node).map(|(id, node)| {
            let number = Self::step_number(draft, id).unwrap_or_default();
            let name = draft.localized_title(node, locale);
            match locale {
                Locale::En => format!("Step {number} · {name}"),
                Locale::Vi => format!("Bước {number} · {name}"),
            }
        });
        let tone = if finding.stops() {
            theme.danger
        } else {
            theme.warning
        };
        let chosen = finding.step.is_some() && draft.selected == finding.step;
        let words = [place.clone(), Some(title.clone()), reason.clone()];
        let words: Vec<_> = words.into_iter().flatten().collect();
        let open = locale.label(Msg::Source("Open the step", "Mở bước"));
        let button = finding.step.is_some().then(|| {
            let button = parts
                .button(("check-open", at), Button::Secondary, open, None)
                .debug_selector(move || format!("check-open-{at}"))
                .aria_label(format!("{open} · {}", words.join(". ")))
                .flex_none()
                .self_start()
                .track_focus(&self.check.open[at]);
            // It moves the keyboard into a field, so it acts when the key goes
            // up. A key held down would type or change something there.
            let plain = |key: &gpui::Keystroke| {
                key.modifiers == gpui::Modifiers::default()
                    && matches!(&*key.key, "enter" | "space")
            };
            button
                .capture_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                    if !e.is_held {
                        s.check.pressed = plain(&e.keystroke).then_some(at);
                    }
                    if plain(&e.keystroke) {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }))
                .on_key_up(c.listener(move |s, e: &gpui::KeyUpEvent, w, c| {
                    if plain(&e.keystroke) && s.check.pressed.take() == Some(at) {
                        s.open_finding(at, w, c);
                    }
                }))
                .on_click(c.listener(move |s, _, w, c| {
                    c.stop_propagation();
                    s.open_finding(at, w, c)
                }))
        });
        div()
            .id(("check-finding", at))
            .debug_selector(move || format!("check-finding-{at}"))
            .role(Role::ListItem)
            .aria_label(words.join(". "))
            .flex()
            .flex_none()
            .gap_2()
            .p(px(10.))
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(if chosen { theme.ink } else { theme.border }))
            .child(
                div()
                    .flex_none()
                    .pt(px(1.))
                    .child(Icon::Warning.glyph(tone)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .children(place.map(|place| {
                        div()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(place)
                    }))
                    .child(
                        div()
                            .whitespace_normal()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(reason.map(|reason| {
                        div()
                            .whitespace_normal()
                            .text_color(rgb(theme.muted))
                            .child(reason)
                    }))
                    .children(button.map(|button| div().flex().pt_1().child(button))),
            )
            .when(finding.step.is_some(), |card| {
                card.on_click(c.listener(move |s, _, w, c| s.point_at_finding(at, w, c)))
            })
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "check_test.rs"]
mod tests;
