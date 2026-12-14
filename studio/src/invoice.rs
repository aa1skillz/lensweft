//! Opt-in, in-memory B02 lab. Only embedded synthetic rows can enter this view.
//! Review notes are editable system.log Text. No log action is dispatched.
use crate::{
    catalog::Locale,
    code_editor::{CodeDraft, Language, Request, Source},
    inspection::{Access, Inspection, Sample, Value},
    style::{Theme, metrics},
};
use gpui::{
    App, Context, FocusHandle, KeyDownEvent, Modifiers, Role, Toggled, Window, div, prelude::*, px,
    rgb,
};
use lensweft_editor::{Action, Binding, Command, EditorSession, Id, Node, WorkflowDocument};
use lensweft_reconciliation::{Error, Outcome, Side, Summary, Totals, reconcile};
use lensweft_runtime::csv::{DataTable, invoice_sample};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Invoices,
    Payments,
    Matches,
    Exceptions,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum ExceptionFilter {
    #[default]
    All,
    Differences,
    Duplicates,
    Unpaired,
}

impl ExceptionFilter {
    const OPTIONS: [Self; 4] = [
        Self::All,
        Self::Differences,
        Self::Duplicates,
        Self::Unpaired,
    ];

    fn includes(self, outcome: Outcome) -> bool {
        match self {
            Self::All => outcome != Outcome::Matched,
            Self::Differences => outcome == Outcome::Difference,
            Self::Duplicates => matches!(
                outcome,
                Outcome::DuplicateInvoice | Outcome::DuplicatePayment | Outcome::DuplicateBoth
            ),
            Self::Unpaired => matches!(outcome, Outcome::MissingPayment | Outcome::OrphanPayment),
        }
    }

    fn label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::All => ["All exceptions", "Mọi ngoại lệ"],
            Self::Differences => ["Differences", "Chênh lệch"],
            Self::Duplicates => ["Duplicates", "Bản ghi trùng"],
            Self::Unpaired => ["Missing counterpart", "Thiếu đối ứng"],
        })
    }

    fn subtotal(self, locale: Locale, selected: Result<Summary, Error>) -> String {
        let scope = self.label(locale);
        let s = match selected {
            Err(error) => {
                let warning = match error {
                    Error::Overflow => locale.label([
                        "Exact subtotal unavailable (overflow)",
                        "Không thể tính tổng chính xác (tràn số)",
                    ]),
                    _ => locale.label(["Subtotal unavailable", "Không thể tính tổng"]),
                };
                return format!("{scope} · {warning}");
            }
            Ok(s) if s.groups == 0 => {
                return format!(
                    "{scope} · {}",
                    locale.label(["No exceptions in this filter", "Không có ngoại lệ phù hợp"])
                );
            }
            Ok(s) => s,
        };
        format!(
            "{scope} · {}: {} · {}: {} ({}) · {}: {} ({}) · {}: {}",
            locale.label(["IDs", "Số mã"]),
            s.groups,
            locale.label(["Invoice rows", "Dòng hóa đơn"]),
            s.invoice_rows,
            s.totals.invoices,
            locale.label(["Payment rows", "Dòng thanh toán"]),
            s.payment_rows,
            s.totals.payments,
            locale.label(["Net", "Chênh lệch"]),
            s.totals.difference,
        )
    }

    fn id(self) -> &'static str {
        match self {
            Self::All => "invoice-filter-all",
            Self::Differences => "invoice-filter-differences",
            Self::Duplicates => "invoice-filter-duplicates",
            Self::Unpaired => "invoice-filter-unpaired",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::All => Self::Differences,
            Self::Differences => Self::Duplicates,
            Self::Duplicates => Self::Unpaired,
            Self::Unpaired => Self::All,
        }
    }
}

struct SourceLine {
    side: Side,
    line: usize,
    amount: String,
}

impl SourceLine {
    fn id(&self) -> u64 {
        2 * self.line as u64 + u64::from(self.side == Side::Payment)
    }
}

struct Finding {
    // Even IDs are anchored to the first invoice line, odd IDs to an orphan payment.
    id: u64,
    key: String,
    outcome: Outcome,
    difference: String,
    lines: String,
    sources: Vec<SourceLine>,
}

