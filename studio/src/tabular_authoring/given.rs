//! The columns that the user gave in this session, by hand or by choosing the
//! file of a step. The live columns belong to one state of the draft. This
//! list outlives an edit, so that a file has to be chosen only once.
//!
//! Names and their source are kept in memory until another workflow opens.
//! They help fill in forms. A run looks for each name in the table it reads.
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{AppContext, Context};
use lensweft_editor::{
    Action, Id, Input, Node, Scalar,
    workflow::{
        browser::{EXTRACT_TABLE_ID, NAVIGATE_ID},
        column_identity::{
            authoring_provider::{
                ColumnChange, ColumnSpec, MAX_CAPTION_BYTES, SchemaChange,
                validate_schema_definition,
            },
            definable_table,
        },
    },
};
use lensweft_runtime::{
    ReadError,
    runtime_v1::{TableHeader, table_header, table_path},
};
use lensweft_wait::{Deadline, StopSignal};

use super::{AttachedTabularMetadata, DraftPin, Studio};
use crate::studio::{Locale, flowchart_node_output, run_results};
use crate::{model::Draft, studio::Picker};

/// Undo can bring an earlier source back, so its columns stay in the list. The
/// oldest ones go first.
const MAX_GIVEN: usize = 256;

#[derive(Default)]
pub(in crate::studio) struct GivenColumns {
    all: Vec<Given>,
    /// The files that the user has chosen for a step of this workflow.
    chosen: HashSet<String>,
    reading: HashMap<Id, Reading>,
    /// Tables whose file was read while a form used the live columns.
    late: Vec<Id>,
}

/// What a table comes from. Another file, reader, Browser page or target can
/// give other columns.
#[derive(Clone, PartialEq)]
struct Source {
    path: Option<String>,
    header: Option<TableHeader>,
    // Browser actions are root-only. Preserve the order of producers in case
    // more than one writes this table. Keep the exact authored bindings private
    // and in memory, like the file path.
    browser_producers: Vec<BrowserProducer>,
}

#[derive(Clone, PartialEq)]
struct BrowserProducer {
    id: Id,
    action: Action,
    navigation: Option<(Id, String)>,
}

impl Source {
    fn of(draft: &Draft, table: &Id) -> Self {
        let document = draft.document();
        let mut latest_navigation = HashMap::new();
        let browser_producers = document
            .body()
            .iter()
            .filter_map(|node| {
                let Node::Action {
                    id,
                    action: action @ Action::Catalog(catalog),
                } = node
                else {
                    return None;
                };
                let bindings = catalog.bindings();
                let session = bindings.inputs.get("session");
                match (action.id(), session) {
                    (NAVIGATE_ID, Some(Input::Variable(session))) => {
                        if let Some(Input::Text(url)) = bindings.inputs.get("url") {
                            latest_navigation.insert(session, (id, url));
                        }
                        None
                    }
                    (EXTRACT_TABLE_ID, session) if bindings.outputs.get("table") == Some(table) => {
                        // The closest Navigate in this session establishes the
                        // page, even when its URL has the same origin.
                        let navigation = match session {
                            Some(Input::Variable(session)) => latest_navigation
                                .get(session)
                                .map(|&(id, url)| (id.clone(), url.clone())),
                            _ => None,
                        };
                        Some(BrowserProducer {
                            id: id.clone(),
                            action: action.clone(),
                            navigation,
                        })
                    }
                    _ => None,
                }
            })
            .collect();
        Self {
            path: table_path(document, table).map(str::to_owned),
            header: table_header(document, table),
            browser_producers,
        }
    }
}

struct Given {
    table: Id,
    source: Source,
    columns: Result<Vec<ColumnSpec>, FileColumnsIssue>,
    /// The user has said it. Else the file itself has.
    by_user: bool,
}

#[derive(Clone, Copy)]
enum FileColumnsIssue {
    Read(ReadError),
    LongName(usize),
    InvalidNames,
}

