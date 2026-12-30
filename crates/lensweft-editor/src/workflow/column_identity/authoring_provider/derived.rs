//! Columns of the tables that saved table steps write.
//!
//! A table step fixes the columns of its result: Filter keeps them, Group
//! keeps its keys and adds the count. Deriving them from the live source
//! schema lets the next step be authored on the result without typing the
//! same definition again. No row is read and nothing is written to the draft.
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use super::{
    recalled::Place, AuthoringMetadataProvider, ColumnChange, ColumnId, ColumnMetadata, ColumnSpec,
    NativeSortSchemaAttachment, SchemaChangeOutcome, SchemaId, SchemaRevision, TableMetadata,
    MAX_COLUMNS,
};
use crate::workflow::{
    column_identity::{
        saved::{grouping_options, join_options},
        ColumnRef,
    },
    deduplicate_binding as dedup,
    group_join::{group, join},
    predicate, sort_binding,
    typed_join::{is_compare, is_typed_join, saved_compare, saved_typed_join, RowsAlone},
    typed_table::{
        is_typed_table, saved_typed_table, Calculation, ColumnValue, OtherColumns,
        TypedTableConfig, Work,
    },
};
use crate::{Action, CatalogAction, Id, Input, Node, Scalar, WorkflowDocument};
use lensweft_catalog::{DATA_LOOKUP_ID, DATA_MAP_COLUMNS_ID};

/// What an unmatched Join row says about itself.
const DIAGNOSTIC: [&str; 3] = ["side", "row_id", "reason"];

/// Whether this step's results take their columns from its source tables.
pub(in crate::workflow::column_identity) fn is_table_step(node: &CatalogAction) -> bool {
    // Lookup gives a text, so its result has no columns.
    (is_typed_table(node.id, node.version) && node.id != DATA_LOOKUP_ID)
        || is_typed_join(node.id, node.version)
        || is_compare(node.id, node.version)
        || matches!(
            (node.id, node.version),
            (
                predicate::FILTER_ID
                    | sort_binding::SORT_ID
                    | predicate::VALIDATE_ID
                    | dedup::ID
                    | group::ID
                    | join::ID,
                1
            )
        )
}

pub(super) fn text(caption: &str) -> ColumnSpec {
    ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

pub(super) fn reference(
    provider: &AuthoringMetadataProvider,
    table: &Id,
    schema: &TableMetadata,
    column: &ColumnMetadata,
) -> Option<ColumnRef> {
    ColumnRef::new(
        table.clone(),
        provider.provider_id().as_str().into(),
        schema.id().as_str().into(),
        schema.revision().as_str().into(),
        column.saved_id(),
    )
    .ok()
}

pub(super) fn variable<'a>(node: &'a CatalogAction, key: &str) -> Option<&'a Id> {
    match node.bindings.inputs.get(key)? {
        Input::Variable(id) => Some(id),
        _ => None,
    }
}

/// Where a column of a table was first made, and which Joins have added it
/// from their right table since. A Join adds a column once: one that it added
/// before keeps its origin, so a table that is replaced by its own Join does
/// not grow.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Origin {
    root: Root,
    joins: Vec<Id>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Root {
    /// A column of a definition, or of a table that only the steps name.
    Defined(Id, ColumnId),
    /// The nth column of this name that the steps name in a result.
    Learned(Id, String, usize),
    /// The count of a Group, or what a Join says of a row it leaves over.
    Step(Id, String),
}

#[derive(Clone, PartialEq)]
pub(super) struct Column {
    origin: Rc<Origin>,
    pub(super) spec: ColumnSpec,
}

impl Column {
    fn new(root: Root, spec: ColumnSpec) -> Self {
        let joins = Vec::new();
        let origin = Rc::new(Origin { root, joins });
        Self { origin, spec }
    }

    pub(super) fn learned(table: &Id, name: &str, nth: usize) -> Self {
        Self::new(Root::Learned(table.clone(), name.into(), nth), text(name))
    }

    pub(super) fn is_learned(&self) -> bool {
        matches!(self.origin.root, Root::Learned(..))
    }