impl Finding {
    fn node(&self) -> Id {
        Id::new(&format!("review_{}", self.key)).expect("fixed sample invoice ID")
    }
    fn reason(&self, locale: Locale) -> &'static str {
        locale.label(match self.outcome {
            Outcome::Matched => ["Matched", "Khớp"],
            Outcome::Difference => ["Difference", "Chênh lệch"],
            Outcome::DuplicateInvoice => ["Duplicate invoice", "Trùng hóa đơn"],
            Outcome::DuplicatePayment => ["Duplicate payment", "Trùng thanh toán"],
            Outcome::DuplicateBoth => ["Both duplicated", "Trùng cả hai"],
            Outcome::MissingPayment => ["Missing payment", "Thiếu thanh toán"],
            Outcome::OrphanPayment => ["Missing invoice", "Thiếu hóa đơn"],
        })
    }

    fn source_sample(&self, locale: Locale) -> Sample {
        let records: Vec<_> = self
            .sources
            .iter()
            .map(|row| {
                let side = match row.side {
                    Side::Invoice => locale.label(["Invoice", "Hóa đơn"]),
                    Side::Payment => locale.label(["Payment", "Thanh toán"]),
                };
                (
                    row.id(),
                    [
                        Value::Text(side),
                        Value::Integer(row.line as i64),
                        Value::Text(self.key.as_str()),
                        Value::Text(row.amount.as_str()),
                    ],
                )
            })
            .collect();
        let rows: Vec<_> = records
            .iter()
            .map(|(id, cells)| (*id, cells.as_slice()))
            .collect();
        Sample::new(
            &[
                locale.label(["Source", "Nguồn"]),
                locale.label(["Line", "Dòng"]),
                "invoice_id",
                locale.label(["Amount", "Số tiền"]),
            ],
            &[Access::Display; 4],
            &rows,
        )
        .expect("unique lines within each embedded source")
    }
}

struct Report {
    matches: Vec<Finding>,
    exceptions: Vec<Finding>,
    totals: Totals,
    matched_totals: Totals,
    exception_totals: Totals,
    subtotals: BTreeMap<ExceptionFilter, Result<Summary, Error>>,
    session: EditorSession,
}

impl Report {
    fn run(invoices: &DataTable, payments: &DataTable) -> Option<Self> {
        let result = reconcile(invoices, payments, "0.01").ok()?;
        // Count whole groups from the reconciliation, not the bounded inspection grid.
        // A subtotal can overflow even when the full report is representable.
        let subtotals = ExceptionFilter::OPTIONS
            .map(|filter| (filter, result.exception_summary(|o| filter.includes(o))))
            .into();
        let project = |groups: &[lensweft_reconciliation::Group<'_>]| {
            groups
                .iter()
                .map(|group| {
                    // Preserve both sides independently. No Cartesian pairing of duplicates.
                    let mut sources = Vec::new();
                    let mut lines =
                        |side, entries: &[lensweft_reconciliation::Entry], table: &DataTable| {
                            entries
                                .iter()
                                .map(|entry| {
                                    let line = table.rows()[entry.row].end_line();
                                    sources.push(SourceLine {
                                        side,
                                        line,
                                        amount: entry.amount.to_string(),
                                    });
                                    line.to_string()
                                })
                                .collect::<Vec<_>>()
                                .join(",")
                        };
                    let invoices = lines(Side::Invoice, &group.invoices, invoices);
                    let payments = lines(Side::Payment, &group.payments, payments);
                    Finding {
                        id: sources[0].id(),
                        key: group.invoice_id.to_owned(),
                        outcome: group.outcome,
                        difference: group.totals.difference.to_string(),
                        lines: format!("{invoices} / {payments}"),
                        sources,
                    }
                })
                .collect::<Vec<_>>()
        };
        let exceptions = project(&result.exceptions);
        let body = exceptions
            .iter()
            .map(|row| Node::Action {
                id: row.node(),
                action: Action::Log {
                    message: r#"{"note":""}"#.into(),
                },
            })
            .collect();
        let document = WorkflowDocument::new(Id::new("invoice_review").ok()?, 1, body).ok()?;
        Some(Self {
            matches: project(&result.matched),
            exceptions,
            totals: result.totals,
            matched_totals: result.matched_totals,
            exception_totals: result.exception_totals,
            subtotals,
            session: EditorSession::new(document),
        })
    }

    fn note(&self, id: &Id) -> Option<&str> {
        self.session
            .document()
            .body()
            .iter()
            .find_map(|node| match node {
                Node::Action {
                    id: key,
                    action: Action::Log { message },
                } if id == key => Some(message.as_str()),
                _ => None,
            })
    }
}

fn input(table: &DataTable) -> Sample {
    let cells: Vec<_> = table
        .rows()
        .iter()
        .map(|r| {
            r.cells()
                .iter()
                .map(|s| Value::Text(s.as_str()))
                .collect::<Vec<_>>()
        })
        .collect();
    let rows: Vec<_> = table
        .rows()
        .iter()
        .zip(&cells)
        .map(|(r, cells)| (r.end_line() as u64, cells.as_slice()))
        .collect();
    Sample::new(&["invoice_id", "amount"], &[Access::Display; 2], &rows)
        .expect("fixed sample schema")
}

