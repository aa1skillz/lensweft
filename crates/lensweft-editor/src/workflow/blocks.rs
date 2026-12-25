//! Steps put together under a name. A block says nothing to a run: it is a way
//! to look at the steps, and lives with the layout as one of its groups.
//!
//! A file can hold any group. Only one whose steps stand directly after each
//! other in one sequence is a block; every other group is left as it is.
use super::v1::Metadata;
use crate::{Command, EditError, Id, Node};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// A run of steps with a name that the user gave to it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepBlock {
    pub id: Id,
    pub name: String,
    /// In the order of the workflow, without those inside an If or a loop.
    pub steps: Vec<Id>,
}

/// Where every step stands: its sequence, and its place there.
struct Places<'a> {
    sequences: Vec<&'a [Node]>,
    of: HashMap<&'a str, (usize, usize)>,
}

impl<'a> Places<'a> {
    fn new(body: &'a [Node]) -> Self {
        let mut places = Self {
            sequences: vec![body],
            of: HashMap::new(),
        };
        let mut next = 0;
        while let Some(&sequence) = places.sequences.get(next) {
            for (at, node) in sequence.iter().enumerate() {
                places.of.insert(node.id().as_str(), (next, at));
                places.sequences.extend(node.arms().map(|(_, nodes)| nodes));
            }
            next += 1;
        }
        places
    }

    /// The first and the last place, when the steps fill all between them.
    fn run<'b>(&self, steps: impl Iterator<Item = &'b str>) -> Option<(usize, usize, usize)> {
        let mut seen = HashSet::new();
        let mut run: Option<(usize, usize, usize)> = None;
        for step in steps {
            let &(sequence, at) = self.of.get(step)?;
            if !seen.insert(step) {
                return None;
            }
            run = Some(match run {
                None => (sequence, at, at),
                Some((one, first, last)) if one == sequence => (one, first.min(at), last.max(at)),
                Some(_) => return None,
            });
        }
        run.filter(|(_, first, last)| last - first + 1 == seen.len())
    }

    fn ids(&self, (sequence, first, last): (usize, usize, usize)) -> Vec<Id> {
        let nodes = &self.sequences[sequence][first..=last];
        nodes.iter().map(|node| node.id().clone()).collect()
    }
}

fn groups(layout: &Value) -> &[Value] {
    layout
        .get("groups")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn members(group: &Value) -> impl Iterator<Item = &str> {
    let members = group["members"].as_array().into_iter().flatten();
    members.filter_map(Value::as_str)
}

/// The blocks, each with its place among the groups of the file.
fn placed(layout: &Value, body: &[Node]) -> Vec<(usize, StepBlock)> {
    let groups = groups(layout);
    if groups.is_empty() {
        return Vec::new();
    }
    let places = Places::new(body);
    let mut taken = HashSet::new();
    let mut blocks = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let (Some(run), Some(id), Some(name)) = (
            places.run(members(group)),
            group["id"].as_str().and_then(|id| Id::new(id).ok()),
            group["name"].as_str(),
        ) else {
            continue;
        };
        let steps = places.ids(run);
        if steps.iter().any(|step| taken.contains(step)) {
            continue;
        }
        taken.extend(steps.iter().cloned());
        let name = name.to_owned();
        blocks.push((index, StepBlock { id, name, steps }));
    }
    blocks
}

pub(super) fn blocks(layout: &Value, body: &[Node]) -> Vec<StepBlock> {
    let placed = placed(layout, body).into_iter();
    placed.map(|(_, block)| block).collect()
}

/// What an edit does to the blocks, worked out from how they were before it.
pub(super) struct BlockEdit {
    before: Vec<(usize, StepBlock)>,
    moved: HashSet<Id>,
    /// Copies of whole blocks that come in with their steps.
    copies: Vec<(String, Vec<Id>)>,
    /// What the user asked for: a new block, or the one with this ID changed.
    set: Option<(Option<Id>, String, Vec<Id>)>,
}

