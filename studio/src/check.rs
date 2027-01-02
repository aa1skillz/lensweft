//! What stops a run and what is worth a look, before anything runs. The list
//! lies in the right panel and each entry leads to its step. Nothing is opened,
//! run or changed here, and it follows the workflow by itself.
use super::*;
use crate::catalog::Msg;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::workflow::{WorkflowError, column_identity::ColumnRef};
use lensweft_editor::{Input, Scalar, WorkflowDocument};
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;
use lensweft_runtime::runtime_v1::{self, Failure};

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
    Python(PythonSetup),
    MissingCompareColumn {
        file: String,
        column: String,
    },
    /// A run takes the workflow as it would be saved, and it cannot be saved.
    Unsavable(Unsavable),
    EmptyText,
    EmptyIf,
    EmptyLoop,
    EmptyTry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PythonSetup {
    WindowsOnly,
    Interpreter,
    Consent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unsavable {
    TooDeep,
    TooLarge,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Finding {
    /// None when it is about the workflow as a whole.
    step: Option<Id>,
    /// The input that has to change, by its key.
    field: Option<&'static str>,
    what: What,
    /// It is about a step inside the subflow that `step` calls.
    inside: bool,
}

impl Finding {
    fn unavailable(&self) -> bool {
        matches!(self.what, What::Refused(Failure::UnsupportedAction))
    }

    /// The run cannot begin with it.
    fn stops(&self) -> bool {
        !matches!(
            self.what,
            What::EmptyText
                | What::EmptyIf
                | What::EmptyLoop
                | What::EmptyTry
                | What::MissingCompareColumn { .. }
                | What::Python(PythonSetup::Consent)
        )
    }

    /// Studio itself holds a run back for these. Everything else the run finds
    /// out by itself and says in its results.
    fn holds(&self) -> bool {
        matches!(self.what, What::NothingToFind | What::TooLong(_))
    }

    fn title(&self, locale: Locale) -> String {
        let title = self.own_title(locale);
        match locale {
            _ if !self.inside => title,
            Locale::En => format!("Inside the subflow: {title}"),
            Locale::Vi => format!("Bên trong quy trình con: {title}"),
        }
    }

    fn own_title(&self, locale: Locale) -> String {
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
            What::Python(setup) => match setup {
                PythonSetup::WindowsOnly => locale.label(python_choice::WINDOWS_ONLY).to_owned(),
                PythonSetup::Interpreter => say(
                    "Choose a Python interpreter",
                    "Chọn trình thông dịch Python",
                ),
                PythonSetup::Consent => say(
                    "Python needs your agreement for each run",
                    "Python cần bạn đồng ý cho từng lượt chạy",
                ),
            },
            What::MissingCompareColumn { file, column } => {
                let file = run_results::excerpt(file, false);
                let column = run_results::excerpt(column, false);
                match locale {
                    Locale::En => format!("“{file}” had no column named “{column}” when checked."),
                    Locale::Vi => format!("Khi kiểm tra, tệp “{file}” không có cột “{column}”."),
                }
            }
            What::Unsavable(Unsavable::TooDeep) => say(
                "Too many steps lie inside each other",
                "Quá nhiều bước lồng vào nhau",
            ),
            What::Unsavable(Unsavable::TooLarge) => {
                say("The workflow is too large", "Quy trình quá lớn")
            }
            What::Unsavable(Unsavable::Other) => say(
                "The workflow cannot be saved as it is",
                "Chưa lưu được quy trình như hiện tại",
            ),
        }
    }

    fn reason(&self, locale: Locale) -> Option<String> {
        let say = |en, vi| Some(locale.label(Msg::Source(en, vi)).to_owned());
        match &self.what {
            What::Python(PythonSetup::Interpreter) => {
                Some(locale.label(python_choice::CHOOSE_BASE).to_owned())
            }
            What::Python(_) => None,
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
            What::Refused(Failure::UnsupportedAction) => say(
                "Remove this step to run the rest of the workflow.",
                "Bỏ bước này để chạy phần còn lại của quy trình.",
            ),
            What::Refused(failure) => run_results::refused_advice(*failure, locale),
            What::MissingCompareColumn { .. } => say(
                "In Run setup, you can choose a file that has this column.",
                "Trong Thiết lập lượt chạy, bạn có thể chọn tệp có cột này.",
            ),
            What::Unsavable(Unsavable::TooDeep) => say(
                "It can be neither run nor saved like this. Move steps out of the innermost If, loop or Try.",
                "Quy trình như vậy không chạy và cũng không lưu được. Hãy đưa bớt bước ra khỏi If, vòng lặp hoặc Try nằm trong cùng.",
            ),
            What::Unsavable(Unsavable::TooLarge) => say(
                "It can be neither run nor saved like this. Take out steps or long texts.",
                "Quy trình như vậy không chạy và cũng không lưu được. Hãy bỏ bớt bước hoặc các đoạn chữ dài.",
            ),
            What::Unsavable(Unsavable::Other) => say(
                "It can be neither run nor saved like this. Undo the last change.",
                "Quy trình như vậy không chạy và cũng không lưu được. Hãy hoàn tác lần sửa gần nhất.",
            ),
        }
    }
}

fn refused_title(failure: Failure, locale: Locale) -> String {
    let (en, vi) = match failure {
        Failure::UnsupportedAction => {
            return locale
                .label(library::RunSupport::EditOnly.sentence())
                .to_owned();
        }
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
        Failure::NotRepeatable => (
            "A Try cannot do this step twice",
            "Khối Try không được làm lại bước này",
        ),
        Failure::Wait(_) => (
            "Not every step could be looked at",
            "Chưa xem được hết các bước",
        ),
        Failure::Limit | Failure::OverLimit(_) => (
            "The workflow is larger than a run can take",
            "Quy trình lớn hơn mức một lượt chạy nhận được",
        ),
        _ => ("The run would not begin", "Lượt chạy sẽ không bắt đầu được"),
    };
    locale.label(Msg::Source(en, vi)).to_owned()
}

/// Check saved text literals and empty branches. The run judges the other steps.
fn known(draft: &Draft, found: &mut Vec<Finding>) {
    let mut pending: Vec<_> = draft.document().body().iter().rev().collect();
    while let Some(node) = pending.pop() {
        let mut add = |field, what| {
            found.push(Finding {
                step: Some(node.id().clone()),
                field,
                what,
                inside: false,
            })
        };
        let empty = match node {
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
                continue;
            }
            Node::Action { .. } | Node::Call { .. } | Node::Control { .. } => continue,
            Node::If { .. } | Node::IfV2 { .. } => What::EmptyIf,
            Node::ForEach { .. } => What::EmptyLoop,
            Node::Try { .. } => What::EmptyTry,
        };
        if node.arms().all(|(_, nodes)| nodes.is_empty()) {
            add(None, empty);
        }
        pending.extend(node.arms().rev().flat_map(|(_, nodes)| nodes.iter().rev()));
    }
}