fn output<'a>(items: impl Iterator<Item = &'a Finding>, locale: Locale) -> Sample {
    let records: Vec<_> = items
        .map(|r| {
            (
                r.id,
                [
                    Value::Text(r.key.as_str()),
                    Value::Text(r.reason(locale)),
                    Value::Text(&r.difference),
                    Value::Text(&r.lines),
                ],
            )
        })
        .collect();
    let rows: Vec<_> = records
        .iter()
        .map(|(id, cells)| (*id, cells.as_slice()))
        .collect();
    Sample::new(
        &[
            "invoice_id",
            locale.label(["Result", "Kết quả"]),
            locale.label(["Difference", "Chênh lệch"]),
            locale.label(["Lines · I / P", "Dòng · HĐ / TT"]),
        ],
        &[Access::Display; 4],
        &rows,
    )
    .expect("distinct source lines")
}

struct Editing {
    node: Id,
    revision: u64,
    draft: CodeDraft,
}

pub struct InvoiceDemo {
    focus: FocusHandle,
    locale: Locale,
    invoices: DataTable,
    payments: DataTable,
    report: Option<Report>,
    page: Page,
    filter: ExceptionFilter,
    table: Inspection,
    watch: gpui::Subscription,
    sources: Option<Inspection>,
    editing: Option<Editing>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum Intent {
    Show(Page),
    Filter(ExceptionFilter),
    Sources,
    Run,
    Edit,
    Undo,
    Language,
    Apply,
    Cancel,
}

impl InvoiceDemo {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (invoices, payments) = invoice_sample().expect("validated bundled synthetic pair");
        let locale = Locale::En;
        let table = Inspection::new(input(&invoices), locale, window, cx);
        table.focus(window, cx);
        Self {
            focus: cx.focus_handle(),
            locale,
            invoices,
            payments,
            report: None,
            page: Page::Invoices,
            filter: ExceptionFilter::All,
            watch: table.watch(cx),
            table,
            sources: None,
            editing: None,
            error: None,
        }
    }

    fn sample(&self, page: Page) -> Option<Sample> {
        Some(match page {
            Page::Invoices => input(&self.invoices),
            Page::Payments => input(&self.payments),
            Page::Matches => output(self.report.as_ref()?.matches.iter(), self.locale),
            Page::Exceptions => output(
                self.report
                    .as_ref()?
                    .exceptions
                    .iter()
                    .filter(|r| self.filter.includes(r.outcome)),
                self.locale,
            ),
        })
    }

    fn selected(&self, cx: &App) -> Option<&Finding> {
        if self.page != Page::Exceptions {
            return None;
        }
        let id = self.table.selected_id(cx)?;
        self.report
            .as_ref()?
            .exceptions
            .iter()
            .find(|r| r.id == id && self.filter.includes(r.outcome))
    }

    fn act(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sources.is_some() {
            if matches!(intent, Intent::Cancel | Intent::Sources) {
                self.sources = None;
                self.table.focus(window, cx);
                cx.notify();
            }
            return;
        }
        if self.editing.is_some() {
            match intent {
                Intent::Apply => self.request(&Request::Apply, window, cx),
                Intent::Cancel => self.request(&Request::Cancel, window, cx),
                _ => (),
            }
            return;
        }
        self.error = None;
        match intent {
            Intent::Run if self.report.is_none() => {
                self.report = Report::run(&self.invoices, &self.payments);
                if self.report.is_some() {
                    self.act(Intent::Show(Page::Exceptions), window, cx);
                } else {
                    self.error = Some(
                        self.locale
                            .label(["Reconciliation failed", "Đối soát thất bại"])
                            .into(),
                    );
                }
            }
            Intent::Show(page) if self.page != page => {
                let Some(sample) = self.sample(page) else {
                    return;
                };
                self.page = page;
                self.table = Inspection::new(sample, self.locale, window, cx);
                self.watch = self.table.watch(cx);
                self.table.focus(window, cx);
            }
            Intent::Filter(filter) if self.page == Page::Exceptions && self.filter != filter => {
                self.filter = filter;
                self.table.refresh(self.sample(self.page), self.locale, cx);
                self.table.focus(window, cx);
            }
            Intent::Sources => {
                let Some(row) = self.selected(cx) else {
                    return;
                };
                // Retain the sorted exception grid and its selection behind a separate scope.
                let detail =
                    Inspection::new(row.source_sample(self.locale), self.locale, window, cx);
                detail.focus(window, cx);
                self.sources = Some(detail);
            }
            Intent::Edit => {
                let Some(row) = self.selected(cx) else {
                    return;
                };
                let node = row.node();
                let report = self.report.as_ref().unwrap();
                let Some(text) = report.note(&node) else {
                    return;
                };
                match CodeDraft::open(&Source::Code(Language::Json, text.into()), window, cx) {
                    Ok(draft) => {
                        draft.focus(window, cx);
                        self.editing = Some(Editing {
                            node,
                            revision: report.session.document().revision(),
                            draft,
                        });
                    }
                    Err(problem) => self.error = Some(problem.message(self.locale)),
                }
            }
            Intent::Undo => {
                if let Some(report) = &mut self.report
                    && report.session.undo_depth() > 0
                    && report.session.dispatch(Command::Undo).is_err()
                {
                    self.error = Some(
                        self.locale
                            .label(["Undo failed", "Không thể hoàn tác"])
                            .into(),
                    );
                }
            }
            Intent::Language => {
                self.locale = if self.locale == Locale::En {
                    Locale::Vi
                } else {
                    Locale::En
                };
                self.table.refresh(self.sample(self.page), self.locale, cx);
            }
            _ => (),
        }
        cx.notify();
    }