impl FileColumnsIssue {
    fn words(self, row: Option<u32>, locale: Locale) -> String {
        match self {
            Self::Read(ReadError::InvalidHeader) if row.is_some() => {
                let header = header_row_words(row, locale);
                match locale {
                    Locale::En => format!("Give every column a different name in the {header}."),
                    Locale::Vi => format!("Đặt tên riêng cho mỗi cột ở {header}."),
                }
            }
            Self::Read(error) => run_results::file_message(error, locale),
            Self::LongName(column) => long_column_words(column, row, locale),
            Self::InvalidNames => {
                let header = header_row_words(row, locale);
                match locale {
                    Locale::En => {
                        format!("Give every column a short name on one line in the {header}.")
                    }
                    Locale::Vi => format!("Đặt tên ngắn trên một dòng cho mỗi cột ở {header}."),
                }
            }
        }
    }
}

fn header_row_words(row: Option<u32>, locale: Locale) -> String {
    match (row, locale) {
        (Some(row), Locale::En) => format!("header row (row {row})"),
        (Some(row), Locale::Vi) => format!("dòng tiêu đề (dòng {row})"),
        (None, Locale::En) => "header row".into(),
        (None, Locale::Vi) => "dòng tiêu đề".into(),
    }
}

pub(in crate::studio) fn long_column<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Option<usize> {
    names
        .into_iter()
        .position(|name| name.len() > MAX_CAPTION_BYTES)
        .map(|at| at + 1)
}

pub(in crate::studio) fn long_column_words(
    column: usize,
    row: Option<u32>,
    locale: Locale,
) -> String {
    let column = locale.quantity(column);
    let header = header_row_words(row, locale);
    match locale {
        Locale::En => {
            format!("The name of column {column} is too long. Shorten it in the {header}.")
        }
        Locale::Vi => {
            format!("Tên cột {column} quá dài. Hãy rút ngắn tên ở {header}.")
        }
    }
}

