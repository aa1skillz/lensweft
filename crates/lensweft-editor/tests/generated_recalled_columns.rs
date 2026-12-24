//! Small random workflows are saved, opened again, looked at, cancelled,
//! edited, applied and undone in random order. After each operation the rule
//! in ARCHITECTURE.md, "Column names in saved table steps", is checked against
//! the saved bytes and the graph of the steps, not against the editor's own
//! idea of them. The seeds are fixed.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    rc::Rc,
};

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            BeforeLook, ColumnChange, ColumnSpec, GroupingApplyIssue, GroupingFormTargets,
            GroupingSavedStage, JoinApplyIssue, JoinFormSelection, JoinInputSide, JoinSavedApply,
            JoinSavedFormStage, NativeGroupingOperation, NativePredicateOperation,
            NativeSortSchemaAttachment, PredicateSavedStage, PredicateTargets, SavedColumn,
            SavedTableTarget, SchemaChange, SortSavedStage,
        },
        saved, ColumnRef, SortDirection, SortKey,
    },
    deduplicate_binding::deduplicate_v1_fields,
    group_join::{group::group_v1_fields, DraftIssue},
    predicate::{
        filter_authoring_fields, saved_predicate_rules, validate_authoring_fields,
        PredicateColumnClause, PredicateOperator,
    },
    sort_binding::saved_sort_keys,
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{Action, CatalogAction, Command, Id, Input, Node, Scalar};
use serde_json::{json, Value};

const INPUTS: [&str; 3] = ["i0", "i1", "i2"];
const LOCALS: [&str; 5] = ["t0", "t1", "t2", "t3", "t4"];
const NAMES: [&str; 5] = ["Region", "Item", "Price", "City", "Note"];
const KINDS: [&str; 6] = [
    "data.sort",
    "data.filter",
    "data.validate",
    "data.group",
    "data.deduplicate",
    "data.join",
];

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