    fn added_by(&self, join: &Id) -> Self {
        let mut added = self.clone();
        if !self.origin.joins.contains(join) {
            Rc::make_mut(&mut added.origin).joins.push(join.clone());
        }
        added
    }
}

fn defined(table: &Id, columns: &[ColumnMetadata]) -> Vec<Column> {
    columns
        .iter()
        .map(|c| {
            Column::new(
                Root::Defined(table.clone(), c.id().clone()),
                c.spec().clone(),
            )
        })
        .collect()
}

/// One saved catalog step.
#[derive(Clone, Copy)]
pub(super) struct Step<'a> {
    pub(super) id: &'a Id,
    pub(super) node: &'a CatalogAction,
}

/// All of them in document order.
pub(super) fn steps<'a>(nodes: Vec<&'a Node>, found: &mut Vec<Step<'a>>) {
    for node in nodes {
        if let Node::Action {
            id,
            action: Action::Catalog(action),
        } = node
        {
            found.push(Step { id, node: action });
        }
        steps(node.children().collect(), found);
    }
}

/// Why a table has the columns that are known. A table that the user defined
/// has no such entry.
#[derive(Clone)]
pub(super) struct Follows {
    /// A table step writes it. Otherwise the learned names are all there is.
    pub(super) result: bool,
    /// The table can have more columns.
    pub(super) open: bool,
    /// A name comes from a saved step and not from a definition.
    pub(super) told: bool,
    /// The origins of the live columns of a result, in the same order.
    origins: Vec<Rc<Origin>>,
    /// What the user had said about this table before a table step wrote it.
    before: Vec<ColumnMetadata>,
}

impl Follows {
    pub(super) const WORKFLOW: Self = Self {
        result: false,
        open: true,
        told: true,
        origins: Vec::new(),
        before: Vec::new(),
    };
}

/// What is known about one table while the results are worked out.
#[derive(Clone, PartialEq)]
struct Known {
    columns: Vec<Column>,
    open: bool,
    told: bool,
    /// Only the user knows this result. It stays as it is.
    kept: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Every source is final.
    Final,
    /// Tables that feed each other. A source that is not known yet is passed
    /// over, and learned names wait until the flag is set.
    Loop { learned: bool },
    /// The same tables at the end: what is unknown now stays so.
    Closing,
}

/// Works out every result from nothing but the document, the definitions and
/// the learned names. The live results only lend their column identities.
struct Results<'a> {
    owner: &'a NativeSortSchemaAttachment,
    /// The steps that write a table, and by which of their outputs.
    writers: HashMap<&'a Id, Vec<(Step<'a>, &'a str)>>,
    /// Tables that another step writes. Nothing is known about its columns.
    foreign: HashSet<&'a Id>,
    /// These never come to rest, so their steps do not tell their columns.
    restless: HashSet<&'a Id>,
    known: HashMap<Id, Known>,
}

fn sources(node: &CatalogAction) -> impl Iterator<Item = &Id> + '_ {
    ["table", "left", "right"]
        .into_iter()
        .filter_map(move |key| variable(node, key))
}