/// The values that no run can ask for, at each step that reads one. The runner
/// takes the answers as given, so it does not name these.
fn not_asked(draft: &Draft, found: &mut Vec<Finding>) {
    let inputs = draft.document().variables().iter();
    let unasked: Vec<_> = inputs
        .filter(|one| one.scope == lensweft_editor::Scope::Input && !can_ask(one.ty))
        .collect();
    let mut pending: Vec<_> = draft.document().body().iter().collect();
    while let Some(node) = pending.pop().filter(|_| !unasked.is_empty()) {
        for id in in_memory_run::reads(node) {
            let Some(one) = unasked.iter().find(|one| one.id == id) else {
                continue;
            };
            let finding = Finding {
                step: Some(node.id().clone()),
                field: field_that_reads(node, &id),
                what: What::CannotAsk(one.name.clone()),
                inside: false,
            };
            if !found.contains(&finding) {
                found.push(finding);
            }
        }
        pending.extend(node.arms().flat_map(|(_, nodes)| nodes));
    }
}

fn can_ask(ty: Scalar) -> bool {
    matches!(
        ty,
        Scalar::Text
            | Scalar::Boolean
            | Scalar::Integer
            | Scalar::Date
            | Scalar::FilePath
            | Scalar::FolderPath
    )
}

/// The first input of the step that is like this, as the form names it.
fn field_with(
    node: &Node,
    fits: impl Fn(&Input) -> bool,
) -> Option<(Option<&'static str>, &Input)> {
    let Node::Action { action, .. } = node else {
        return None;
    };
    let Action::Catalog(catalog) = action else {
        return None;
    };
    let mut inputs = catalog.bindings().inputs.iter();
    let (key, value) = inputs.find(|(_, value)| fits(value))?;
    let mut fields = binding_entry(action).into_iter().flat_map(|e| e.fields());
    let field = fields.find(|field| field.key == key);
    Some((field.map(|field| field.key), value))
}

fn field_that_reads(node: &Node, id: &Id) -> Option<&'static str> {
    field_with(
        node,
        |value| matches!(value, Input::Variable(one) if one == id),
    )?
    .0
}