/// SplitMix64.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }

    fn one_in(&mut self, bound: usize) -> bool {
        self.below(bound) == 0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// One table step as the test knows it.
#[derive(Clone)]
struct Step {
    id: String,
    kind: &'static str,
    sources: Vec<String>,
    outputs: Vec<String>,
}

fn literal(kind: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":kind,"value":value}})
}

fn record(fields: Value) -> Value {
    json!({"type":"Record","value":fields})
}

/// One to three different columns of a table, all from one saved session.
fn columns(random: &mut Random, table: &str, twins: bool) -> Vec<Value> {
    let session = 7 + random.below(2);
    let revision = random.below(2);
    let mut names = NAMES.to_vec();
    let mut columns = Vec::new();
    for _ in 0..=random.below(3) {
        let name = names.remove(random.below(names.len()));
        let place = NAMES.iter().position(|n| n == &name).unwrap();
        let twin = usize::from(twins && random.one_in(3));
        let serial = 1 + place + 10 * revision + 100 * twin;
        columns.push(json!({
            "table_id":table,
            "provider_id":format!("session_{session}"),
            "schema_id":format!("schema_session_{session}_{table}"),
            "schema_revision":format!("revision_session_{session}_{revision}"),
            "column_id":format!("column_session_{session}_{serial:016x}:{name}"),
        }));
    }
    columns
}

fn typed(column: &Value) -> Value {
    let fields = column.as_object().unwrap().iter();
    record(Value::Object(
        fields
            .map(|(key, value)| (key.clone(), json!({"type":"Text","value":value})))
            .collect(),
    ))
}

struct Built {
    steps: Vec<Step>,
    reads_a_file: bool,
    /// How often a table is replaced by what a Join made of it.
    fed_back: usize,
    draft: Box<WorkflowDraft>,
}

fn build(random: &mut Random) -> Built {
    let twins = random.one_in(4);
    let mut steps: Vec<Step> = Vec::new();
    let mut reads_a_file = false;
    let mut body = Vec::new();
    let mut written: Vec<&str> = INPUTS.to_vec();
    let locals = &LOCALS[..2 + random.below(4)];
    // The last Join, whose next step may put the result back into its source.
    let mut joined: Option<(&str, &str)> = None;
    let mut fed_back = 0;
    let mut table_step = |random: &mut Random, written: &mut Vec<&'static str>| {
        let name = format!("s{}", steps.len());
        let back = joined
            .take()
            .filter(|(table, _)| written.contains(table) && !random.one_in(4));
        let (kind, first) = match back {
            Some((table, _)) => (random.pick(&KINDS[..5]), table),
            None if random.one_in(5) => ("data.join", random.pick(written)),
            None => (random.pick(&KINDS), random.pick(written)),
        };
        let mut free: Vec<&str> = locals.iter().copied().filter(|t| t != &first).collect();
        let mut sources = vec![first];
        if kind == "data.join" {
            let others: Vec<_> = written.iter().copied().filter(|t| t != &first).collect();
            sources.push(random.pick(&others));
            free.retain(|table| table != &sources[1]);
        }
        let ports: &[&str] = match kind {
            "data.sort" | "data.filter" | "data.group" => &["table"],
            "data.validate" => &["valid", "errors"],
            "data.deduplicate" => &["table", "duplicates"],
            _ => &["table", "unmatched"],
        };
        if free.len() < ports.len() {
            return None;
        }
        let mut outputs = serde_json::Map::new();
        let mut targets = Vec::new();
        for port in ports {
            let source = back.and_then(|(_, source)| free.iter().position(|t| *t == source));
            let source = source.filter(|_| targets.is_empty());
            fed_back += usize::from(source.is_some());
            let table = free.remove(source.unwrap_or_else(|| random.below(free.len())));
            outputs.insert((*port).into(), table.into());
            targets.push(table);
        }
        if kind == "data.join" {
            let source = sources.iter().find(|table| LOCALS.contains(*table));
            joined = source.map(|source| (targets[0], *source));
        }
        let keys = columns(random, first, twins);
        let list = |keys: &[Value]| literal("List", keys.iter().map(typed).collect());
        let source = json!({"kind":"variable","id":first});
        let inputs = match kind {
            "data.sort" => {
                let keys: Vec<_> = keys
                    .iter()
                    .map(|key| {
                        record(json!({"column":typed(key),
                            "direction":{"type":"Text","value":"asc"}}))
                    })
                    .collect();
                json!({"table":source,"columns":literal("List", json!(keys))})
            }
            "data.filter" | "data.validate" => {
                let rules: Vec<_> = keys
                    .iter()
                    .map(|key| json!({"column":key,"op":"eq","text":"x"}))
                    .collect();
                let rules = literal("JSON", json!({"all":rules}));
                if kind == "data.filter" {
                    json!({"table":source,"condition":rules})
                } else {
                    json!({"table":source,"schema":rules})
                }
            }
            "data.group" => json!({"table":source,"keys":list(&keys),"aggregations":
                literal("JSON", json!({"op":"count_rows","alias":"Orders"}))}),
            "data.deduplicate" => json!({"table":source,"keys":list(&keys),
                "policy":literal("Text", json!("keep_first"))}),
            _ => {
                let right = columns(random, sources[1], twins);
                let pairs: Vec<_> = keys
                    .iter()
                    .zip(&right)
                    .map(|(l, r)| record(json!({"left":typed(l),"right":typed(r)})))
                    .collect();
                json!({"left":source,"right":{"kind":"variable","id":sources[1]},
                    "keys":literal("List", json!(pairs)),"mode":literal("Text", json!("inner")),
                    "cardinality":literal("Text", json!("one_to_one"))})
            }
        };
        for table in &targets {
            if !written.contains(table) {
                written.push(table);
            }
        }
        let node = json!({"kind":"action","id":name,"action":kind,"version":1,
            "inputs":inputs,"outputs":outputs});
        steps.push(Step {
            id: name,
            kind,
            sources: sources.into_iter().map(Into::into).collect(),
            outputs: targets.into_iter().map(Into::into).collect(),
        });
        Some(node)
    };
    for place in 0..2 + random.below(5) {
        match random.below(6) {
            0 => {
                // After an If a table counts as written if both branches
                // write it, and after a loop not at all.
                let mut one = written.clone();
                let mut two = written.clone();
                let then: Vec<_> = (0..=random.below(2))
                    .filter_map(|_| table_step(random, &mut one))
                    .collect();
                let other: Vec<_> = (0..=random.below(2))
                    .filter_map(|_| table_step(random, &mut two))
                    .collect();
                one.retain(|table| two.contains(table));
                written = one;
                body.push(json!({"kind":"if","id":format!("if{place}"),
                    "condition":literal("Boolean", json!(true)),"then":then,"else":other}));
            }
            1 => {
                let mut inside = written.clone();
                let steps: Vec<_> = (0..=random.below(2))
                    .filter_map(|_| table_step(random, &mut inside))
                    .collect();
                if !steps.is_empty() {
                    body.push(json!({"kind":"for_each","id":format!("each{place}"),
                        "label":"Each","disabled":false,"items":"parts","item":format!("part{place}"),
                        "body":steps}));
                }
            }
            2 => {
                let table = random.pick(locals);
                reads_a_file = true;
                if !written.contains(&table) {
                    written.push(table);
                }
                body.push(json!({"kind":"action","id":format!("read{place}"),
                    "action":"csv.read","version":1,
                    "inputs":{"path":literal("FilePath", json!("/data/orders.csv"))},
                    "outputs":{"table":table}}));
            }
            _ => body.extend(table_step(random, &mut written)),
        }
    }
    let table = |scope: &'static str| move |name: &&str| json!({"id":name,"name":name,"type":"DataTable","scope":scope});
    let mut variables: Vec<_> = INPUTS.iter().map(table("input")).collect();
    variables.extend(LOCALS.iter().map(table("local")));
    if body.iter().any(|node: &Value| node["kind"] == "for_each") {
        // The text whose parts the loop goes through.
        body.insert(
            0,
            json!({"kind":"action","id":"split","action":"text.split","version":1,
                "inputs":{"text":literal("Text", json!("a,b")),
                    "delimiter":literal("Text", json!(","))},
                "outputs":{"parts":"parts"}}),
        );
        variables.push(json!({"id":"parts","name":"parts","type":"List","scope":"local"}));
        // Each loop owns its item.
        let loops = body.iter().filter(|node| node["kind"] == "for_each");
        variables.extend(loops.map(
            |node| json!({"id":node["item"],"name":node["item"],"type":"Text","scope":"local"}),
        ));
    }
    let wire = json!({"schema_version":1,"workflow_id":"generated","name":"Generated",
        "revision":4,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":body});
    Built {
        steps,
        reads_a_file,
        fed_back,
        draft: decode(&serde_json::to_vec(&wire).unwrap()),
    }
}

fn decode(bytes: &[u8]) -> Box<WorkflowDraft> {
    match saved::decode_for_run(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => Box::new(draft),
        OpenedWorkflow::ReadOnly(read) => {
            panic!(
                "read-only: {:?}\n{}",
                read.reason(),
                String::from_utf8_lossy(bytes)
            )
        }
    }
}

/// Every column in the saved bytes, by its five fields.
fn saved_columns(value: &Value, found: &mut Vec<[String; 5]>) {
    if let Some(fields) = value.as_object().filter(|f| f.contains_key("column_id")) {
        let keys = [
            "table_id",
            "provider_id",
            "schema_id",
            "schema_revision",
            "column_id",
        ];
        found.push(keys.map(|key| {
            let value = &fields[key];
            let text = value.as_str().or_else(|| value["value"].as_str());
            text.expect("a token").to_owned()
        }));
    }
    match value {
        Value::Object(fields) => fields.values().for_each(|v| saved_columns(v, found)),
        Value::Array(values) => values.iter().for_each(|v| saved_columns(v, found)),
        _ => {}
    }
}

/// Every step in the saved bytes, by its ID.
fn saved_steps(draft: &WorkflowDraft) -> BTreeMap<String, Value> {
    fn walk(value: &Value, found: &mut BTreeMap<String, Value>) {
        match value {
            Value::Object(fields) => {
                if fields.get("kind") == Some(&json!("action")) {
                    found.insert(
                        fields["id"].as_str().unwrap().into(),
                        json!([fields["inputs"], fields["outputs"]]),
                    );
                }
                fields.values().for_each(|value| walk(value, found));
            }
            Value::Array(values) => values.iter().for_each(|value| walk(value, found)),
            _ => {}
        }
    }
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let mut found = BTreeMap::new();
    walk(&wire["body"], &mut found);
    found
}

fn node<'a>(draft: &'a WorkflowDraft, step: &str) -> &'a CatalogAction {
    fn find<'a>(nodes: &'a [Node], step: &str) -> Option<&'a CatalogAction> {
        nodes.iter().find_map(|node| match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } if node.id().as_str() == step => Some(&**action),
            Node::ForEach { body, .. } => find(body, step),
            node => {
                let (yes, no) = node.if_branches()?;
                find(yes, step).or_else(|| find(no, step))
            }
        })
    }
    find(draft.editor().document().body(), step).expect("the step")
}