impl<'a> Results<'a> {
    fn new(owner: &'a NativeSortSchemaAttachment, nodes: &[Step<'a>]) -> Self {
        let mut writers: HashMap<_, Vec<_>> = HashMap::new();
        let mut foreign = HashSet::new();
        for step in nodes {
            for (key, output) in &step.node.bindings.outputs {
                if is_table_step(step.node) {
                    writers
                        .entry(output)
                        .or_default()
                        .push((*step, key.as_ref()));
                } else {
                    foreign.insert(output);
                }
            }
        }
        let tables = owner.authority.issuer.tables.iter();
        let known = tables
            .filter(|(table, _)| !writers.contains_key(*table))
            .map(|(table, schema)| {
                let follows = owner.follows.get(table);
                let known = Known {
                    columns: defined(table, schema.columns()),
                    open: follows.is_some_and(|f| f.open),
                    told: follows.is_some_and(|f| f.told),
                    kept: false,
                };
                (table.clone(), known)
            })
            .collect();
        Self {
            owner,
            writers,
            foreign,
            restless: HashSet::new(),
            known,
        }
    }

    fn sources_of(&self, table: &Id) -> impl Iterator<Item = &'a Id> + '_ {
        let nodes = self.writers.get(table).into_iter().flatten().copied();
        nodes.flat_map(|(step, _)| sources(step.node))
    }

    /// A table is worked out after its sources. Where tables feed each other,
    /// they are worked out together.
    fn work_out(&mut self, order: &[&'a Id]) {
        let mut open: Vec<_> = order.to_vec();
        while !open.is_empty() {
            let left: HashSet<_> = open.iter().copied().collect();
            let ready: Vec<_> = open
                .iter()
                .copied()
                .filter(|table| !self.sources_of(table).any(|source| left.contains(source)))
                .collect();
            let together = ready.is_empty().then(|| self.first_loop(&open, &left));
            for table in &ready {
                self.set(table, self.table(table, Stage::Final));
            }
            if let Some(tables) = &together {
                self.work_out_loop(tables);
            }
            let done: HashSet<_> = ready.iter().chain(together.iter().flatten()).collect();
            open.retain(|table| !done.contains(table));
        }
    }

    /// Tables that all feed each other and take nothing from another table
    /// that is still open. In document order.
    fn first_loop(&self, open: &[&'a Id], left: &HashSet<&'a Id>) -> Vec<&'a Id> {
        let above = |table: &'a Id| {
            let mut found = HashSet::new();
            let mut next = vec![table];
            while let Some(table) = next.pop() {
                let sources = self.sources_of(table).filter(|s| left.contains(s));
                next.extend(sources.filter(|source| found.insert(*source)));
            }
            found
        };
        let mut found = above(open[0]);
        // Each step goes up to a smaller set, so this ends.
        while let Some(higher) = found
            .iter()
            .map(|table| above(table))
            .find(|higher| higher.len() < found.len())
        {
            found = higher;
        }
        let tables = open.iter().copied();
        tables.filter(|table| found.contains(table)).collect()
    }

    fn work_out_loop(&mut self, tables: &[&'a Id]) {
        while !self.comes_to_rest(tables) {}
    }

    /// First what the steps say, then the learned names one table after the
    /// other, so that no name is added that a step brings anyway.
    fn comes_to_rest(&mut self, tables: &[&'a Id]) -> bool {
        for table in tables {
            self.known.remove(*table);
        }
        for learned in 0..=tables.len() + 1 {
            let mut seen = Vec::new();
            loop {
                let mut changed = Vec::new();
                for (place, table) in tables.iter().enumerate() {
                    let stage = if learned > tables.len() {
                        Stage::Closing
                    } else {
                        let learned = place < learned;
                        Stage::Loop { learned }
                    };
                    let now = self.table(table, stage);
                    if self.known.get(*table) != now.as_ref() {
                        changed.push(*table);
                        self.set(table, now);
                    }
                }
                if changed.is_empty() {
                    break;
                }
                // Origins are finite, so either this ends or a state returns.
                let state: Vec<_> = tables.iter().map(|t| self.known.get(*t).cloned()).collect();
                if seen.contains(&state) {
                    // Each table is added at most once, so this ends too.
                    let before = self.restless.len();
                    self.restless.extend(changed);
                    return self.restless.len() == before;
                }
                seen.push(state);
            }
        }
        true
    }

    fn set(&mut self, table: &Id, known: Option<Known>) {
        match known {
            Some(known) => self.known.insert(table.clone(), known),
            None => self.known.remove(table),
        };
    }

    /// What the steps that write this table tell about it.
    fn table(&self, table: &Id, stage: Stage) -> Option<Known> {
        let read = self.foreign.contains(table);
        let (mut open, mut told) = (read, false);
        let mut unknown = self.restless.contains(table);
        let mut found: Option<Vec<Column>> = None;
        for (step, output) in &self.writers[table] {
            let node = step.node;
            // The rows that a Join leaves over have columns of their own.
            let alone = node.id == join::ID && *output != "table";
            let typed = is_typed_join(node.id, node.version);
            let diagnostic = alone && !typed;
            if !diagnostic {
                // The rows without a partner have only the columns of the left
                // table.
                let known = || {
                    let sources = sources(node).take(if alone { 1 } else { 2 });
                    sources.filter_map(|source| self.known.get(source))
                };
                // The step itself says all columns of a Group and of a list, and
                // those that a Join adds when they are chosen.
                let chosen = saved_typed_join(node).is_some_and(|join| join.columns.is_some());
                let unsaid = if chosen { 1 } else { 2 };
                let listed = is_compare(node.id, node.version)
                    || matches!(saved_typed_table(node),
                    Some(TypedTableConfig::Columns(list)) if list.others == OtherColumns::LeaveOut);
                open |=
                    node.id != group::ID && !listed && known().take(unsaid).any(|known| known.open);
                told |= known().any(|known| known.told);
            }
            match (self.written(step, alone, stage), &found) {
                (None, _) => unknown |= !matches!(stage, Stage::Loop { .. }),
                (Some(columns), None) => found = Some(columns),
                (Some(columns), Some(earlier)) => {
                    unknown |= !columns
                        .iter()
                        .map(|c| &c.spec)
                        .eq(earlier.iter().map(|c| &c.spec));
                }
            }
        }
        let before = self.before(table);
        let mut columns = match found {
            Some(columns) if !unknown => columns,
            _ if !before.is_empty() => {
                // The user has told what no step does.
                return Some(Known {
                    columns: defined(table, before),
                    open: false,
                    told: false,
                    kept: true,
                });
            }
            _ => {
                (open, told) = (true, false);
                Vec::new()
            }
        };
        if read && stage != Stage::Final {
            // The file still brings what the user said before a step put the
            // result back into this table.
            let brings: Vec<_> = defined(table, before)
                .into_iter()
                .filter(|column| !columns.iter().any(|c| c.origin == column.origin))
                .collect();
            columns.splice(0..0, brings);
        }
        if open && stage != (Stage::Loop { learned: false }) {
            told |= self.owner.learned.complete(table, &mut columns);
            if stage != Stage::Final {
                self.owner.learned.arrange(&mut columns);
            }
        }
        (1..=MAX_COLUMNS).contains(&columns.len()).then_some(Known {
            columns,
            open,
            told,
            kept: false,
        })
    }

    /// The definition of the user, from before a table step wrote this table.
    fn before(&self, table: &Id) -> &'a [ColumnMetadata] {
        match self.owner.follows.get(table) {
            Some(follows) => &follows.before,
            None => self
                .owner
                .authority
                .issuer
                .tables
                .get(table)
                .map_or(&[], TableMetadata::columns),
        }
    }

    /// The columns that one step writes. `None` if a source is not known, or
    /// a key is not found in it.
    fn written(&self, step: &Step<'a>, alone: bool, stage: Stage) -> Option<Vec<Column>> {
        let Step { id, node } = *step;
        let own = |name: &str, spec| Column::new(Root::Step(id.clone(), name.into()), spec);
        let typed = is_typed_join(node.id, node.version);
        if alone && !typed {
            return Some(
                DIAGNOSTIC
                    .iter()
                    .map(|name| own(name, text(name)))
                    .collect(),
            );
        }
        let columns = |key| Some(&self.known.get(variable(node, key)?)?.columns);
        match node.id {
            group::ID if is_typed_table(node.id, node.version) => {
                let TypedTableConfig::Group(group) = saved_typed_table(node)? else {
                    return None;
                };
                let source = columns("table")?;
                let keys: Vec<_> = group.keys.into_iter().map(|key| key.column).collect();
                let keys = self.keys(variable(node, "table")?, &keys)?.into_iter();
                let mut found: Vec<_> = keys.map(|place| source[place].clone()).collect();
                found.extend(group.calculations.iter().map(|one| {
                    let kind = match one.calculation {
                        Calculation::CountRows
                        | Calculation::Of {
                            work: Work::CountFilled,
                            ..
                        } => Scalar::Integer,
                        // Of any length, with decimals, or empty.
                        Calculation::Of { .. } => Scalar::Text,
                    };
                    let name = one.name.as_str();
                    own(name, ColumnSpec { kind, ..text(name) })
                }));
                Some(found)
            }
            DATA_MAP_COLUMNS_ID => {
                let TypedTableConfig::Columns(list) = saved_typed_table(node)? else {
                    return None;
                };
                let source = columns("table")?;
                let table = variable(node, "table")?;
                let cells = list
                    .columns
                    .iter()
                    .filter_map(|column| match &column.value {
                        ColumnValue::Cell(cell) => Some(cell.clone()),
                        _ => None,
                    });
                // Together, so that one name for two of them is noticed.
                let mut places = self.keys(table, &cells.collect::<Vec<_>>())?.into_iter();
                let mut kept = source.clone();
                let mut added = Vec::new();
                for column in list.columns {
                    let name = column.name.as_deref();
                    if !matches!(column.value, ColumnValue::Cell(_)) {
                        // Of any length, with decimals, or empty.
                        added.push(own(name?, text(name?)));
                        continue;
                    }
                    let place = places.next()?;
                    let there = &source[place];
                    let column = match name {
                        Some(name) if name != there.spec.caption => own(
                            name,
                            ColumnSpec {
                                caption: name.into(),
                                ..there.spec.clone()
                            },
                        ),
                        _ => there.clone(),
                    };
                    match list.others {
                        OtherColumns::LeaveOut => added.push(column),
                        OtherColumns::Keep => kept[place] = column,
                    }
                }
                if list.others == OtherColumns::LeaveOut {
                    kept.clear();
                }
                kept.extend(added);
                Some(kept)
            }
            group::ID => {
                let (keys, alias) = grouping_options(node)?;
                let source = columns("table")?;
                let mut found: Vec<_> = self
                    .keys(variable(node, "table")?, &keys)?
                    .into_iter()
                    .map(|place| source[place].clone())
                    .collect();
                let alias = alias?;
                let kind = Scalar::Integer;
                found.push(own(
                    "count",
                    ColumnSpec {
                        kind,
                        ..text(&alias)
                    },
                ));
                Some(found)
            }
            join::ID if is_compare(node.id, node.version) => {
                let compare = saved_compare(node)?;
                let [left, right] = compare
                    .references()
                    .map(|cols| cols.into_iter().cloned().collect::<Vec<_>>());
                let places = self.keys(variable(node, "left")?, &left)?;
                self.keys(variable(node, "right")?, &right)?;
                let source = columns("left")?;
                let keys = places
                    .iter()
                    .take(compare.pairs.len())
                    .map(|&i| source[i].spec.caption.as_str());
                let mut names = HashSet::new();
                let mut result = Vec::new();
                for name in compare.result_names(keys) {
                    if !names.insert(name) {
                        return None;
                    }
                    result.push(own(name, text(name)));
                }
                Some(result)
            }
            join::ID if typed => {
                let join = saved_typed_join(node)?;
                let missing = Vec::new();
                let waits = matches!(stage, Stage::Loop { .. });
                let left = columns("left").or(waits.then_some(&missing))?;
                if alone {
                    return Some(left.clone());
                }
                let right = columns("right").or(waits.then_some(&missing))?;
                let place = |keys: Vec<ColumnRef>| {
                    if right.is_empty() {
                        return Some(Vec::new());
                    }
                    self.keys(variable(node, "right")?, &keys)
                };
                // The keys must be found, also when they are not left out.
                let keys = place(join.pairs.iter().map(|pair| pair.right.clone()).collect())?;
                let places = match join.columns {
                    Some(columns) => place(columns)?,
                    None => (0..right.len()).filter(|at| !keys.contains(at)).collect(),
                };
                let mut found = left.clone();
                let mut origins: HashSet<_> = left.iter().map(|c| c.origin.clone()).collect();
                for place in places {
                    let mut column = right[place].added_by(id);
                    if join.alone == RowsAlone::Keep {
                        // It can have empty cells.
                        column.spec.kind = Scalar::Text;
                    }
                    if origins.insert(column.origin.clone()) {
                        found.push(column);
                    }
                }
                Some(found)
            }
            join::ID => {
                let options = join_options(node)?;
                let missing = Vec::new();
                let waits = matches!(stage, Stage::Loop { .. });
                let left = columns("left").or(waits.then_some(&missing))?;
                let right = columns("right").or(waits.then_some(&missing))?;
                let keys: Vec<_> = options.paired_keys().map(|(_, b)| b.clone()).collect();
                // The keys must be found before any column is left out.
                let keys = if right.is_empty() {
                    Vec::new()
                } else {
                    self.keys(variable(node, "right")?, &keys)?
                };
                let mut found = left.clone();
                let mut origins: HashSet<_> = left.iter().map(|c| c.origin.clone()).collect();
                for (place, column) in right.iter().enumerate() {
                    let column = column.added_by(id);
                    if !keys.contains(&place) && origins.insert(column.origin.clone()) {
                        found.push(column);
                    }
                }
                Some(found)
            }
            _ => columns("table").cloned(),
        }
    }

    /// The places of the keys of one step, if each one is found.
    fn keys(&self, table: &Id, keys: &[ColumnRef]) -> Option<Vec<usize>> {
        let issuer = &self.owner.authority.issuer;
        let schema = self.schema(table)?;
        keys.iter()
            .map(|key| match issuer.find_place(table, &schema, key, keys) {
                Place::At(place) => Some(place),
                _ => None,
            })
            .collect()
    }

    /// This table as it will be published. A new column has no identity yet,
    /// and a changed table no revision: no saved key can mean them.
    fn schema(&self, table: &Id) -> Option<TableMetadata> {
        let known = self.known.get(table)?;
        let live = self.owner.authority.issuer.tables.get(table);
        let ids = self.owner.identities(table, &known.columns);
        let same = live.is_some_and(|live| {
            live.columns().len() == ids.len()
                && live
                    .columns()
                    .iter()
                    .zip(&ids)
                    .all(|(c, id)| Some(c.id()) == id.as_ref())
        });
        let columns = known.columns.iter().zip(ids).enumerate();
        Some(TableMetadata {
            id: live.map_or(SchemaId("new".into()), |live| live.id().clone()),
            revision: live
                .filter(|_| same)
                .map_or(SchemaRevision("new".into()), |live| live.revision().clone()),
            columns: columns
                .map(|(place, (column, id))| ColumnMetadata {
                    id: id.unwrap_or_else(|| ColumnId(format!("new_{place}"))),
                    spec: column.spec.clone(),
                })
                .collect(),
        })
    }
}

