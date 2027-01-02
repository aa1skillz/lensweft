//! Native application-owned Define Columns for the exact live draft session.
//! No preview, external lease, or user-supplied ID can create or edit this
//! publisher. Its input is an explicit column definition, or the names that the
//! saved steps of the draft hold, which `recall_columns` takes in before.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::Context;
use lensweft_editor::workflow::column_identity::authoring_provider::{
    ColumnChange, ColumnId, ColumnSpec, MetadataError, SchemaChange, SchemaChangeOutcome,
    SchemaRevision, validate_schema_definition,
};
use lensweft_editor::{Id, Scalar, workflow::column_identity::definable_table};

use super::{AttachedTabularMetadata, DraftPin, Studio};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefineColumnsError {
    Busy,
    StaleDraft,
    UnsupportedSource,
    NoUndo,
    Provider(MetadataError),
}

enum SourcePin {
    Fresh(Option<Rc<()>>),
    Native(Rc<()>),
}

impl SourcePin {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Fresh(None), Self::Fresh(None)) => true,
            (Self::Fresh(Some(a)), Self::Fresh(Some(b))) | (Self::Native(a), Self::Native(b)) => {
                Rc::ptr_eq(a, b)
            }
            _ => false,
        }
    }
}

/// Exact modal-capture target. Its fields are private, and it confers no
/// authority on a new document, revision, attachment, table or schema.
pub struct DefineColumnsRequest {
    draft: DraftPin,
    visit: Rc<()>,
    table: Id,
    source: SourcePin,
    schema: Option<SchemaRevision>,
}

type Columns = Vec<(ColumnId, ColumnSpec)>;

pub struct DefineColumnsSeed {
    pub request: DefineColumnsRequest,
    pub revision: Option<SchemaRevision>,
    pub columns: Columns,
    pub can_undo: bool,
}

#[derive(Default)]
pub(super) struct NativeDefinitions {
    last: Option<SchemaUndo>,
}

struct SchemaUndo {
    table: Id,
    applied: SchemaRevision,
    previous: Option<Columns>,
    /// The names were those that the steps of the workflow tell.
    told: bool,
}

impl Studio {
    /// Capture existing app-owned metadata, or a vacant definition. Opening
    /// and declining the panel does not reserve an issuer or any identifiers.
    pub(in crate::studio) fn begin_define_columns(
        &self,
        table: &Id,
    ) -> Result<DefineColumnsSeed, DefineColumnsError> {
        use DefineColumnsError as E;
        // The Variables modal itself is the deliberate owner of this edit.
        if self.file_busy
            || self.open_file_request.is_some()
            || !self.shows_step_form() && self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.test_panel.is_some()
            || self.binding_lens.is_some()
        {
            return Err(E::Busy);
        }
        let visit = self.define_columns_visit().ok_or(E::StaleDraft)?;
        let draft = DraftPin::current(self).ok_or(E::StaleDraft)?;
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        if !definable_table(document, table) {
            return Err(E::UnsupportedSource);
        }

        let (source, revision, columns, can_undo) = match self.tabular_metadata.as_ref() {
            Some(attached) if attached.pin.matches(self) => {
                let native = &attached.native_definitions;
                let (revision, columns) = match attached.attachment.describe_schema(
                    document,
                    &self.document_session,
                    table,
                ) {
                    Ok(schema) => (
                        Some(schema.revision().clone()),
                        schema
                            .columns()
                            .iter()
                            .map(|column| (column.id().clone(), column.spec().clone()))
                            .collect(),
                    ),
                    // A valid declaration without a definition can be defined
                    // by this same publisher, but is not a Sort proof source.
                    Err(MetadataError::SchemaUnavailable) => (None, Vec::new()),
                    Err(error) => return Err(E::Provider(error)),
                };
                let can_undo = native.last.as_ref().is_some_and(|entry| {
                    &entry.table == table && revision.as_ref() == Some(&entry.applied)
                });
                (
                    SourcePin::Native(Rc::clone(&attached.lease)),
                    revision,
                    columns,
                    can_undo,
                )
            }
            // Do not revive a provider from an older workflow revision.
            // Explicit fresh Apply may replace a stale attachment only if it
            // is the exact one observed when opening this current draft.
            Some(stale) => (
                SourcePin::Fresh(Some(Rc::clone(&stale.lease))),
                None,
                Vec::new(),
                false,
            ),
            None => (SourcePin::Fresh(None), None, Vec::new(), false),
        };

        Ok(DefineColumnsSeed {
            request: DefineColumnsRequest {
                draft,
                visit,
                table: table.clone(),
                source,
                schema: revision.clone(),
            },
            revision,
            columns,
            can_undo,
        })
    }