/// A step that no run takes. One inside a subflow is told of the step that calls.
fn refused_step(draft: &Draft, step: &Id, failure: Failure) -> Finding {
    let call = subflow_steps::calls_of(draft, step).into_iter().next();
    Finding {
        inside: call.is_some(),
        step: Some(call.unwrap_or_else(|| step.clone())),
        field: None,
        what: What::Refused(failure),
    }
}

/// The runner names the step. What it means there can be said closer.
fn refused_at(draft: &Draft, finding: &runtime_v1::Finding) -> Finding {
    let failure = finding.failure;
    let refused = |field, what| Finding {
        step: finding.node.clone(),
        field,
        what,
        inside: false,
    };
    let told = finding.node.as_ref();
    let told = told.map(|step| refused_step(draft, step, failure));
    if let Some(told) = told.filter(|told| told.inside) {
        return told;
    }
    let Some(node) = finding.node.as_ref().and_then(|id| draft.node(id)) else {
        return refused(None, What::Refused(failure));
    };
    match failure {
        Failure::InvalidBinding | Failure::MissingValue => {
            let field = finding.variable.as_ref();
            let field = field.and_then(|id| field_that_reads(node, id));
            return refused(field, What::Refused(failure));
        }
        Failure::Limit => {
            let long =
                |value: &Input| matches!(value, Input::Text(text) if text.len() > MAX_TEXT_BYTES);
            if let Some((field, Input::Text(text))) = field_with(node, long) {
                return refused(field, What::TooLong(text.len()));
            }
        }
        Failure::UnsupportedOption(key) => {
            let action = match node {
                Node::Action { action, .. } => binding_entry(action),
                _ => None,
            };
            let mut fields = action.iter().flat_map(|entry| entry.fields());
            let field = fields.find(|field| field.key == key).map(|field| field.key);
            return refused(field, What::Refused(failure));
        }
        _ => {}
    }
    refused(None, What::Refused(failure))
}

/// Everything there is to say about the workflow. The runner is asked itself,
/// so the two never differ: it goes over every step, opens no file, waits for
/// nothing and leaves nothing behind.
#[cfg(test)]
fn look(draft: &Draft, columns: &[(ColumnRef, String)]) -> Vec<Finding> {
    look_with_web(draft, columns, cfg!(windows))
}