impl NativeSortSchemaAttachment {
    /// Bring every table that does not stand on a definition of the user up to
    /// date. The rule is in ARCHITECTURE.md, "Column names in saved table
    /// steps". A column that stays keeps its issued identity, and nothing
    /// changes if neither the document nor a definition did. Returns whether a
    /// table changed.
    pub(super) fn settle(&mut self, document: &WorkflowDocument) -> bool {
        self.learned.learn(document);
        let mut nodes = Vec::new();
        steps(document.body().iter().collect(), &mut nodes);
        let mut changed = false;
        let learned: Vec<_> = self
            .follows
            .iter()
            .filter(|(_, follows)| !follows.result)
            .map(|(table, _)| table.clone())
            .collect();
        for table in learned {
            let live = self.authority.issuer.tables.get(&table);
            let mut columns = live.map_or(Vec::new(), |live| defined(&table, live.columns()));
            if self.learned.complete(&table, &mut columns) {
                changed |= self.set_columns(document, &table, columns);
            }
        }
        let mut seen = HashSet::new();
        let order: Vec<_> = nodes
            .iter()
            .filter(|step| is_table_step(step.node))
            .flat_map(|step| step.node.bindings.outputs.values())
            .filter(|table| seen.insert(*table))
            .collect();
        // No step writes these any more. What the user said counts again.
        let unwritten: Vec<_> = self
            .follows
            .iter()
            .filter(|(table, follows)| follows.result && !seen.contains(table))
            .map(|(table, _)| table.clone())
            .collect();
        for table in unwritten {
            let before = self.follows.remove(&table).map(|follows| follows.before);
            changed |= self.authority.issuer.tables.remove(&table).is_some();
            self.set_columns(
                document,
                &table,
                defined(&table, &before.unwrap_or_default()),
            );
        }
        let mut results = Results::new(self, &nodes);
        results.work_out(&order);
        let mut known = results.known;
        for table in order {
            let Some(now) = known.remove(table) else {
                changed |= self.authority.issuer.tables.remove(table).is_some();
                self.follows.remove(table);
                continue;
            };
            let follows = self.follows.remove(table);
            if now.kept && follows.is_none() {
                continue;
            }
            let before = match &follows {
                Some(follows) => follows.before.clone(),
                None => {
                    let live = self.authority.issuer.tables.get(table);
                    live.map_or(Vec::new(), |live| live.columns().to_vec())
                }
            };
            let origins = now.columns.iter().map(|c| c.origin.clone()).collect();
            changed |= follows
                .as_ref()
                .is_none_or(|f| (f.open, f.told) != (now.open, now.told));
            // `identities` still needs the old origins.
            self.follows.extend(follows.map(|f| (table.clone(), f)));
            changed |= self.set_columns(document, table, now.columns);
            if self.authority.issuer.tables.contains_key(table) {
                let (result, open, told) = (true, now.open, now.told);
                let follows = Follows {
                    result,
                    open,
                    told,
                    origins,
                    before,
                };
                self.follows.insert(table.clone(), follows);
            } else {
                self.follows.remove(table);
            }
        }
        changed
    }