/// Dropped with the workflow, or when the table is to be read again.
struct Reading {
    token: Rc<()>,
    stop: StopSignal,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl GivenColumns {
    /// The files that the user has chosen in this session, by their path.
    pub(in crate::studio) fn chosen_files(&self) -> &HashSet<String> {
        &self.chosen
    }

    pub(in crate::studio) fn choose_file(&mut self, path: String) {
        self.chosen.insert(path);
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(in crate::studio) fn forget_chosen_files(&mut self) {
        self.chosen.clear();
    }

    fn find(&self, table: &Id, source: &Source, by_user: bool) -> Option<&[ColumnSpec]> {
        let mut all = self.all.iter();
        let given = all.find(|given| {
            given.by_user == by_user && &given.table == table && &given.source == source
        });
        given?.columns.as_deref().ok()
    }

    /// The word of the user goes first.
    fn get(&self, table: &Id, source: &Source) -> Option<&[ColumnSpec]> {
        self.find(table, source, true)
            .or_else(|| self.find(table, source, false))
    }

    fn remove(&mut self, table: &Id, source: &Source, by_user: bool) {
        self.all.retain(|given| {
            given.by_user != by_user || &given.table != table || &given.source != source
        });
    }

    fn put(&mut self, given: Given) {
        self.remove(&given.table, &given.source, given.by_user);
        if self.all.len() >= MAX_GIVEN {
            self.all.remove(0);
        }
        self.all.push(given);
    }
}

impl Studio {
    /// The file behind the live columns, when they came from a successful read.
    pub(in crate::studio) fn checked_file_name(&self, draft: &Draft, table: &Id) -> Option<String> {
        let given = &self.given_columns;
        if !given
            .all
            .iter()
            .any(|entry| &entry.table == table && !entry.by_user && entry.columns.is_ok())
        {
            return None;
        }
        let source = Source::of(draft, table);
        given.find(table, &source, false)?;
        if given.find(table, &source, true).is_some() {
            return None;
        }
        flowchart_node_output::file_name(source.path.as_deref()?).map(str::to_owned)
    }

    /// The columns that count for this table in the present draft.
    fn given_now(&self, table: &Id) -> Option<&[ColumnSpec]> {
        if !self.given_columns.all.iter().any(|g| &g.table == table) {
            return None;
        }
        let draft = self.document.editable()?;
        definable_table(draft.document(), table)
            .then(|| self.given_columns.get(table, &Source::of(draft, table)))?
    }

    pub(super) fn columns_were_given(&self, table: &Id) -> bool {
        self.given_now(table).is_some()
    }

    /// Keep what the user has just said about this table, or forget it.
    pub(super) fn keep_definition(&mut self, table: &Id) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let source = Source::of(draft, table);
        let columns: Option<Vec<_>> = self
            .tabular_metadata
            .as_ref()
            .filter(|attached| !attached.attachment.told_by_steps(table))
            .and_then(|attached| {
                attached
                    .attachment
                    .describe_schema(draft.document(), &self.document_session, table)
                    .ok()
            })
            .map(|schema| schema.columns().iter().map(|c| c.spec().clone()).collect());
        let given = &mut self.given_columns;
        // The answer of a file that is still being read comes too late.
        given.reading.remove(table);
        given.late.retain(|late| late != table);
        match columns {
            // Undo is back at what the file says.
            Some(columns) if given.find(table, &source, false) == Some(&columns) => {
                given.remove(table, &source, true);
            }
            Some(columns) => given.put(Given {
                table: table.clone(),
                source,
                columns: Ok(columns),
                by_user: true,
            }),
            None => given.remove(table, &source, true),
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(in crate::studio) fn reads_file_columns(&self) -> bool {
        !self.given_columns.reading.is_empty()
    }

    pub(super) fn nothing_was_given(&self) -> bool {
        self.given_columns
            .all
            .iter()
            .all(|given| given.columns.is_err())
    }

    pub(in crate::studio) fn file_columns_issue(
        &self,
        draft: &Draft,
        table: &Id,
        locale: Locale,
    ) -> Option<String> {
        let failed =
            |given: &&Given| !given.by_user && &given.table == table && given.columns.is_err();
        let mut candidates = self.given_columns.all.iter().filter(failed).peekable();
        candidates.peek()?;
        let source = Source::of(draft, table);
        let given = candidates.find(|given| given.source == source)?;
        let issue = given.columns.as_ref().err()?;
        let path = source.path.as_deref()?;
        let file = flowchart_node_output::file_name(path)?;
        let file = run_results::excerpt(file, false);
        let row = source
            .header
            .as_ref()
            .and_then(TableHeader::range_header_row);
        Some(format!("{file} · {}", issue.words(row, locale)))
    }

    fn columns_are_live(&self) -> bool {
        self.tabular_metadata
            .as_ref()
            .is_some_and(|attached| attached.pin.matches(self))
    }

    /// Make the given columns live for the present draft. Call this before a
    /// form or a list opens that needs them, never while one uses the live
    /// columns. The workflow and its history stay as they are.
    pub(in crate::studio) fn restore_columns(&mut self) {
        if self.looked.is_some() {
            return;
        }
        let late = std::mem::take(&mut self.given_columns.late);
        if self.columns_are_live() {
            for table in late {
                self.bring_up_to_date(&table);
            }
            return;
        }
        let mut tables: Vec<Id> = Vec::new();
        for given in &self.given_columns.all {
            if !tables.contains(&given.table) {
                tables.push(given.table.clone());
            }
        }
        let now: Vec<_> = tables
            .into_iter()
            .filter_map(|table| {
                let columns = self.given_now(&table)?.to_vec();
                Some((table, columns))
            })
            .collect();
        let (Some((first, _)), Some(pin)) = (now.first(), DraftPin::current(self)) else {
            return;
        };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        // What is left of another state keeps its place until it is dropped.
        self.tabular_metadata = None;
        let given = now.iter().map(|(table, all)| (table, all.as_slice()));
        let Some(attachment) = draft
            .workflow_draft_mut()
            .define_columns_again(&self.document_session, given)
        else {
            return;
        };
        // Every identity is new, so none of them is known yet.
        self.known_columns.0.extend(attachment.column_captions());
        self.tabular_metadata = Some(AttachedTabularMetadata {
            pin,
            lease: Rc::new(()),
            table: attachment.table(draft.document()).unwrap_or(first).clone(),
            attachment,
            native_definitions: Default::default(),
        });
    }

    /// Give one live table what its file says, or nothing if the file can no
    /// longer be read. The other tables stay as they are, also those that only
    /// the steps of the workflow tell.
    fn bring_up_to_date(&mut self, table: &Id) {
        let columns = self.given_now(table).map(<[_]>::to_vec);
        let (Some(draft), Some(attached)) =
            (self.document.editable(), self.tabular_metadata.as_mut())
        else {
            return;
        };
        let (document, session) = (draft.document(), &self.document_session);
        let told_by_steps = attached.attachment.told_by_steps(table);
        let schema = attached
            .attachment
            .describe_schema(document, session, table);
        let change = match (schema, columns) {
            (Err(_), Some(columns)) => SchemaChange::Define(columns),
            (Ok(schema), None) if !told_by_steps => SchemaChange::Retire {
                expected: schema.revision().clone(),
            },
            (_, None) => return,
            (Ok(schema), Some(columns)) => {
                let mut before: Vec<_> = schema.columns().iter().collect();
                let columns = columns.into_iter().map(|spec| {
                    let same = before
                        .iter()
                        .position(|column| column.spec().caption == spec.caption);
                    match same {
                        Some(at) => ColumnChange::Keep {
                            id: before.remove(at).id().clone(),
                            spec,
                        },
                        None => ColumnChange::New(spec),
                    }
                });
                SchemaChange::Replace {
                    columns: columns.collect(),
                    expected: schema.revision().clone(),
                }
            }
        };
        let changed = attached
            .attachment
            .change_described_schema(document, session, table, change);
        if changed.is_ok() {
            // The file has the names that the steps told, so it tells them now.
            attached.attachment.accept_recalled(document, table);
            attached.lease = Rc::new(());
            self.remember_columns();
        }
    }

    /// The form of this step was applied. If the user has chosen the file that
    /// the step names, now (`chosen`) or earlier in this session, read its
    /// column names the way the step does. A path that was only typed or that
    /// came with the workflow is never opened here.
    pub(in crate::studio) fn learn_file_columns(
        &mut self,
        step: &Id,
        chosen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.node(step)
        else {
            return;
        };
        let Some(table) = node.bindings().outputs.get("table").cloned() else {
            return;
        };
        let source = Source::of(draft, &table);
        let (Some(path), Some(header)) = (source.path.clone(), source.header.clone()) else {
            return;
        };
        let given = &mut self.given_columns;
        let fresh = chosen.as_ref() == Some(&path);
        if fresh {
            given.chosen.insert(path.clone());
        }
        if !given.chosen.contains(&path)
            || given.find(&table, &source, true).is_some()
            || !fresh && given.find(&table, &source, false).is_some()
        {
            return;
        }
        let stop = StopSignal::default();
        let control = Arc::new(stop.control());
        let token = Rc::new(());
        let reading = Reading {
            token: token.clone(),
            stop,
        };
        given.reading.insert(table.clone(), reading);
        let read = cx.background_spawn(async move {
            let deadline = Deadline::after(Duration::from_secs(30)).expect("valid fixed duration");
            header.read(path, control, deadline)
        });
        cx.spawn(async move |this, cx| {
            let names = read.await;
            let _ = this.update(cx, |studio, cx| {
                let reading = &mut studio.given_columns.reading;
                let own = |now: &Reading| Rc::ptr_eq(&now.token, &token);
                if reading.get(&table).is_some_and(own) {
                    reading.remove(&table);
                    studio.take_file_columns(table, source, names, cx);
                }
            });
        })
        .detach();
    }

    fn take_file_columns(
        &mut self,
        table: Id,
        source: Source,
        names: Result<Vec<String>, ReadError>,
        cx: &mut Context<Self>,
    ) {
        let text = |caption| ColumnSpec {
            caption,
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let columns = names.map_err(FileColumnsIssue::Read).and_then(|names| {
            if let Some(column) = long_column(names.iter().map(String::as_str)) {
                return Err(FileColumnsIssue::LongName(column));
            }
            let columns: Vec<_> = names.into_iter().map(text).collect();
            validate_schema_definition(&columns).map_err(|_| FileColumnsIssue::InvalidNames)?;
            Ok(columns)
        });
        self.given_columns.put(Given {
            table: table.clone(),
            source,
            columns,
            by_user: false,
        });
        self.given_columns.late.push(table);
        // An open form keeps the columns that it was opened with.
        if self.variables.is_none() && self.picker.as_ref().is_none_or(Picker::searching) {
            self.restore_columns();
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "given_test.rs"]
mod given_test;