impl BlockEdit {
    /// None when the edit leaves all blocks as they are.
    pub(super) fn of(
        command: &Command,
        layout: &Value,
        body: &[Node],
    ) -> Result<Option<Self>, EditError> {
        let mut edit = Self {
            before: placed(layout, body),
            moved: HashSet::new(),
            copies: Vec::new(),
            set: None,
        };
        let mut copy = |blocks: &mut dyn Iterator<Item = &StepBlock>, pairs: &[(Id, Id)]| {
            let fresh: HashMap<_, _> = pairs.iter().map(|(old, fresh)| (old, fresh)).collect();
            for block in blocks {
                let steps = block.steps.iter().map(|id| fresh.get(id).copied().cloned());
                if let Some(steps) = steps.collect::<Option<Vec<_>>>() {
                    edit.copies.push((block.name.clone(), steps));
                }
            }
        };
        match command {
            Command::MoveAction { node_id, .. }
            | Command::MoveIfV2 { node_id, .. }
            | Command::MoveForEach { node_id, .. }
            | Command::MoveTry { node_id, .. } => {
                edit.moved.insert(node_id.clone());
            }
            Command::MoveSteps { nodes, .. } => edit.moved.extend(nodes.iter().cloned()),
            Command::InsertSteps { steps, nodes, .. } => {
                copy(&mut steps.blocks.iter(), nodes);
            }
            Command::DuplicateIfV2 { nodes, .. }
            | Command::DuplicateForEach { nodes, .. }
            | Command::DuplicateTry { nodes, .. } => {
                copy(&mut edit.before.iter().map(|(_, block)| block), nodes);
            }
            Command::SetBlock {
                block, name, steps, ..
            } => {
                let name = name.trim();
                let known = |id: &Id| edit.before.iter().any(|(_, one)| one.id == *id);
                if block.as_ref().is_some_and(|id| !known(id))
                    || (block.is_none() || !steps.is_empty()) && name.is_empty()
                    || block.is_none() && steps.is_empty()
                {
                    return Err(EditError::InvalidScope);
                }
                let places = Places::new(body);
                let ordered = if steps.is_empty() {
                    Vec::new()
                } else {
                    let run = places.run(steps.iter().map(Id::as_str));
                    places.ids(run.ok_or(EditError::InvalidScope)?)
                };
                // The other blocks give the steps up, but are not cut in two.
                for (_, other) in &edit.before {
                    if Some(&other.id) == block.as_ref() {
                        continue;
                    }
                    let rest = other.steps.iter().filter(|id| !ordered.contains(id));
                    let rest: Vec<_> = rest.map(Id::as_str).collect();
                    if !rest.is_empty() && places.run(rest.into_iter()).is_none() {
                        return Err(EditError::InvalidScope);
                    }
                }
                edit.set = Some((block.clone(), name.to_owned(), ordered));
            }
            Command::Undo | Command::SetOrientation(_) => return Ok(None),
            _ => {}
        }
        let nothing = edit.before.is_empty() && edit.copies.is_empty() && edit.set.is_none();
        Ok((!nothing).then_some(edit))
    }

    /// The block as it is now, so that asking for the same changes nothing.
    pub(super) fn changes_nothing(&self) -> bool {
        let Some((Some(id), name, steps)) = &self.set else {
            return false;
        };
        let mut before = self.before.iter();
        before.any(|(_, one)| one.id == *id && one.name == *name && one.steps == *steps)
    }