    /// The live columns that these are, first by origin and then by what they
    /// say. Each one is used once.
    fn identities(&self, table: &Id, columns: &[Column]) -> Vec<Option<ColumnId>> {
        let Some(live) = self.authority.issuer.tables.get(table) else {
            return vec![None; columns.len()];
        };
        let live = live.columns();
        let origins = self.follows.get(table).map_or(&[][..], |f| &f.origins);
        let same_origin = |place: usize, column: &Column| match origins.get(place) {
            Some(origin) => origin == &column.origin,
            None => {
                let root = Root::Defined(table.clone(), live[place].id().clone());
                column.origin.joins.is_empty() && column.origin.root == root
            }
        };
        let mut left: Vec<_> = live.iter().map(Some).collect();
        let mut found = vec![None; columns.len()];
        for by_origin in [true, false] {
            for (at, column) in columns.iter().enumerate() {
                if found[at].is_some() {
                    continue;
                }
                let fits = |place: usize| {
                    left.get(place).copied().flatten().is_some_and(|c| {
                        c.spec() == &column.spec && (!by_origin || same_origin(place, column))
                    })
                };
                // Mostly nothing has moved.
                let place = if fits(at) {
                    Some(at)
                } else {
                    (0..left.len()).find(|p| fits(*p))
                };
                if let Some(live) = place.and_then(|place| left[place].take()) {
                    found[at] = Some(live.id().clone());
                }
            }
        }
        found
    }