    fn recheck_define_columns(
        &self,
        request: &DefineColumnsRequest,
    ) -> Result<DefineColumnsSeed, DefineColumnsError> {
        use DefineColumnsError as E;
        if !request.draft.matches(self) || !self.define_columns_request_is_current(request) {
            return Err(E::StaleDraft);
        }
        let current = self.begin_define_columns(&request.table)?;
        if !Rc::ptr_eq(&request.visit, &current.request.visit)
            || !request.source.matches(&current.request.source)
            || request.schema != current.request.schema
        {
            return Err(E::StaleDraft);
        }
        Ok(current)
    }

    /// Apply exactly the explicitly staged Define or Replace in one provider
    /// transaction. No workflow edit, save, data access or execution occurs.
    pub(in crate::studio) fn apply_define_columns(
        &mut self,
        request: &DefineColumnsRequest,
        change: SchemaChange,
        cx: &mut Context<Self>,
    ) -> Result<(), DefineColumnsError> {
        use DefineColumnsError as E;
        let current = self.recheck_define_columns(request)?;
        match (&current.revision, &change) {
            (None, SchemaChange::Define(_)) => {}
            (Some(revision), SchemaChange::Replace { expected, .. }) if revision == expected => {}
            // Retirement is an internal Undo operation, not an Apply mode.
            _ => return Err(E::StaleDraft),
        }
        let previous = current.revision.map(|_| current.columns);
        let native = matches!(&request.source, SourcePin::Native(_));
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        let session = &self.document_session;
        if native {
            let active = self.tabular_metadata.as_mut().ok_or(E::StaleDraft)?;
            let history = &mut active.native_definitions;
            let told = active.attachment.told_by_steps(&request.table);
            match active
                .attachment
                .change_described_schema(document, session, &request.table, change)
                .map_err(E::Provider)?
            {
                SchemaChangeOutcome::Defined { revision, .. }
                | SchemaChangeOutcome::Changed { revision, .. } => {
                    // The Editor also revokes its Sort visits. Rotate this
                    // native paint receipt only after publication succeeds.
                    active.lease = Rc::new(());
                    history.last = Some(SchemaUndo {
                        table: request.table.clone(),
                        applied: revision,
                        previous,
                        told,
                    });
                }
                SchemaChangeOutcome::Unchanged { .. } => return Ok(()),
                SchemaChangeOutcome::Retired { .. } => {
                    unreachable!("Apply cannot retire a definition")
                }
            }
        } else {
            let SchemaChange::Define(columns) = change else {
                return Err(E::StaleDraft);
            };
            // Refused edits must not drop custody, even of an older receipt.
            validate_schema_definition(&columns).map_err(E::Provider)?;
            if let SourcePin::Fresh(Some(observed)) = &request.source {
                if !self.tabular_metadata.as_ref().is_some_and(|attached| {
                    Rc::ptr_eq(observed, &attached.lease) && !attached.pin.matches(self)
                }) {
                    return Err(E::StaleDraft);
                }
                // Studio can retire a pin without changing the Editor revision
                // (for example, rotating the Flowchart). The lower occupancy
                // is weak but remains live until this exact dead owner drops.
                self.tabular_metadata = None;
            }
            let workflow = self
                .document
                .editable_mut()
                .ok_or(E::StaleDraft)?
                .workflow_draft_mut();
            let staged = workflow
                .stage_native_sort_define(session, &request.table, columns)
                .map_err(E::Provider)?;
            let (attachment, outcome) = workflow
                .apply_native_sort_define(session, staged)
                .map_err(E::Provider)?;
            let SchemaChangeOutcome::Defined { revision, .. } = outcome else {
                unreachable!("first Apply must define a new schema");
            };
            self.tabular_metadata = Some(AttachedTabularMetadata {
                pin: current.request.draft,
                lease: Rc::new(()),
                table: request.table.clone(),
                attachment,
                native_definitions: NativeDefinitions {
                    last: Some(SchemaUndo {
                        table: request.table.clone(),
                        applied: revision,
                        previous: None,
                        told: false,
                    }),
                },
            });
        }
        self.keep_definition(&request.table);
        self.remember_columns();
        cx.notify();
        Ok(())
    }