    /// The groups after the edit. `layout` has lost the steps that are gone,
    /// `body` is that of the edited workflow. None when nothing changes.
    fn groups(&self, layout: &Value, body: &[Node]) -> Option<Option<Value>> {
        let old = groups(layout);
        let places = Places::new(body);
        let mut taken: HashSet<Id> = HashSet::new();
        let mut kept: HashMap<usize, Vec<Id>> = HashMap::new();
        let mut names: HashMap<usize, &str> = HashMap::new();
        if let Some((_, _, steps)) = &self.set {
            taken.extend(steps.iter().cloned());
        }
        // A block that moved into another one joins it, whichever is first in
        // the file, so those that stayed say first what is theirs.
        let went = |block: &StepBlock| block.steps.iter().all(|id| self.moved.contains(id));
        let (went, stayed): (Vec<_>, Vec<_>) =
            self.before.iter().partition(|(_, block)| went(block));
        for (index, block) in stayed.into_iter().chain(went) {
            let steps = match &self.set {
                Some((Some(id), name, steps)) if *id == block.id => {
                    names.insert(*index, name);
                    steps.clone()
                }
                _ => {
                    let steps = self.still_together(block, &places).into_iter();
                    steps.filter(|id| !taken.contains(id)).collect()
                }
            };
            taken.extend(steps.iter().cloned());
            kept.insert(*index, steps);
        }
        let mut now = Vec::new();
        for (index, group) in old.iter().enumerate() {
            let mut group = group.clone();
            if let Some(steps) = kept.get(&index) {
                if steps.is_empty() {
                    continue;
                }
                let same = steps.len() == members(&group).count()
                    && members(&group).all(|one| steps.iter().any(|id| id.as_str() == one));
                if !same {
                    group["members"] = steps.iter().map(Id::as_str).collect();
                }
            }
            if let Some(name) = names.get(&index) {
                group["name"] = json!(name);
            }
            now.push(group);
        }
        let new = match &self.set {
            Some((None, name, steps)) => Some((name.clone(), steps.clone())),
            _ => None,
        };
        // Copies put into a block belong to that one.
        let copies = self.copies.iter().filter(|(_, steps)| {
            !steps.iter().any(|step| taken.contains(step))
                && places.run(steps.iter().map(Id::as_str)).is_some()
        });
        for (name, steps) in new.into_iter().chain(copies.cloned()) {
            let used: HashSet<_> = { now.iter().chain(old) }
                .filter_map(|group| group["id"].as_str())
                .collect();
            let id = (1..)
                .map(|number| format!("block-{number}"))
                .find(|id| !used.contains(id.as_str()) && !places.of.contains_key(id.as_str()))
                .expect("one of the numbers is free");
            let steps: Vec<_> = steps.iter().map(Id::as_str).collect();
            now.push(json!({"id": id, "name": name, "members": steps}));
        }
        (now != old).then(|| (!now.is_empty()).then_some(Value::Array(now)))
    }

    /// The steps of the block after the edit: those that stayed where they were
    /// with all that is now between them, and beside them its own moved ones.
    fn still_together(&self, block: &StepBlock, places: &Places<'_>) -> Vec<Id> {
        let place = |id: &Id| places.of.get(id.as_str()).copied();
        let own = |sequence: usize, at: usize| {
            let node = places.sequences[sequence].get(at);
            node.is_some_and(|node| block.steps.contains(node.id()))
        };
        let there: Vec<_> = block
            .steps
            .iter()
            .filter(|id| place(id).is_some())
            .collect();
        let stayed: Vec<_> = there.iter().filter(|id| !self.moved.contains(id)).collect();
        // All of them went: the block goes with them.
        let Some(anchor) = stayed.first().copied().or(there.first()) else {
            return Vec::new();
        };
        let (sequence, at) = place(anchor).expect("a step that is there");
        let (mut first, mut last) = (at, at);
        for (one, at) in stayed.iter().filter_map(|id| place(id)) {
            if one == sequence {
                (first, last) = (first.min(at), last.max(at));
            }
        }
        while first > 0 && own(sequence, first - 1) {
            first -= 1;
        }
        while own(sequence, last + 1) {
            last += 1;
        }
        places.ids((sequence, first, last))
    }

    pub(super) fn apply(&self, metadata: &mut Metadata, body: &[Node]) -> Option<Option<Value>> {
        let groups = self.groups(&metadata.layout, body)?;
        Some(metadata.set_groups(groups))
    }
}
