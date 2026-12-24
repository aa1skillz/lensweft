//! A sibling-list model over wire data, independent of Studio's tree navigation.
use super::*;
use std::collections::{HashMap, HashSet};

struct Generator(u64);

impl Generator {
    fn take(&mut self, range: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % range as u64) as usize
    }

    fn tree(
        &mut self,
        depth: usize,
        parent_item: Option<&str>,
        next_id: &mut usize,
        vars: &mut Vec<Value>,
    ) -> Value {
        let id = format!("node_{next_id}");
        *next_id += 1;
        match if depth == 0 { 0 } else { self.take(4) } {
            0 => parent_item
                .map_or_else(|| literal_trim(&id, "last"), |item| trim(&id, item, "last")),
            1 => {
                let item = format!("item_{id}");
                vars.push(local(&item, "Text"));
                let children: Vec<_> = (0..self.take(3))
                    .map(|_| self.tree(depth - 1, Some(&item), next_id, vars))
                    .collect();
                each(&id, "parts", &item, json!(children))
            }
            kind => {
                let mut arm = || -> Vec<Value> {
                    (0..self.take(3))
                        .map(|_| self.tree(depth - 1, parent_item, next_id, vars))
                        .collect()
                };
                let mut node = condition(
                    &id,
                    literal("Boolean", json!(true)),
                    json!(arm()),
                    json!(arm()),
                );
                if kind == 2 {
                    node.as_object_mut().unwrap().remove("version");
                }
                node
            }
        }
    }
}

type Path = Vec<(usize, &'static str)>;

fn sequences(body: &Value, path: &mut Path, found: &mut Vec<Path>) {
    if !body.as_array().unwrap().is_empty() {
        found.push(path.clone());
    }
    for (index, node) in body.as_array().unwrap().iter().enumerate() {
        for key in ["then", "else", "body"] {
            if let Some(children) = node.get(key) {
                path.push((index, key));
                sequences(children, path, found);
                path.pop();
            }
        }
    }
}

fn siblings<'a>(tree: &'a Value, path: &Path) -> &'a Vec<Value> {
    let mut body = &tree["body"];
    for &(index, branch) in path {
        body = &body[index][branch];
    }
    body.as_array().unwrap()
}

fn siblings_mut<'a>(tree: &'a mut Value, path: &Path) -> &'a mut Vec<Value> {
    let mut body = &mut tree["body"];
    for &(index, branch) in path {
        body = &mut body[index][branch];
    }
    body.as_array_mut().unwrap()
}

fn node_id(node: &Value) -> &str {
    node["id"].as_str().unwrap()
}

fn subtree(node: &Value, visit: &mut impl FnMut(&Value)) {
    visit(node);
    for children in ["then", "else", "body"] {
        if let Some(nodes) = node.get(children).and_then(Value::as_array) {
            for child in nodes {
                subtree(child, visit);
            }
        }
    }
}

fn loop_items(node: &Value) -> Vec<String> {
    let mut items = Vec::new();
    subtree(node, &mut |node| {
        if let Some(item) = node["item"].as_str() {
            items.push(item.to_owned());
        }
    });
    items
}

fn pair_copied_ids(
    old: &Value,
    copy: &Value,
    occupied: &mut HashSet<String>,
    renamed: &mut HashMap<String, String>,
) {
    for key in ["id", "item"] {
        if let Some(old) = old[key].as_str() {
            let fresh = copy[key].as_str().unwrap();
            assert!(occupied.insert(fresh.to_owned()), "ID reused: {fresh}");
            assert!(renamed.insert(old.to_owned(), fresh.to_owned()).is_none());
        }
    }
    for key in ["then", "else", "body"] {
        if let Some(children) = old.get(key).and_then(Value::as_array) {
            let actual = copy[key].as_array().unwrap();
            assert_eq!(actual.len(), children.len());
            for (child, copied) in children.iter().zip(actual) {
                pair_copied_ids(child, copied, occupied, renamed);
            }
        }
    }
}

fn rename(node: &mut Value, pairs: &HashMap<String, String>) {
    match node {
        Value::String(id) => {
            if let Some(fresh) = pairs.get(id) {
                id.clone_from(fresh);
            }
        }
        Value::Array(children) => children.iter_mut().for_each(|node| rename(node, pairs)),
        Value::Object(fields) => fields.values_mut().for_each(|node| rename(node, pairs)),
        _ => {}
    }
}

fn first_unbound_loop(tree: &Value) -> Option<String> {
    for root in tree["body"].as_array().unwrap() {
        if node_id(root) == "source" {
            return None;
        }
        let mut unbound = None;
        subtree(root, &mut |node| {
            if node["kind"] == "for_each" && unbound.is_none() {
                unbound = Some(node_id(node).to_owned());
            }
        });
        if unbound.is_some() {
            return unbound;
        }
    }
    None
}