    /// Apply without a change: the user takes the names of the workflow.
    pub(in crate::studio) fn accept_define_columns(&mut self, request: &DefineColumnsRequest) {
        if self.recheck_define_columns(request).is_err() {
            return;
        }
        self.looked = None;
        if let Some(draft) = self.document.editable()
            && let Some(attached) = self.tabular_metadata.as_mut()
            && attached.attachment.told_by_steps(&request.table)
        {
            attached
                .attachment
                .accept_recalled(draft.document(), &request.table);
            attached.lease = Rc::new(());
        }
        self.keep_definition(&request.table);
    }

    /// Undo the most recent schema edit for this current table/session.
    /// Restore column definitions, not provider state: a deleted identity never
    /// comes back and a restored schema structure has a fresh revision.
    pub(in crate::studio) fn undo_define_columns(
        &mut self,
        request: &DefineColumnsRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), DefineColumnsError> {
        use DefineColumnsError as E;
        let current = self.recheck_define_columns(request)?;
        if !current.can_undo {
            return Err(E::NoUndo);
        }
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        let active = self.tabular_metadata.as_mut().ok_or(E::StaleDraft)?;
        let history = &mut active.native_definitions;
        let previous = history.last.as_ref().ok_or(E::NoUndo)?;
        let expected = previous.applied.clone();
        let told = previous.told;
        let change = match &previous.previous {
            None => SchemaChange::Retire { expected },
            Some(previous) => {
                let live = current
                    .columns
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect::<HashSet<_>>();
                let columns = previous
                    .iter()
                    .map(|(id, spec)| {
                        if live.contains(id) {
                            ColumnChange::Keep {
                                id: id.clone(),
                                spec: spec.clone(),
                            }
                        } else {
                            ColumnChange::New(spec.clone())
                        }
                    })
                    .collect();
                SchemaChange::Replace { expected, columns }
            }
        };
        match active
            .attachment
            .change_described_schema(document, &self.document_session, &request.table, change)
            .map_err(E::Provider)?
        {
            SchemaChangeOutcome::Retired { .. } => {
                // Retiring one definition must not retire its siblings, or
                // retarget Sort to a sibling. Release only an empty publisher.
                if document.variables().iter().any(|variable| {
                    variable.ty == Scalar::DataTable
                        && active
                            .attachment
                            .describe_schema(document, &self.document_session, &variable.id)
                            .is_ok()
                }) {
                    active.lease = Rc::new(());
                    history.last = None;
                } else {
                    self.tabular_metadata = None;
                }
            }
            SchemaChangeOutcome::Changed { .. } => {
                // Restoring visible columns must not restore an earlier lease.
                active.lease = Rc::new(());
                history.last = None;
            }
            SchemaChangeOutcome::Unchanged { .. } => history.last = None,
            SchemaChangeOutcome::Defined { .. } => unreachable!("Undo never defines"),
        }
        if let Some(active) = self.tabular_metadata.as_mut().filter(|_| told) {
            active.attachment.restore_recalled(document, &request.table);
        }
        self.keep_definition(&request.table);
        self.remember_columns();
        cx.notify();
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod native_lease_tests {
    use super::*;
    use crate::catalog::Locale;
    use crate::model::{Document, Draft};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    #[gpui::test]
    fn native_schema_installation_lease_retires_only_after_published_changes(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = br#"{
            "schema_version":1,"workflow_id":"lease_fixture","name":"Input table",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[
                {"id":"table","name":"Input table","type":"DataTable","scope":"input"},
                {"id":"other","name":"Input table","type":"DataTable","scope":"input"}
            ]
        }"#;
        let table = Id::new("table").unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        for (locale, retire_first_definition) in [(Locale::En, false), (Locale::Vi, true)] {
            let OpenedWorkflow::Editable(decoded) = decode(wire).unwrap() else {
                panic!("valid synthetic Input table");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(size(px(960.), px(680.)));
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(decoded))),
                    "fixture",
                    w,
                    app,
                );
                w.activate_window();
                s.open_variables(w, app);
                s.document.editable().unwrap().workflow_bytes()
            });
            test.simulate_keystrokes("alt-i");
            settle(test);

            let receipt = |test: &mut VisualTestContext| {
                studio.read_with(test, |s, _| {
                    let seed = s.begin_define_columns(&table).unwrap();
                    let attached = s.tabular_metadata.as_ref().unwrap();
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.workflow_bytes(), before);
                    assert_eq!(draft.editor().undo_depth(), 0);
                    (Rc::clone(&attached.lease), seed.revision, seed.columns)
                })
            };
            click(test, "define-columns-table");
            for _ in 0..2 {
                click(test, "schema-add");
                test.simulate_input("Same caption");
                settle(test);
            }
            click(test, "schema-apply");
            let (installed, revision, columns) = receipt(test);
            assert!(revision.is_some() && columns.len() == 2);
            assert_ne!(columns[0].0, columns[1].0);
            // Opening a sibling's descriptive form does not change the
            // current publisher, origin schema, or workflow bytes.
            click(test, "define-columns-other");
            assert!(test.debug_bounds("define-columns-dialog").is_some());
            click(test, "schema-cancel");
            let (same_owner, same_revision, same_columns) = receipt(test);
            assert!(Rc::ptr_eq(&same_owner, &installed));
            assert_eq!(
                (same_revision, same_columns),
                (revision.clone(), columns.clone())
            );

            assert!(
                columns
                    .iter()
                    .all(|(_, column)| column.caption == "Same caption")
            );

            if retire_first_definition {
                click(test, "define-columns-table");
                click(test, "schema-undo");
                studio.read_with(test, |s, _| {
                    let seed = s.begin_define_columns(&table).unwrap();
                    assert!(seed.revision.is_none() && seed.columns.is_empty());
                    assert!(
                        s.tabular_metadata.is_none(),
                        "RETIRED_NATIVE_SCHEMA_RETAINS_INSTALLED_ISSUER"
                    );
                });
                // Same table, same caption, but a fresh deliberate Define
                // must use the released vacancy and issue new identities.
                click(test, "define-columns-table");
                click(test, "schema-add");
                test.simulate_input("Same caption");
                click(test, "schema-apply");
                let (lease, redefined, rows) = receipt(test);
                assert!(redefined.is_some() && redefined != revision);
                assert_eq!(rows.len(), 1);
                assert!(columns.iter().all(|(id, _)| id != &rows[0].0));
                assert!(
                    !Rc::ptr_eq(&installed, &lease),
                    "SCHEMA_ATTACHMENT_LEASE_REUSED_AFTER_RETIRE"
                );
                continue;
            }

            click(test, "define-columns-table");
            click(test, "schema-apply"); // Unchanged UI proposal.
            let (unchanged, same_revision, same_columns) = receipt(test);
            assert!(Rc::ptr_eq(&installed, &unchanged));
            assert_eq!(
                (same_revision, same_columns),
                (revision.clone(), columns.clone())
            );

            click(test, "define-columns-table");
            test.simulate_keystrokes("ctrl-a backspace");
            settle(test);
            click(test, "schema-apply"); // A blank caption is refused.
            assert!(test.debug_bounds("define-columns-dialog").is_some());
            let (refused, same_revision, same_columns) = receipt(test);
            assert!(Rc::ptr_eq(&installed, &refused));
            assert_eq!(
                (same_revision, same_columns),
                (revision.clone(), columns.clone())
            );
            click(test, "schema-cancel");

            click(test, "define-columns-table");
            click(test, "schema-nullable");
            click(test, "schema-apply");
            let (replaced, changed, edited_columns) = receipt(test);
            let mut expected = columns.clone();
            expected[0].1.nullable = !expected[0].1.nullable;
            assert_eq!(edited_columns, expected);
            assert_ne!(changed, revision);
            assert!(
                !Rc::ptr_eq(&installed, &replaced),
                "SCHEMA_ATTACHMENT_LEASE_REUSED_AFTER_REPLACE"
            );

            click(test, "define-columns-table");
            click(test, "schema-undo");
            let (restored, undo_revision, undo_columns) = receipt(test);
            assert_eq!(undo_columns, columns);
            assert_ne!(undo_revision, changed);
            assert_ne!(undo_revision, revision);
            assert!(
                !Rc::ptr_eq(&restored, &replaced) && !Rc::ptr_eq(&restored, &installed),
                "SCHEMA_ATTACHMENT_LEASE_REUSED_AFTER_UNDO"
            );

            test.simulate_keystrokes("escape");
            settle(test);
            studio.update_in(test, |s, w, app| {
                assert!(s.variables.is_none());
                assert!(s.layout_trigger.is_rendered(w));
                w.focus(&s.layout_trigger, app);
            });
            test.simulate_keystrokes("down home down down down down down down enter");
            settle(test);
            let rotated = studio.update_in(test, |s, w, app| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document().revision(), 7);
                assert_eq!(
                    draft.editor().orientation(),
                    lensweft_editor::Orientation::Horizontal
                );
                assert_eq!(draft.editor().undo_depth(), 0);
                assert!(!s.tabular_metadata.as_ref().unwrap().pin.matches(s));
                let rotated = draft.workflow_bytes();
                assert_ne!(rotated, before);
                s.open_variables(w, app);
                // The layout changed, and the user does not define them again.
                let given = s.begin_define_columns(&table).unwrap().columns;
                let specs = |all: &Columns| all.iter().map(|c| c.1.clone()).collect::<Vec<_>>();
                assert_eq!(specs(&given), specs(&columns));
                let attached = s.tabular_metadata.as_ref().unwrap();
                assert!(attached.pin.matches(s) && !Rc::ptr_eq(&restored, &attached.lease));
                rotated
            });
            test.simulate_keystrokes("alt-i");
            settle(test);
            click(test, "define-columns-table");
            click(test, "schema-column-0");
            test.simulate_keystrokes("enter");
            test.simulate_keystrokes("ctrl-a backspace");
            settle(test);
            test.simulate_input("Replacement after layout change");
            settle(test);
            click(test, "schema-apply");
            assert!(
                test.debug_bounds("define-columns-dialog").is_none(),
                "DEAD_APP_SCHEMA_OWNER_BLOCKED_EXPLICIT_FRESH_DEFINE"
            );
            studio.read_with(test, |s, _| {
                let seed = s.begin_define_columns(&table).unwrap();
                let attachment = s.tabular_metadata.as_ref().unwrap();
                assert!(attachment.pin.matches(s) && !Rc::ptr_eq(&restored, &attachment.lease));
                assert_ne!(seed.revision, undo_revision);
                assert_eq!(seed.columns[0].1.caption, "Replacement after layout change");
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), rotated);
                assert_eq!(draft.document().revision(), 7);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }
}