    /// Give a table these columns. One that it has already stays the same
    /// column. Without any, or with too many, the table is unknown.
    pub(super) fn set_columns(
        &mut self,
        document: &WorkflowDocument,
        table: &Id,
        columns: Vec<Column>,
    ) -> bool {
        let ids = self.identities(table, &columns);
        let issuer = &mut self.authority.issuer;
        let specs = columns.into_iter().map(|column| column.spec);
        let Some(known) = issuer.tables.get(table) else {
            let session = issuer.session.clone();
            return issuer
                .register_schema(document, &session, table, specs.collect())
                .is_ok();
        };
        let revision = known.revision().clone();
        let columns: Vec<_> = specs
            .zip(ids)
            .map(|(spec, id)| match id {
                Some(id) => ColumnChange::Keep { id, spec },
                None => ColumnChange::New(spec),
            })
            .collect();
        if !(1..=MAX_COLUMNS).contains(&columns.len()) {
            issuer.tables.remove(table);
            return true;
        }
        matches!(
            issuer.replace_session_columns(table, revision, columns),
            Ok(SchemaChangeOutcome::Changed { .. })
        )
    }

    /// The caption behind every column identity this issuer can currently
    /// resolve. A run needs it because a saved step stores identities only.
    pub fn column_captions(&self) -> Vec<(ColumnRef, String)> {
        let issuer = &self.authority.issuer;
        issuer
            .tables
            .iter()
            .flat_map(|(table, schema)| {
                schema
                    .columns()
                    .iter()
                    .filter(|column| column.spec().available)
                    .filter_map(move |column| {
                        Some((
                            reference(issuer, table, schema, column)?,
                            column.spec().caption.clone(),
                        ))
                    })
            })
            .collect()
    }
}