fn look_with_web(
    draft: &Draft,
    columns: &[(ColumnRef, String)],
    web_available: bool,
) -> Vec<Finding> {
    let mut found = Vec::new();
    known(draft, &mut found);
    not_asked(draft, &mut found);
    if let Err(error) = draft.portable_test_wire() {
        found.push(Finding {
            step: None,
            field: None,
            what: What::Unsavable(match error {
                WorkflowError::TooDeep => Unsavable::TooDeep,
                WorkflowError::TooLarge => Unsavable::TooLarge,
                _ => Unsavable::Other,
            }),
            inside: false,
        });
    }
    let reached = subflow_steps::reached(draft);
    let python: std::collections::HashSet<_> = reached
        .iter()
        .filter_map(|node| match node {
            Node::Action { id, action }
                if runtime_v1::needs_python(action.id(), action.version()) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect();
    for node in &reached {
        if !web_available
            && let Node::Action { id, action } = node
            && runtime_v1::needs_web(action.id(), action.version())
        {
            let refused = refused_step(draft, id, Failure::UnsupportedAction);
            if !found.contains(&refused) {
                found.push(refused);
            }
        }
    }
    let known = found.len();
    // Studio has no window yet in which a step can ask a person.
    for finding in runtime_v1::check(draft.document(), columns, false) {
        let mut refused = refused_at(draft, &finding);
        if finding.failure == Failure::UnsupportedAction
            && finding.node.as_ref().is_some_and(|id| python.contains(id))
        {
            refused.what = What::Python(PythonSetup::Interpreter);
        }
        // The list has said it already, with the input that has to change.
        let same = |one: &Finding| {
            one.step == refused.step
                && match (&one.what, finding.failure) {
                    (What::NothingToFind, Failure::EmptyPattern) => true,
                    (What::TooLong(_), Failure::Limit) => true,
                    (What::CannotAsk(_), Failure::InvalidBinding) => true,
                    _ => one.what == refused.what,
                }
        };
        if !found[..known].iter().any(same) && !found.contains(&refused) {
            found.push(refused);
        }
    }
    order_findings(draft, &mut found);
    found
}

fn order_findings(draft: &Draft, found: &mut [Finding]) {
    // In the order of the steps, what stops a run first.
    let place = |one: &Finding| {
        let step = one.step.as_ref();
        step.and_then(|id| Studio::step_number(draft, id))
    };
    found.sort_by_key(|one| (!one.stops(), one.unavailable(), place(one)));
}

pub(super) struct Check {
    pin: Option<DraftPin>,
    columns: usize,
    python: PythonSetup,
    schema: Option<Rc<()>>,
    found: Vec<Finding>,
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
            python: PythonSetup::WindowsOnly,
            schema: None,
            found: Vec::new(),
            open: Vec::new(),
            close: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    fn stops(&self) -> usize {
        self.found
            .iter()
            .filter(|one| one.stops() && !one.unavailable())
            .count()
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
            self.check.schema = None;
            self.check.found.clear();
            return;
        };
        let same = self.check.pin.as_ref().is_some_and(|pin| pin.matches(self));
        let schema = self
            .tabular_metadata
            .as_ref()
            .filter(|attached| attached.pin.matches(self))
            .map(|attached| &attached.lease);
        let same_schema = match (schema, self.check.schema.as_ref()) {
            (Some(now), Some(before)) => Rc::ptr_eq(now, before),
            (None, None) => true,
            _ => false,
        };
        let python = if !self.python_available() {
            PythonSetup::WindowsOnly
        } else if self.python_choice.selected.is_some() && self.python_choice.problem.is_none() {
            PythonSetup::Consent
        } else {
            PythonSetup::Interpreter
        };
        if same
            && same_schema
            && self.check.python == python
            && self.check.columns == self.known_column_count()
        {
            return;
        }
        let mut found = look_with_web(draft, &self.run_columns(), self.web_available());
        for finding in &mut found {
            if matches!(finding.what, What::Python(_)) {
                finding.what = What::Python(python);
            }
        }
        if schema.is_some() {
            for node in subflow_steps::reached(draft) {
                let Node::Action {
                    id,
                    action: Action::Catalog(node),
                } = node
                else {
                    continue;
                };
                for (file, column) in self.missing_compare_columns(node) {
                    let mut finding = refused_step(draft, id, Failure::MissingColumn);
                    finding.what = What::MissingCompareColumn { file, column };
                    if !found.contains(&finding) {
                        found.push(finding);
                    }
                }
            }
        }
        order_findings(draft, &mut found);
        self.check.pin = DraftPin::current(self);
        self.check.schema = schema.cloned();
        self.check.columns = self.known_column_count();
        self.check.python = python;
        self.check.found = found;
        let len = self.check.found.len().min(LIMIT);
        let open = &mut self.check.open;
        // An entry that goes away hands the keyboard to the first one.
        let gone = open.iter().skip(len).any(|open| open.is_focused(w));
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
                .text_size(px(metrics::CAPTION))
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
        let stops = own.clone().any(|one| one.stops() && !one.unavailable());
        if !stops && own.clone().any(Finding::unavailable) {
            return Some(flowchart_card::RunMark {
                kind: "check",
                label: self.locale.label(library::RunSupport::EditOnly.short()),
                glyph: (Icon::Info, self.theme().muted),
                ended: false,
            });
        }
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
    /// `part`: only what can run is asked about.
    pub(super) fn check_holds_run(
        &mut self,
        part: Option<&WorkflowDocument>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        self.refresh_check(w, c);
        let runs = |one: &&Finding| match (&one.step, part) {
            (Some(step), Some(part)) => part.has_step(step),
            _ => true,
        };
        let holds = self.check.found.iter().filter(runs).any(Finding::holds);
        if holds {
            self.open_check(w, c);
        }
        holds
    }

    pub(super) fn open_check(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.document.editable().is_none() || self.blocked(c) {
            return;
        }
        self.restore_columns();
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
        first.unwrap_or(&self.check.close)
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
        if !self.check_open() || self.blocked(c) {
            return;
        }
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
        let words = summary(fix, check.found.len() - fix, locale);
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
        let more = check.found.len().saturating_sub(LIMIT);
        if more > 0 {
            let more = locale.quantity(more);
            list = list.child(note(match locale {
                Locale::En => format!("{more} more show up here as these are fixed."),
                Locale::Vi => format!("Còn {more} chỗ nữa, sẽ hiện ra khi sửa bớt."),
            }));
        }
        if check.found.is_empty() {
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
            .key_context("VariablesTab CheckPanel")
            .debug_selector(|| "check-panel".into())
            .flex()
            .flex_col()
            .size_full()
            .flex_none()
            // The list stands in for Properties, so the tabs stay above it.
            .child(
                self.properties_head(
                    div()
                        .id("check-title")
                        .debug_selector(|| "check-title".into())
                        .role(Role::Heading)
                        .aria_level(2)
                        .aria_label(locale.label(TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(locale.label(TITLE)),
                    theme,
                    c,
                ),
            )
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
        let tone = if finding.unavailable() {
            theme.muted
        } else if finding.stops() {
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