fn copy_into_model(model: &mut Value, actual: &Value, path: &Path, index: usize) {
    let original = siblings(model, path)[index].clone();
    let copy = &siblings(actual, path)[index + 1];
    let existing = model["variables"].as_array().unwrap();
    let mut occupied: HashSet<_> = existing.iter().map(|var| node_id(var).to_owned()).collect();
    occupied.insert(model["workflow_id"].as_str().unwrap().to_owned());
    for root in model["body"].as_array().unwrap() {
        subtree(root, &mut |node| {
            assert!(occupied.insert(node_id(node).to_owned()));
        });
    }
    let mut pairs = HashMap::new();
    pair_copied_ids(&original, copy, &mut occupied, &mut pairs);
    let mut expected = original;
    rename(&mut expected, &pairs);
    let vars = actual["variables"].as_array().unwrap();
    let copied_vars = &vars[existing.len()..];
    let item_copies = loop_items(&expected);
    assert_eq!(copied_vars.len(), item_copies.len());
    let mut names: HashSet<_> = existing
        .iter()
        .map(|var| var["name"].as_str().unwrap())
        .collect();
    for var in copied_vars {
        assert!(item_copies.iter().any(|item| item == node_id(var)));
        assert_eq!(var["type"], "Text");
        assert_eq!(var["scope"], "local");
        assert!(names.insert(var["name"].as_str().unwrap()));
    }
    model["variables"]
        .as_array_mut()
        .unwrap()
        .extend_from_slice(copied_vars);
    siblings_mut(model, path).insert(index + 1, expected);
}

fn model_run(seed: u64, if_edits: bool) {
    let mut random = Generator(seed);
    let mut next_id = 0;
    let mut vars = output().as_array().unwrap().clone();
    vars.push(list("parts", "Parts"));
    let mut forest = vec![split("source", "parts", "first,second")];
    forest.extend((0..7).map(|_| random.tree(3, None, &mut next_id, &mut vars)));
    let raw = wire(json!(vars), json!(forest));
    let mut draft = Draft::new(editable(&raw));
    let mut model: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
    let mut undo: Vec<(Value, bool)> = Vec::new();
    let mut redo: Vec<Value> = Vec::new();
    for operation in 0..45 {
        let before = draft.workflow_bytes();
        let mut choices = Vec::new();
        sequences(&model["body"], &mut Vec::new(), &mut choices);
        let path = &choices[random.take(choices.len())];
        let nodes = siblings(&model, path);
        let index = random.take(nodes.len());
        let node = &nodes[index];
        let id = Id::new(node_id(node)).unwrap();
        let typed = node["kind"] == "if" && node["version"] == 2;
        match random.take(5) {
            0 if !undo.is_empty() => {
                let (restored, is_if) = undo.pop().unwrap();
                draft.undo().unwrap();
                if is_if {
                    redo.push(model);
                } else {
                    redo.clear();
                }
                model = restored;
            }
            1 if !redo.is_empty() => {
                draft.redo_if_edit().unwrap();
                undo.push((model, true));
                model = redo.pop().unwrap();
            }
            command if command >= 2 && (node["kind"] != "if" || typed && if_edits) => {
                draft.selected = Some(id.clone());
                let target = draft.action_target().unwrap();
                let mut expected = model.clone();
                let result = match command {
                    2 => {
                        let gap = random.take(nodes.len() + 1);
                        if gap == index || gap == index + 1 {
                            continue;
                        }
                        let sequence = siblings_mut(&mut expected, path);
                        let moved = sequence.remove(index);
                        sequence.insert(gap - usize::from(gap > index), moved);
                        let (sequence, _) = draft.root().locate(&id).unwrap();
                        let slot = sequence.target(gap).slot;
                        draft.move_action(&target, &slot)
                    }
                    3 => {
                        if id.as_str() == "source" {
                            continue;
                        }
                        let deleted = siblings_mut(&mut expected, path).remove(index);
                        let retired = loop_items(&deleted);
                        expected["variables"]
                            .as_array_mut()
                            .unwrap()
                            .retain(|var| !retired.iter().any(|old| old == node_id(var)));
                        draft.delete_action(&target)
                    }
                    _ => {
                        if id.as_str() == "source" || nodes.len() >= 9 {
                            continue;
                        }
                        let result = draft.duplicate_action(&target);
                        if result.is_ok() {
                            let actual: Value =
                                serde_json::from_slice(&draft.workflow_bytes()).unwrap();
                            copy_into_model(&mut expected, &actual, path, index);
                        }
                        result
                    }
                };
                if let Some(unbound) = first_unbound_loop(&expected) {
                    assert_eq!(
                        result,
                        Err(lensweft_editor::workflow::DraftEditError::Edit(
                            lensweft_editor::EditError::UnavailableBinding {
                                node: Id::new(&unbound).unwrap(),
                                variable: Id::new("parts").unwrap(),
                            }
                        )),
                        "seed {seed}, operation {operation}"
                    );
                    assert_eq!(draft.workflow_bytes(), before);
                } else {
                    result.unwrap_or_else(|error| {
                        panic!(
                            "seed {seed}, operation {operation}, edit {command}, {id:?}: {error:?}"
                        )
                    });
                    undo.push((model, typed));
                    redo.clear();
                    model = expected;
                }
            }
            _ => continue,
        }

        let actual = draft.workflow_bytes();
        assert_contents(&actual, &serde_json::to_vec(&model).unwrap());
        assert_eq!(draft.editor().undo_depth(), undo.len());
        assert_eq!(editable(&actual).to_bytes().unwrap(), actual);
    }
}

#[test]
fn if_generated_sibling_sequences_match_the_wire_model() {
    for seed in 1..=12 {
        model_run(seed * 1009, true);
    }
}

#[test]
fn old_loop_and_plain_steps_match_the_same_wire_model() {
    for seed in 1..=12 {
        model_run(seed * 1009, false);
    }
}