/// The saved choices of a step, for each of its sources.
fn references(draft: &WorkflowDraft, step: &Step) -> Vec<Vec<ColumnRef>> {
    let node = node(draft, &step.id);
    let rules = |key| {
        let Some(Input::Json(rules)) = node.bindings().inputs.get(key) else {
            panic!("rules");
        };
        let rules = saved_predicate_rules(rules, &id(&step.sources[0])).unwrap();
        vec![rules.into_iter().map(|(column, _, _)| column).collect()]
    };
    match step.kind {
        "data.sort" => {
            let keys = saved_sort_keys(node).unwrap();
            vec![keys.into_iter().map(|key| key.column).collect()]
        }
        "data.filter" => rules("condition"),
        "data.validate" => rules("schema"),
        "data.join" => {
            let options = saved::join_options(node).unwrap();
            let pairs = options.paired_keys().map(|(l, r)| (l.clone(), r.clone()));
            let (left, right) = pairs.unzip();
            vec![left, right]
        }
        _ => vec![saved::grouping_options(node).unwrap().0],
    }
}

/// Everything that is known about one table.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    columns: Vec<(String, String)>,
    revision: String,
    told: bool,
}

fn spec(name: &str) -> ColumnSpec {
    ColumnSpec {
        caption: name.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

struct World {
    seed: u64,
    steps: Vec<Step>,
    // Live columns belong to a document that stays in its place.
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: Option<NativeSortSchemaAttachment>,
    /// The names of the workflow were taken in since the columns are live.
    looked: bool,
    /// The names that the user gave a table since the columns are live.
    defined: HashMap<String, Vec<String>>,
    /// Names with two identities in one schema revision, so far.
    twins: BTreeSet<String>,
    done: Vec<String>,
}

type Before = Option<(BeforeLook, bool)>;

impl World {
    fn context(&self) -> String {
        format!("seed {}: {}", self.seed, self.done.join(", "))
    }

    fn known(&self) -> BTreeMap<String, Known> {
        let Some(columns) = &self.columns else {
            return BTreeMap::new();
        };
        let document = self.draft.editor().document();
        INPUTS
            .iter()
            .chain(&LOCALS)
            .filter_map(|table| {
                let schema = columns
                    .describe_schema(document, &self.session, &id(table))
                    .ok()?;
                let known = Known {
                    columns: schema
                        .columns()
                        .iter()
                        .map(|c| (c.id().as_str().to_owned(), c.spec().caption.clone()))
                        .collect(),
                    revision: format!("{:?}", schema.revision()),
                    told: columns.told_by_steps(&id(table)),
                };
                Some(((*table).to_owned(), known))
            })
            .collect()
    }

    /// Tables that take columns from this one, and the table itself.
    fn below(&self, table: &str) -> HashSet<String> {
        let mut found = HashSet::from([table.to_owned()]);
        loop {
            let before = found.len();
            for step in &self.steps {
                if step.sources.iter().any(|source| found.contains(source)) {
                    found.extend(step.outputs.iter().cloned());
                }
            }
            if found.len() == before {
                return found;
            }
        }
    }

    /// Whether anything but learned names decides about this table.
    fn is_decided(&self, table: &str) -> bool {
        self.defined
            .keys()
            .any(|defined| self.below(defined).contains(table))
            || self
                .steps
                .iter()
                .filter(|step| ["data.group", "data.join"].contains(&step.kind))
                .flat_map(|step| &step.outputs)
                .any(|output| self.below(output).contains(table))
    }

    fn below_a_join(&self, table: &str) -> bool {
        let joins = self.steps.iter().filter(|step| step.kind == "data.join");
        joins
            .flat_map(|step| &step.outputs)
            .any(|output| self.below(output).contains(table))
    }

    fn learn_twins(&mut self) {
        let mut issued: HashMap<_, HashSet<String>> = HashMap::new();
        let wire = serde_json::from_slice(&self.draft.to_bytes().unwrap()).unwrap();
        let mut columns = Vec::new();
        saved_columns(&wire, &mut columns);
        assert!(!columns.is_empty(), "{}", self.context());
        for [table, provider, schema, revision, token] in columns {
            let (own, name) = token.split_once(':').expect("a saved name");
            let one = [table, provider, schema, revision, name.to_owned()];
            issued.entry(one).or_default().insert(own.to_owned());
        }
        let twins = issued.into_iter().filter(|(_, own)| own.len() > 1);
        self.twins.extend(twins.map(|([.., name], _)| name));
    }

    /// Each saved choice is found, or missing or unclear for a true reason.
    fn check(&mut self) {
        self.learn_twins();
        if !self.looked {
            return;
        }
        // Working the columns out once more changes nothing.
        let known = self.known();
        let document = self.draft.editor().document();
        let columns = self.columns.as_mut().expect("a look has columns");
        let again = columns.add_recalled_columns(document, &self.session, None);
        assert!(!again, "twice: {}", self.context());
        assert!(self.known() == known, "twice: {}", self.context());
        let columns = self.columns.as_ref().expect("a look has columns");
        for step in &self.steps {
            for (table, keys) in step.sources.iter().zip(references(&self.draft, step)) {
                let captions: Vec<_> = known.get(table).map_or(Vec::new(), |known| {
                    known.columns.iter().map(|(_, name)| name.clone()).collect()
                });
                for (key, found) in keys.iter().zip(columns.find_saved_columns(&keys)) {
                    let name = key.saved_name().unwrap();
                    let same = captions.iter().filter(|caption| *caption == name).count();
                    let case = || {
                        format!(
                            "{} of {table} {captions:?} in {} {}; {}",
                            name,
                            step.id,
                            step.kind,
                            self.context()
                        )
                    };
                    match found {
                        SavedColumn::Found(live) => {
                            assert_eq!(live.saved_name(), Some(name), "{}", case());
                            let ids = known[table].columns.iter().map(|(id, _)| id);
                            let kept = ids
                                .filter(|id| live.matches_column_id(id))
                                .any(|id| key.matches_column_id(id));
                            assert!(same == 1 || kept, "{}", case());
                        }
                        SavedColumn::Missing => {
                            assert_eq!(same, 0, "missing: {}", case());
                            assert!(self.is_decided(table), "missing: {}", case());
                        }
                        SavedColumn::Ambiguous => {
                            // The step may name two columns of this name,
                            // of which the table has only one now.
                            let two = keys.iter().any(|other| {
                                other.saved_name() == Some(name)
                                    && other.same_snapshot(key)
                                    && !other.same_identity(key)
                            });
                            assert!(same > 1 || same == 1 && two, "unclear: {}", case());
                            let twice = |names: &Vec<String>| {
                                names.iter().filter(|other| *other == name).count() > 1
                            };
                            assert!(
                                self.twins.contains(name)
                                    || self.defined.values().any(twice)
                                    || self.below_a_join(table),
                                "unclear: {}",
                                case()
                            );
                        }
                    }
                }
            }
        }
    }

    /// "Edit table step" (with a step) or "Define columns" opens.
    fn look(&mut self, step: Option<&Step>) -> Before {
        let step = step.map(|step| id(&step.id));
        let looked = self.looked;
        self.looked = true;
        if let Some(columns) = &mut self.columns {
            let before = columns.before_look();
            let document = self.draft.editor().document();
            columns.add_recalled_columns(document, &self.session, step.as_ref());
            return Some((before, looked));
        }
        self.columns = self
            .draft
            .recall_columns_for_step(&self.session, step.as_ref());
        assert!(self.columns.is_some(), "{}", self.context());
        None
    }

    fn cancel(&mut self, before: Before) {
        match before {
            Some((before, looked)) => {
                self.columns.as_mut().unwrap().cancel_look(before);
                self.looked = looked;
            }
            None => self.forget(),
        }
    }

    /// The live columns end.
    fn forget(&mut self) {
        self.columns = None;
        self.looked = false;
        self.defined.clear();
        self.twins.clear();
    }

    fn look_and_cancel(&mut self, random: &mut Random) {
        let step = self.steps[random.below(self.steps.len())].clone();
        let step = random.one_in(2).then_some(step);
        let known = self.known();
        let before = self.look(step.as_ref());
        self.check();
        let first = self.known();
        self.cancel(before);
        assert_eq!(self.known(), known, "cancelled: {}", self.context());
        // The same look shows the same names again, whoever issues them.
        let before = self.look(step.as_ref());
        let names = |known: BTreeMap<String, Known>| -> Vec<_> {
            known
                .into_iter()
                .map(|(table, known)| {
                    let names = known.columns.into_iter().map(|(_, name)| name);
                    (table, names.collect::<Vec<_>>(), known.told)
                })
                .collect()
        };
        assert_eq!(names(self.known()), names(first), "{}", self.context());
        self.cancel(before);
    }

    fn define(&mut self, random: &mut Random) {
        let table = random.pick(&INPUTS);
        if self.columns.is_none() && random.one_in(2) {
            // The user begins with a definition. The names of the workflow
            // are not taken in, until a form asks for them.
            let mut names = NAMES.to_vec();
            names.truncate(1 + random.below(NAMES.len()));
            self.done.push(format!("begin with {table} {names:?}"));
            let columns = names.iter().map(|name| spec(name)).collect();
            let request = self
                .draft
                .stage_native_sort_define(&self.session, &id(table), columns)
                .unwrap();
            let (columns, _) = self
                .draft
                .apply_native_sort_define(&self.session, request)
                .unwrap();
            self.columns = Some(columns);
            let names = names.into_iter().map(Into::into).collect();
            self.defined.insert(table.into(), names);
            // The rows that a Join leaves over have columns of their own.
            let joins = self.steps.iter().filter(|step| step.kind == "data.join");
            let below: HashSet<_> = joins
                .map(|step| step.outputs[1].as_str())
                .chain([table])
                .flat_map(|table| self.below(table))
                .collect();
            for (other, known) in self.known() {
                let mine = below.contains(&other);
                assert!(mine || known.told, "{other}: {}", self.context());
            }
            return;
        }
        let before = self.look(None);
        let known = self.known();
        let old = known.get(table).cloned();
        if old.as_ref().is_some_and(|old| old.told) && random.one_in(3) {
            // Apply without a change.
            self.done.push(format!("accept {table}"));
            let document = self.draft.editor().document();
            let columns = self.columns.as_mut().unwrap();
            columns.accept_recalled(document, &id(table));
            let old = old.unwrap();
            let names = old.columns.iter().map(|(_, name)| name.clone()).collect();
            self.defined.insert(table.into(), names);
            let now = self.known();
            assert_eq!(now[table].columns, old.columns, "{}", self.context());
            assert!(!now[table].told, "{}", self.context());
            self.others_stay(&known, table);
            return;
        }
        let mut names: Vec<String> = Vec::new();
        for (_, name) in old.iter().flat_map(|old| &old.columns) {
            if !random.one_in(3) {
                names.push(name.clone());
            }
        }
        for _ in 0..=random.below(3) {
            let name = random.pick(&NAMES).to_owned();
            if !names.contains(&name) || random.one_in(8) {
                names.push(name);
            }
        }
        let same = |old: &Known| old.columns.iter().map(|(_, name)| name).eq(&names);
        if names.is_empty() || old.as_ref().is_some_and(same) {
            self.cancel(before);
            return;
        }
        self.done.push(format!("define {table} {names:?}"));
        self.change(table, &names);
        let told = self.known()[table].told;
        assert!(!told, "{}", self.context());
        self.others_stay(&known, table);
        let earlier = self.defined.insert(table.into(), names);
        self.check();
        if let Some(old) = old.filter(|_| random.one_in(3)) {
            // Undo in "Define columns".
            self.done.push(format!("take back {table}"));
            let names: Vec<_> = old.columns.iter().map(|(_, name)| name.clone()).collect();
            self.change(table, &names);
            self.defined.remove(table);
            if let Some(earlier) = earlier {
                self.defined.insert(table.into(), earlier);
            }
            if old.told {
                let document = self.draft.editor().document();
                let columns = self.columns.as_mut().unwrap();
                columns.restore_recalled(document, &id(table));
            }
            let now = self.known();
            assert_eq!(now[table].told, old.told, "{}", self.context());
            let now: Vec<_> = now[table].columns.iter().map(|(_, n)| n.clone()).collect();
            assert_eq!(now, names, "{}", self.context());
        }
    }

    fn change(&mut self, table: &str, names: &[String]) {
        let document = self.draft.editor().document();
        let columns = self.columns.as_mut().unwrap();
        let change = match columns.describe_schema(document, &self.session, &id(table)) {
            Ok(schema) => {
                let mut live: Vec<_> = schema.columns().iter().collect();
                let columns = names.iter().map(|name| {
                    match live.iter().position(|c| &c.spec().caption == name) {
                        Some(index) => ColumnChange::Keep {
                            id: live.remove(index).id().clone(),
                            spec: spec(name),
                        },
                        None => ColumnChange::New(spec(name)),
                    }
                });
                SchemaChange::Replace {
                    columns: columns.collect(),
                    expected: schema.revision().clone(),
                }
            }
            Err(_) => SchemaChange::Define(names.iter().map(|name| spec(name)).collect()),
        };
        columns
            .change_described_schema(document, &self.session, &id(table), change)
            .unwrap();
    }

    /// Only the tables that take columns from this one may have changed.
    fn others_stay(&self, before: &BTreeMap<String, Known>, table: &str) {
        let below = self.below(table);
        let now = self.known();
        for table in INPUTS.iter().chain(&LOCALS) {
            if !below.contains(*table) {
                let (now, before) = (now.get(*table), before.get(*table));
                assert_eq!(now, before, "{table}: {}", self.context());
            }
        }
    }

    /// "Edit table step": what is not found goes, one more key may go, and one
    /// may come. Then Apply.
    fn edit(&mut self, random: &mut Random) -> bool {
        let step = self.steps[random.below(self.steps.len())].clone();
        let before = self.look(Some(&step));
        self.check();
        let known = self.known();
        let columns = self.columns.as_ref().unwrap();
        let mut keys: Vec<Vec<ColumnRef>> = Vec::new();
        for saved in references(&self.draft, &step) {
            keys.push(
                columns
                    .find_saved_columns(&saved)
                    .into_iter()
                    .filter_map(|found| match found {
                        SavedColumn::Found(live) => Some(live),
                        _ => None,
                    })
                    .collect(),
            );
        }
        let captions = columns.column_captions();
        if random.one_in(2) {
            for keys in &mut keys {
                keys.pop();
            }
        }
        if keys.iter().any(Vec::is_empty) || random.one_in(2) {
            for (table, keys) in step.sources.iter().zip(&mut keys) {
                let ids = known.get(table).into_iter().flat_map(|k| &k.columns);
                // The count of a Group is a number, and no key.
                let ids = ids.filter(|(_, name)| name != "Orders");
                let free: Vec<_> = ids
                    .filter_map(|(id, _)| captions.iter().find(|(c, _)| c.matches_column_id(id)))
                    .map(|(column, _)| column)
                    .filter(|column| !keys.iter().any(|key| key.same_identity(column)))
                    .collect();
                if !free.is_empty() {
                    keys.push(random.pick(&free).clone());
                }
            }
        }
        // A Join has pairs.
        let pairs = keys.iter().map(Vec::len).min().unwrap();
        if pairs == 0 {
            self.cancel(before);
            return false;
        }
        for keys in &mut keys {
            keys.truncate(pairs);
        }
        let names = |keys: &[Vec<ColumnRef>]| -> Vec<Vec<String>> {
            keys.iter()
                .map(|keys| {
                    let names = keys.iter().map(|key| key.saved_name().unwrap().to_owned());
                    names.collect()
                })
                .collect()
        };
        self.done
            .push(format!("edit {} {:?}", step.id, names(&keys)));
        let old = saved_steps(&self.draft);
        if !self.apply(&step, &keys) {
            self.done.push("refused".into());
            self.cancel(before);
            return false;
        }
        let new = saved_steps(&self.draft);
        for (other, saved) in &old {
            if other != &step.id {
                assert_eq!(&new[other], saved, "{other}: {}", self.context());
            }
        }
        let now = references(&self.draft, &step);
        assert_eq!(names(&now), names(&keys), "{}", self.context());
        // The names that were accepted stay, with their identities. Only the
        // keys of Group and Join say something about the result.
        let now = self.known();
        let below: HashSet<_> = if ["data.group", "data.join"].contains(&step.kind) {
            let below = step.outputs.iter().flat_map(|table| self.below(table));
            below.collect()
        } else {
            HashSet::new()
        };
        for (table, known) in &known {
            if !below.contains(table) {
                let now = now.get(table);
                assert_eq!(now, Some(known), "{table}: {}", self.context());
            }
        }
        true
    }

    /// Whether it was possible. A Join and a Group refuse if the result
    /// would have two columns of one name.
    fn apply(&mut self, step: &Step, keys: &[Vec<ColumnRef>]) -> bool {
        let case = self.context();
        let draft = &mut *self.draft;
        let session = &self.session;
        let owner = self.columns.as_mut().unwrap();
        let document = draft.editor().document();
        let target = SavedTableTarget {
            workflow: document.id().clone(),
            revision: document.revision(),
            node_id: id(&step.id),
        };
        let source = id(&step.sources[0]);
        let outputs: Vec<_> = step.outputs.iter().map(|table| id(table)).collect();
        match step.kind {
            "data.sort" => {
                let keys: Vec<_> = keys[0]
                    .iter()
                    .map(|column| SortKey {
                        column: column.clone(),
                        direction: SortDirection::Asc,
                    })
                    .collect();
                let visit = owner.begin_sort_visit(document, session).expect(&case);
                let lease = owner
                    .sort_lease(document, session, &visit, &source)
                    .expect(&case);
                let stage = SortSavedStage {
                    target: target.clone(),
                    destination: &outputs[0],
                    ordered_keys: &keys,
                };
                let staged = owner
                    .stage_saved_sort_controls(draft, session, &visit, &lease, stage)
                    .expect(&case);
                owner
                    .apply_saved_sort_controls(draft, session, &visit, &lease, &target, staged)
                    .expect(&case);
            }
            "data.filter" | "data.validate" => {
                let clauses: Vec<_> = keys[0]
                    .iter()
                    .map(|column| PredicateColumnClause {
                        column,
                        operator: PredicateOperator::Eq,
                        text: "x",
                    })
                    .collect();
                let (operation, targets) = if step.kind == "data.filter" {
                    let fields = filter_authoring_fields().unwrap();
                    let destination = &outputs[0];
                    (
                        NativePredicateOperation::Filter,
                        PredicateTargets::Filter {
                            fields,
                            destination,
                        },
                    )
                } else {
                    let fields = validate_authoring_fields().unwrap();
                    let destinations = [&outputs[0], &outputs[1]];
                    (
                        NativePredicateOperation::Validate,
                        PredicateTargets::Validate {
                            fields,
                            destinations,
                        },
                    )
                };
                let visit = owner
                    .begin_predicate_visit(draft, session, operation, &source)
                    .expect(&case);
                let lease = owner.predicate_lease(draft, session, &visit).expect(&case);
                let stage = PredicateSavedStage {
                    target: target.clone(),
                    targets,
                    clauses: &clauses,
                };
                let staged = owner
                    .stage_saved_predicate_controls(draft, session, &visit, &lease, stage)
                    .expect(&case);
                owner
                    .apply_saved_predicate_controls(draft, session, &visit, &lease, &target, staged)
                    .expect(&case);
            }
            "data.join" => {
                let sources = [&source, &id(&step.sources[1])];
                let mut visit = owner
                    .begin_join_visit(draft, session, sources)
                    .expect(&case);
                let lease = owner
                    .join_source_lease(draft, session, &visit)
                    .expect(&case);
                let mut input = owner
                    .begin_join_input_draft(draft, session, &visit, &lease)
                    .expect(&case);
                for side in [JoinInputSide::Left, JoinInputSide::Right] {
                    input.confirm_empty(side).expect(&case);
                }
                let dataset = owner
                    .publish_join_input_draft(draft, session, &mut visit, &lease, &input)
                    .expect(&case);
                let pairs: Vec<_> = keys[0].iter().cloned().zip(keys[1].clone()).collect();
                let selection = JoinFormSelection {
                    dataset: &dataset,
                    ordered_pairs: &pairs,
                    destinations: [&outputs[0], &outputs[1]],
                };
                let prepared =
                    match owner.prepare_join_form(draft, session, &visit, &lease, selection) {
                        Err(JoinApplyIssue::Draft(DraftIssue::OutputColumnCollision)) => {
                            return false;
                        }
                        prepared => prepared.expect(&case),
                    };
                let publication = owner
                    .publish_join_form(draft, session, &mut visit, &lease, &dataset, &prepared)
                    .expect(&case);
                let stage = JoinSavedFormStage {
                    target: target.clone(),
                    dataset: &dataset,
                    prepared: &prepared,
                    publication: &publication,
                };
                let staged = owner
                    .stage_saved_join_form(draft, session, &visit, &lease, stage)
                    .expect(&case);
                let apply = JoinSavedApply {
                    dataset: &dataset,
                    publication: &publication,
                    expected_target: &target,
                    staged,
                };
                owner
                    .apply_saved_join(draft, session, &visit, &lease, apply)
                    .expect(&case);
            }
            _ => {
                let (operation, selection) = if step.kind == "data.group" {
                    (
                        NativeGroupingOperation::Group,
                        GroupingFormTargets::Group {
                            fields: group_v1_fields().unwrap(),
                            destination: &outputs[0],
                            ordered_keys: &keys[0],
                            count_alias: "Orders",
                        },
                    )
                } else {
                    (
                        NativeGroupingOperation::Deduplicate,
                        GroupingFormTargets::Deduplicate {
                            fields: deduplicate_v1_fields().unwrap(),
                            retained: &outputs[0],
                            duplicates: &outputs[1],
                            ordered_keys: &keys[0],
                            retain_policy: "keep_first",
                        },
                    )
                };
                let visit = owner
                    .begin_grouping_visit(draft, session, operation, &source)
                    .expect(&case);
                let lease = owner.grouping_lease(draft, session, &visit).expect(&case);
                let stage = GroupingSavedStage {
                    target: target.clone(),
                    selection,
                };
                let staged = match owner
                    .stage_saved_grouping_controls(draft, session, &visit, &lease, stage)
                {
                    Err(GroupingApplyIssue::Group(DraftIssue::OutputColumnCollision)) => {
                        return false;
                    }
                    staged => staged.expect(&case),
                };
                owner
                    .apply_saved_grouping_controls(draft, session, &visit, &lease, &target, staged)
                    .expect(&case);
            }
        }
        true
    }
}

/// Four tests, because these run at the same time.
const SEEDS: u64 = 30;

#[test]
fn random_editing_keeps_the_rule_1() {
    run(0..SEEDS);
}

#[test]
fn random_editing_keeps_the_rule_2() {
    run(SEEDS..2 * SEEDS);
}

#[test]
fn random_editing_keeps_the_rule_3() {
    run(2 * SEEDS..3 * SEEDS);
}

#[test]
fn random_editing_keeps_the_rule_4() {
    run(3 * SEEDS..4 * SEEDS);
}

fn run(seeds: std::ops::Range<u64>) {
    let mut edits = [0; KINDS.len()];
    let mut foreign = 0;
    let mut fed_back = 0;
    for seed in seeds {
        let mut random = Random(seed);
        let built = build(&mut random);
        if built.steps.is_empty() {
            continue;
        }
        foreign += usize::from(built.reads_a_file);
        fed_back += built.fed_back;
        let mut world = World {
            seed,
            steps: built.steps,
            draft: built.draft,
            session: Rc::new(()),
            columns: None,
            looked: false,
            defined: HashMap::new(),
            twins: BTreeSet::new(),
            done: Vec::new(),
        };
        // The saved steps before each edit that Undo can take back.
        let mut history = Vec::new();
        for _ in 0..12 {
            let old = saved_steps(&world.draft);
            let mut edited = false;
            match random.below(8) {
                0 | 1 => {
                    world.done.push("look and cancel".into());
                    world.look_and_cancel(&mut random);
                }
                2 | 3 => world.define(&mut random),
                4 => {
                    world.done.push("save and open".into());
                    let bytes = world.draft.to_bytes().unwrap();
                    world.forget();
                    world.draft = decode(&bytes);
                    world.session = Rc::new(());
                    history.clear();
                }
                5 => {
                    if let Some(before) = history.pop() {
                        world.done.push("undo".into());
                        world.draft.dispatch(Command::Undo).unwrap();
                        world.forget();
                        let now = saved_steps(&world.draft);
                        assert!(now == before, "undo: {}", world.context());
                        world.check();
                        continue;
                    }
                }
                _ => {
                    edited = world.edit(&mut random);
                    if edited {
                        // Applying what is already saved is no edit.
                        let changed = saved_steps(&world.draft) != old;
                        let depth = history.len() + usize::from(changed);
                        assert_eq!(world.draft.editor().undo_depth(), depth);
                        if changed {
                            history.push(old.clone());
                        }
                        let edit = world.done.last().unwrap();
                        let step = edit.split(' ').nth(1).unwrap();
                        let step = world.steps.iter().find(|s| s.id == step).unwrap();
                        edits[KINDS.iter().position(|k| *k == step.kind).unwrap()] += 1;
                    }
                }
            }
            if !edited {
                assert!(saved_steps(&world.draft) == old, "{}", world.context());
            }
            world.check();
        }
    }
    // The generator must not quietly stop to reach a kind of step.
    assert!(edits.iter().all(|count| *count > 0), "{edits:?}");
    assert!(foreign > 0 && fed_back > 0);
    println!("edits {edits:?}, read a file {foreign}, fed back {fed_back}");
}