    fn request(&mut self, request: &Request, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.editing else {
            return;
        };
        if edit.draft.composing(cx) {
            return;
        }
        cx.notify();
        if let Request::Rejected(problem) = request {
            self.error = Some(problem.message(self.locale));
            return;
        }
        if matches!(request, Request::Apply) {
            let text = match edit.draft.apply(cx) {
                Ok(Source::Code(Language::Json, text)) => text,
                Err(problem) => {
                    self.error = Some(problem.message(self.locale));
                    edit.draft.focus_problem(problem, window, cx);
                    return;
                }
                _ => return,
            };
            let stale = self.selected(cx).is_none_or(|row| row.node() != edit.node);
            let Some(report) = &mut self.report else {
                return;
            };
            let document = report.session.document();
            if stale
                || document.revision() != edit.revision
                || (report.note(&edit.node) != Some(&text)
                    && report
                        .session
                        .dispatch(Command::SetBinding {
                            workflow: document.id().clone(),
                            revision: edit.revision,
                            node_id: edit.node.clone(),
                            binding: Binding::LogMessage(text),
                        })
                        .is_err())
            {
                self.error = Some(
                    self.locale
                        .label(["Cannot update this note", "Không thể cập nhật ghi chú"])
                        .into(),
                );
                return;
            }
        }
        self.editing = None;
        self.error = None;
        self.table.focus(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        let k = &event.keystroke;
        let intent = if k.modifiers == Modifiers::control() && k.key == "z" {
            Intent::Undo
        } else if k.modifiers == Modifiers::default() {
            match k.key.as_str() {
                "f5" => Intent::Run,
                "f6" => Intent::Language,
                "f7" if self.page == Page::Exceptions => Intent::Filter(self.filter.next()),
                "f8" if self.page == Page::Exceptions => Intent::Sources,
                "escape" if self.sources.is_some() => Intent::Cancel,
                "f2" => Intent::Edit,
                "1" => Intent::Show(Page::Invoices),
                "2" => Intent::Show(Page::Payments),
                "3" => Intent::Show(Page::Matches),
                "4" => Intent::Show(Page::Exceptions),
                _ => return,
            }
        } else {
            return;
        };
        self.act(intent, window, cx);
        cx.stop_propagation();
    }
}

impl Render for InvoiceDemo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::LIGHT;
        let l = self.locale;
        let button = |id: &'static str, label: String, intent: Intent, primary: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .h(px(metrics::ROW_COMFORTABLE))
                .px_3()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .bg(rgb(if primary { t.accent } else { t.workspace }))
                .text_color(rgb(if primary { t.accent_on } else { t.ink }))
                .border_color(rgb(if primary { t.accent } else { t.border }))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(t.focus)))
                .child(label)
                .on_click(cx.listener(move |this, _, w, cx| this.act(intent, w, cx)))
        };
        let mut page=div().size_full().flex().flex_col().p_4().gap_3()
            .track_focus(&self.focus).on_key_down(cx.listener(Self::key))
            .bg(rgb(t.workspace)).text_color(rgb(t.ink)).text_size(px(metrics::BODY))
            .child(div().text_size(px(metrics::HEADING)).child(l.label(["Data Lens   /   Invoice reconciliation", "Data Lens   /   Đối soát hóa đơn"])))
            .child(div().text_color(rgb(t.muted)).child(l.label([
                "B02   ·   Embedded samples   ·   Exact ID   ·   Tolerance 0.01   ·   No files, scripts or log output",
                "B02   ·   Dữ liệu mẫu   ·   Khớp đúng ID   ·   Sai số 0,01   ·   Không đọc tệp, chạy script hay ghi log"
            ])));
        if let Some(sources) = &self.sources {
            page = page
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(button(
                            "invoice-sources-back",
                            l.label(["Back · Esc", "Trở lại · Esc"]).into(),
                            Intent::Cancel,
                            false,
                        ))
                        .child(l.label([
                            "Source rows · Read only · Copy disabled",
                            "Dòng dữ liệu gốc · Chỉ đọc · Đã tắt sao chép",
                        ])),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        // DataTable binds Esc to Kit's shared Cancel before raw key events.
                        .capture_action(cx.listener(
                            |this, _: &gpui_component::dialog::Cancel, window, cx| {
                                cx.stop_propagation();
                                this.act(Intent::Cancel, window, cx);
                            },
                        ))
                        .child(sources.view(true, cx)),
                );
        } else if let Some(edit) = &self.editing {
            page = page
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(format!(
                            "{}   ·   {}   ·   system.log / Text",
                            edit.node.as_str(),
                            l.label(["Draft JSON", "Bản nháp JSON"])
                        ))
                        .child(div().flex_1())
                        .child(button(
                            "cancel",
                            l.label(["Cancel · Esc", "Hủy · Esc"]).into(),
                            Intent::Cancel,
                            false,
                        ))
                        .child(button(
                            "apply",
                            l.label(["Apply · Ctrl+Enter", "Áp dụng · Ctrl+Enter"])
                                .into(),
                            Intent::Apply,
                            true,
                        )),
                )
                .child(div().flex_1().min_h_0().child(edit.draft.view(
                    l,
                    metrics::ROW_COMFORTABLE,
                    cx.listener(Self::request),
                )));
        } else {
            let mut tabs = div().flex().items_center().gap_2();
            for (id, label, p, n) in [
                (
                    "invoices",
                    l.label(["1   Invoices", "1   Hóa đơn"]),
                    Page::Invoices,
                    Some(self.invoices.rows().len()),
                ),
                (
                    "payments",
                    l.label(["2   Payments", "2   Thanh toán"]),
                    Page::Payments,
                    Some(self.payments.rows().len()),
                ),
                (
                    "matches",
                    l.label(["3   Matched", "3   Khớp"]),
                    Page::Matches,
                    self.report.as_ref().map(|r| r.matches.len()),
                ),
                (
                    "exceptions",
                    l.label(["4   Exceptions", "4   Ngoại lệ"]),
                    Page::Exceptions,
                    self.report.as_ref().map(|r| r.exceptions.len()),
                ),
            ] {
                if let Some(n) = n {
                    tabs = tabs.child(button(
                        id,
                        format!("{label}  ({n})"),
                        Intent::Show(p),
                        self.page == p,
                    ));
                }
            }
            tabs = tabs.child(div().flex_1());
            if self.report.is_none() {
                tabs = tabs.child(button(
                    "run",
                    l.label(["Reconcile · F5", "Đối soát · F5"]).into(),
                    Intent::Run,
                    true,
                ));
            }
            tabs = tabs.child(button(
                "language",
                l.label(["VI · F6", "EN · F6"]).into(),
                Intent::Language,
                false,
            ));
            page = page.child(tabs);
            if let Some(report) = &self.report {
                let summary = |scope: &str, totals: Totals| {
                    format!(
                        "{scope} · {} {} · {} {} · {} {}",
                        l.label(["Invoices", "Hóa đơn"]),
                        totals.invoices,
                        l.label(["Payments", "Thanh toán"]),
                        totals.payments,
                        l.label(["Net", "Chênh lệch"]),
                        totals.difference,
                    )
                };
                page = page.child(summary(l.label(["Overall", "Toàn bộ"]), report.totals));
                match self.page {
                    Page::Matches => {
                        page = page
                            .child(summary(l.label(["Matched", "Khớp"]), report.matched_totals));
                    }
                    Page::Exceptions => {
                        if self.filter != ExceptionFilter::All {
                            page = page.child(summary(
                                ExceptionFilter::All.label(l),
                                report.exception_totals,
                            ));
                        }
                        let mut filters = div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(l.label(["Filter · F7", "Lọc · F7"]));
                        for filter in ExceptionFilter::OPTIONS {
                            let count = report.subtotals[&filter].map_or_else(
                                |_| {
                                    report
                                        .exceptions
                                        .iter()
                                        .filter(|r| filter.includes(r.outcome))
                                        .count()
                                },
                                |summary| summary.groups,
                            );
                            let active = self.filter == filter;
                            filters = filters.child(
                                button(
                                    filter.id(),
                                    format!("{} ({count})", filter.label(l)),
                                    Intent::Filter(filter),
                                    active,
                                )
                                .aria_toggled(if active {
                                    Toggled::True
                                } else {
                                    Toggled::False
                                }),
                            );
                        }
                        let selected = report.subtotals[&self.filter];
                        let text = self.filter.subtotal(l, selected);
                        page = page.child(filters).child(
                            div()
                                .id("invoice-filter-subtotal")
                                .debug_selector(|| "invoice-filter-subtotal".into())
                                .role(if selected.is_err() {
                                    Role::Alert
                                } else {
                                    Role::Status
                                })
                                .aria_label(text.clone())
                                .text_color(rgb(if selected.is_err() { t.danger } else { t.ink }))
                                .child(text),
                        );
                    }
                    _ => {}
                }
            } else {
                page = page.child(l.label([
                    "Inspect both CSV tables, then reconcile to isolate duplicates and missing payments.",
                    "Xem hai bảng CSV rồi đối soát để phát hiện bản ghi trùng và thiếu thanh toán.",
                ]));
            }
            page = page.child(
                div()
                    .debug_selector(|| "invoice-grid".into())
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(rgb(t.border))
                    .child(self.table.view(true, cx)),
            );
            let mut footer = div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(metrics::ROW_COMFORTABLE));
            if let Some(row) = self.selected(cx) {
                let note = self
                    .report
                    .as_ref()
                    .and_then(|r| r.note(&row.node()))
                    .unwrap_or_default();
                footer = footer
                    .child(button(
                        "invoice-sources",
                        l.label(["Source rows · F8", "Dòng gốc · F8"]).into(),
                        Intent::Sources,
                        false,
                    ))
                    .child(button(
                        "edit",
                        l.label(["Edit note · F2", "Sửa ghi chú · F2"]).into(),
                        Intent::Edit,
                        false,
                    ))
                    .child(div().flex_1().min_w_0().truncate().child(format!(
                        "{}   ·   {}",
                        row.key,
                        note.chars().take(100).collect::<String>()
                    )));
            } else {
                let hint = if self.page == Page::Exceptions {
                    l.label(["Select an exception to draft a note. Edits last until you close this window.","Chọn ngoại lệ để soạn ghi chú. Bản nháp chỉ giữ đến khi đóng cửa sổ."])
                } else {
                    l.label([
                        "Read only   ·   Click a heading to sort   ·   Copy disabled",
                        "Chỉ đọc   ·   Nhấn tiêu đề để sắp xếp   ·   Đã tắt sao chép",
                    ])
                };
                footer = footer.child(div().flex_1().child(hint));
            }
            if self
                .report
                .as_ref()
                .is_some_and(|r| r.session.undo_depth() > 0)
            {
                footer = footer.child(button(
                    "undo",
                    l.label(["Undo · Ctrl+Z", "Hoàn tác · Ctrl+Z"]).into(),
                    Intent::Undo,
                    false,
                ))
            }
            page = page.child(footer);
        }
        if let Some(error) = &self.error {
            page = page.child(
                div()
                    .id("invoice-error")
                    .role(Role::Alert)
                    .aria_label(error.clone())
                    .text_color(rgb(t.danger))
                    .child(error.clone()),
            );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn exception_rows_keep_source_identity_and_net_difference() {
        let (a, b) = invoice_sample().unwrap();
        let report = Report::run(&a, &b).unwrap();
        assert_eq!(report.totals.invoices.to_string(), "321.00");
        assert_eq!(report.totals.payments.to_string(), "349.97");
        assert_eq!(report.totals.difference.to_string(), "-28.97");
        assert_eq!(report.matched_totals.difference.to_string(), "0.01");
        assert_eq!(report.exception_totals.difference.to_string(), "-28.98");
        assert_eq!(report.matches.len(), 3);
        assert_eq!(
            report
                .exceptions
                .iter()
                .map(|r| (r.key.as_str(), r.lines.as_str(), r.outcome))
                .collect::<Vec<_>>(),
            [
                ("I03", "4 / 4", Outcome::Difference),
                ("I04", "5,6 / 5", Outcome::DuplicateInvoice),
                ("I05", "7 / 6,7", Outcome::DuplicatePayment),
                ("I06", "8 / ", Outcome::MissingPayment),
                ("I08", " / 9", Outcome::OrphanPayment),
            ]
        );
        let mut ids = std::collections::HashSet::new();
        for finding in report.matches.iter().chain(&report.exceptions) {
            assert!(ids.insert(finding.id));
        }
        assert_eq!(
            ExceptionFilter::OPTIONS.map(|filter| report
                .exceptions
                .iter()
                .filter(|row| filter.includes(row.outcome))
                .count()),
            [5, 1, 2, 2]
        );
        assert!(ExceptionFilter::Duplicates.includes(Outcome::DuplicateBoth));
        assert!(!ExceptionFilter::All.includes(Outcome::Matched));
    }

    #[test]
    fn filtered_subtotals_count_sources_and_keep_report_totals() {
        let (a, b) = invoice_sample().unwrap();
        let report = Report::run(&a, &b).unwrap();
        for (filter, groups, rows, net) in [
            (ExceptionFilter::All, 5, (5, 5), "-28.98"),
            (ExceptionFilter::Differences, 1, (1, 1), "0.02"),
            (ExceptionFilter::Duplicates, 2, (3, 3), "-9.00"),
            (ExceptionFilter::Unpaired, 2, (1, 1), "-20.00"),
        ] {
            let summary = report.subtotals[&filter].unwrap();
            assert_eq!(summary.groups, groups);
            assert_eq!((summary.invoice_rows, summary.payment_rows), rows);
            assert_eq!(summary.totals.difference.to_string(), net);
        }
        let filter = ExceptionFilter::Duplicates;
        assert_eq!(
            filter.subtotal(Locale::En, report.subtotals[&filter]),
            "Duplicates · IDs: 2 · Invoice rows: 3 (131.00) · Payment rows: 3 (140.00) · Net: -9.00"
        );
        assert_eq!(
            report.subtotals[&ExceptionFilter::All].unwrap().totals,
            report.exception_totals
        );
        assert_eq!(report.totals.difference.to_string(), "-28.97");
    }

    #[test]
    fn no_rows_zero_net_and_overflow_are_distinct() {
        let (a, _) = invoice_sample().unwrap();
        let report = Report::run(&a, &a).unwrap();
        let filter = ExceptionFilter::Unpaired;
        assert_eq!(
            filter.subtotal(Locale::En, report.subtotals[&filter]),
            "Missing counterpart · No exceptions in this filter"
        );
        assert_eq!(
            filter.subtotal(Locale::En, Err(Error::Overflow)),
            "Missing counterpart · Exact subtotal unavailable (overflow)"
        );
        let filter = ExceptionFilter::Duplicates;
        assert_eq!(
            filter.subtotal(Locale::En, report.subtotals[&filter]),
            "Duplicates · IDs: 1 · Invoice rows: 2 (81.00) · Payment rows: 2 (81.00) · Net: 0.00"
        );
    }

    #[gpui::test]
    fn duplicate_sources_are_read_only_and_return_to_the_same_exception(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::inspection::project_theme(false, cx);
        });
        let (host, cx) = cx.add_window_view(InvoiceDemo::new);
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        draw(cx);
        cx.simulate_resize(gpui::size(px(800.), px(460.)));
        cx.simulate_keystrokes("f5 f7 f7");
        draw(cx);
        cx.simulate_keystrokes("down f8");
        draw(cx);
        let id = host.read_with(cx, |d, cx| {
            let row = d.selected(cx).unwrap();
            assert_eq!(row.key, "I04");
            assert_eq!(
                row.sources
                    .iter()
                    .map(|r| (r.side, r.line, r.amount.as_str()))
                    .collect::<Vec<_>>(),
                [
                    (Side::Invoice, 5, "40.00"),
                    (Side::Invoice, 6, "41.00"),
                    (Side::Payment, 5, "40.00")
                ]
            );
            row.node()
        });
        for source_id in [10, 12, 11] {
            cx.simulate_keystrokes("down");
            draw(cx);
            host.read_with(cx, |d, cx| {
                assert_eq!(d.sources.as_ref().unwrap().selected_id(cx), Some(source_id));
            });
        }
        cx.simulate_keystrokes("ctrl-2 f7 f2");
        draw(cx);
        host.read_with(cx, |d, cx| {
            assert_eq!(d.sources.as_ref().unwrap().selected_id(cx), Some(11));
            assert_eq!(d.filter, ExceptionFilter::Duplicates);
            assert!(d.editing.is_none());
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.simulate_keystrokes("f2");
        draw(cx);
        host.read_with(cx, |d, cx| {
            assert!(d.sources.is_none());
            assert_eq!(d.selected(cx).unwrap().node(), id);
            assert_eq!(d.editing.as_ref().unwrap().node, id);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(r#"{"note":"discard"}"#);
        cx.simulate_keystrokes("escape f7");
        draw(cx);
        host.read_with(cx, |d, _| {
            assert_eq!(d.filter, ExceptionFilter::Unpaired);
            let report = d.report.as_ref().unwrap();
            assert_eq!(report.note(&id), Some(r#"{"note":""}"#));
            assert_eq!(report.session.undo_depth(), 0);
        });
    }

    #[gpui::test]
    fn filtering_keeps_notes_under_the_original_exception(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::inspection::project_theme(false, cx);
        });
        let (host, cx) = cx.add_window_view(InvoiceDemo::new);
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        draw(cx);
        cx.simulate_resize(gpui::size(px(800.), px(460.)));
        cx.simulate_keystrokes("f5");
        draw(cx);
        cx.simulate_keystrokes("down f7");
        draw(cx);
        let id = host.read_with(cx, |d, cx| {
            assert_eq!(d.filter, ExceptionFilter::Differences);
            let selected = d.selected(cx).unwrap();
            assert_eq!(selected.key, "I03");
            selected.node()
        });
        cx.simulate_keystrokes("f2");
        draw(cx);
        cx.simulate_keystrokes("f7 ctrl-a");
        let note = r#"{"note":"Compare amounts"}"#;
        cx.simulate_input(note);
        cx.simulate_keystrokes("ctrl-enter");
        draw(cx);
        host.read_with(cx, |d, _| {
            assert_eq!(d.filter, ExceptionFilter::Differences);
            let report = d.report.as_ref().unwrap();
            assert_eq!(report.note(&id), Some(note));
            assert_eq!(report.session.undo_depth(), 1);
        });
        cx.simulate_keystrokes("f7 f6 f2");
        draw(cx);
        #[cfg(debug_assertions)]
        {
            let subtotal = cx.debug_bounds("invoice-filter-subtotal").unwrap();
            let grid = cx.debug_bounds("invoice-grid").unwrap();
            assert!(subtotal.right() <= px(800.) && subtotal.bottom() <= grid.top());
            assert!(
                grid.size.height >= px(2. * metrics::ROW_COMFORTABLE),
                "{grid:?}"
            );
        }
        host.read_with(cx, |d, cx| {
            assert_eq!(d.filter, ExceptionFilter::Duplicates);
            assert_eq!(d.locale, Locale::Vi);
            let report = d.report.as_ref().unwrap();
            assert_eq!(
                d.filter.subtotal(d.locale, report.subtotals[&d.filter]),
                "Bản ghi trùng · Số mã: 2 · Dòng hóa đơn: 3 (131.00) · Dòng thanh toán: 3 (140.00) · Chênh lệch: -9.00"
            );
            assert!(d.selected(cx).is_none());
            assert!(d.editing.is_none());
        });
        cx.simulate_keystrokes("3 4");
        draw(cx);
        cx.simulate_keystrokes("f7 f7");
        draw(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        host.read_with(cx, |d, cx| {
            assert_eq!(d.filter, ExceptionFilter::All);
            assert_eq!(d.selected(cx).unwrap().node(), id);
            assert_eq!(d.report.as_ref().unwrap().note(&id), Some(note));
        });
        cx.simulate_keystrokes("ctrl-z");
        host.read_with(cx, |d, _| {
            let report = d.report.as_ref().unwrap();
            assert_eq!(report.note(&id), Some(r#"{"note":""}"#));
            assert_eq!(report.session.undo_depth(), 0);
        });
    }

    #[gpui::test]
    fn inspect_sort_edit_cancel_and_undo_one_note(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::inspection::project_theme(false, cx);
        });
        let (host, cx) = cx.add_window_view(InvoiceDemo::new);
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        draw(cx);
        cx.simulate_keystrokes("2 4");
        assert!(host.read_with(cx, |d, _| d.page == Page::Payments && d.report.is_none()));
        cx.simulate_keystrokes("f5");
        draw(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        let id = host.read_with(cx, |d, cx| d.selected(cx).unwrap().node());
        cx.simulate_keystrokes("ctrl-1 ctrl-1 f6");
        draw(cx);
        host.read_with(cx, |d, cx| {
            assert_eq!(d.locale, Locale::Vi);
            assert_eq!(d.selected(cx).unwrap().node(), id);
        });
        cx.simulate_keystrokes("f2");
        draw(cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("{");
        cx.simulate_keystrokes("ctrl-enter");
        assert!(host.read_with(cx, |d, _| d.error.is_some() && d.editing.is_some()));
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(host.read_with(cx, |d, _| d.editing.is_none()
            && d.report.as_ref().unwrap().session.undo_depth() == 0));
        cx.simulate_keystrokes("f2");
        draw(cx);
        let note = r#"{"note":"Kiểm tra"}"#;
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(note);
        cx.simulate_keystrokes("ctrl-enter");
        draw(cx);
        host.read_with(cx, |d, _| {
            let r = d.report.as_ref().unwrap();
            assert_eq!(r.note(&id), Some(note));
            assert_eq!(r.session.undo_depth(), 1);
        });
        cx.simulate_keystrokes("3 4 f5 ctrl-z");
        host.read_with(cx, |d, _| {
            let r = d.report.as_ref().unwrap();
            assert_eq!(r.note(&id), Some(r#"{"note":""}"#));
            assert_eq!(r.session.undo_depth(), 0);
        });
    }
}
