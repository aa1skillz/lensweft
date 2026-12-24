//! What the forms with one table that comes in have in common: its live
//! columns, the right to use them in one edit, and how a column is chosen.
use super::*;
use crate::ui::parts::Parts;
use lensweft_editor::workflow::{
    column_identity::authoring_provider::{TypedTableLease, TypedTableVisit},
    typed_table::{
        CellCompare, MatchingRows, RuleMatch, RuleOperator, TypedCondition, TypedRule,
        TypedTableConfig,
    },
};
use rules::readings;
use tabular_authoring::AttachedTabularMetadata;
use view::{Choices, Pick};

/// The table that comes in, its live columns and the right to use them once.
pub(super) struct OneTable {
    pub(super) source: String,
    pub(super) columns: Vec<Column>,
    pub(super) visit: TypedTableVisit,
    pub(super) lease: TypedTableLease,
}

/// A column that the user chose, or one that is saved.
#[derive(Default)]
pub(super) struct Chosen {
    /// None until the user chose one.
    pub(super) column: Option<ColumnRef>,
    /// Said of a column that is not among those of the table.
    pub(super) missing: Option<String>,
}

impl Chosen {
    pub(super) fn set(&mut self, column: &Column) {
        self.column = Some(column.reference.clone());
        self.missing = None;
    }

    /// The column, if the table has it.
    pub(super) fn live(&self, table: &OneTable) -> Option<ColumnRef> {
        let live = Column::find(&table.columns, self.column.as_ref());
        live.and(self.column.clone())
    }
}

impl OneTable {
    pub(super) fn holds(
        &self,
        attached: &AttachedTabularMetadata,
        draft: &WorkflowDraft,
        session: &Rc<()>,
    ) -> bool {
        let known = &attached.attachment;
        known
            .typed_table_schema(draft, session, &self.visit, &self.lease)
            .is_ok()
    }

    pub(super) fn retire(&self, attached: &mut AttachedTabularMetadata) {
        attached.attachment.revoke_typed_table_visit(&self.visit);
    }

    /// A Filter that every row passes, to see them before the step is set.
    pub(super) fn every_row(&self) -> Option<TypedTableConfig> {
        let column = self.columns.first()?;
        let rule = |operator| TypedRule {
            column: column.reference.clone(),
            compare: readings(column.kind)[0],
            operator,
            values: Vec::new(),
        };
        Some(TypedTableConfig::Filter(TypedCondition {
            rule_match: RuleMatch::Any,
            rows: MatchingRows::Keep,
            rules: vec![rule(RuleOperator::IsEmpty), rule(RuleOperator::IsNotEmpty)],
        }))
    }
}

/// A list of one item, and how it is told apart from the others of the form.
pub(super) struct ItemField<'a> {
    pub(super) place: Open,
    pub(super) id: SharedString,
    pub(super) label: SharedString,
    pub(super) focus: &'a FocusHandle,
}

impl Studio {
    /// The table that this offer is about.
    pub(super) fn offered_table(&mut self, offer: &Offer) -> Option<OneTable> {
        let draft = self.document.editable()?;
        let source = predicate_picker::source_caption(draft, &offer.table)?;
        let draft = draft.workflow_draft();
        let attached = self.tabular_metadata.as_mut()?;
        let session = &self.document_session;
        let known = &mut attached.attachment;
        let visit = known
            .begin_typed_table_visit(draft, session, &offer.table)
            .ok()?;
        let lease = known.typed_table_lease(draft, session, &visit).ok()?;
        let schema = known
            .typed_table_schema(draft, session, &visit, &lease)
            .ok()?;
        let columns = schema.typed_column_choices().ok()?;
        let columns = Column::all(&columns);
        Some(OneTable {
            source,
            columns,
            visit,
            lease,
        })
    }

    /// The columns of a saved step. One that is not there any more keeps its
    /// old name, and nothing else is put in its place.
    pub(super) fn saved_choices(
        &self,
        table: &OneTable,
        saved: Vec<ColumnRef>,
        locale: Locale,
    ) -> Vec<Chosen> {
        let (columns, ambiguous) = self.present_columns(saved);
        let found = columns.into_iter().map(|column| Chosen {
            missing: Column::find(&table.columns, Some(&column))
                .is_none()
                .then(|| column_label(&[], &ambiguous, &column, locale)),
            column: Some(column),
        });
        found.collect()
    }

    /// A field with the columns of the table that have one of these kinds.
    pub(super) fn column_field(
        &self,
        form: &TableForm,
        (table, chosen, offers): (&OneTable, &Chosen, impl Fn(Scalar) -> bool),
        field: ItemField<'_>,
        parts: Parts<'static>,
        pick: Pick,
        cx: &Context<Self>,
    ) -> Div {
        let at = Column::find(&table.columns, chosen.column.as_ref());
        let words = match (at, &chosen.missing) {
            (Some(at), _) => table.columns[at].label.clone().into(),
            (None, Some(missing)) => missing.clone().into(),
            (None, None) => SharedString::from(form.place.locale.label(CHOOSE_COLUMN)),
        };
        let offered = table.columns.iter().enumerate();
        let offered: Vec<_> = offered.filter(|(_, c)| offers(c.kind)).collect();
        let names = offered.iter().map(|(_, c)| c.label.clone().into());
        let choices = Choices {
            place: field.place,
            id: field.id,
            label: field.label,
            words,
            chosen: offered.iter().position(|(place, _)| Some(*place) == at),
            items: names.collect(),
        };
        let list = self.choice(form, choices, field.focus, parts, pick, cx);
        div().flex_1().min_w_0().child(list)
    }

    /// A field with the ways to read the cells of the chosen column.
    pub(super) fn reading_field(
        &self,
        form: &TableForm,
        (ways, now): (Vec<CellCompare>, CellCompare),
        field: ItemField<'_>,
        parts: Parts<'static>,
        set: impl Fn(&mut TableForm, CellCompare, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let words = |way: &CellCompare| rules::reading_words(*way, locale).into();
        let choices = Choices {
            place: field.place,
            id: field.id,
            label: field.label,
            words: words(&now),
            chosen: ways.iter().position(|way| *way == now),
            items: ways.iter().map(words).collect(),
        };
        let pick: Pick = Rc::new(move |form, at, _, cx| {
            if let Some(way) = ways.get(at) {
                set(form, *way, cx);
            }
        });
        let list = self.choice(form, choices, field.focus, parts, pick, cx);
        div().w(px(164.)).flex_none().child(list)
    }
}
