// Saved table steps as the workflow file holds them, with synthetic columns.
use lensweft_editor::{workflow::column_identity::ColumnRef, Id};
use lensweft_runtime::{csv::DataTable, runtime_v1::*};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

pub fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

pub fn literal(ty: &str, value: Json) -> Json {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

pub fn from(name: &str) -> Json {
    json!({"kind":"variable","id":name})
}

pub fn column(table: &str, name: &str) -> ColumnRef {
    ColumnRef::new(id(table), "p".into(), "s".into(), "r".into(), name.into()).unwrap()
}

fn text(value: &str) -> Json {
    json!({"type":"Text","value":value})
}

fn tagged(table: &str, name: &str) -> Json {
    json!({"type":"Record","value":{"table_id":text(table),"provider_id":text("p"),
        "schema_id":text("s"),"schema_revision":text("r"),"column_id":text(name)}})
}

pub fn step(node: &str, action: &str, inputs: Json, outputs: Json) -> Json {
    json!({"id":node,"kind":"action","action":action,"version":1,"inputs":inputs,"outputs":outputs})
}

pub fn read(node: &str, path: &str, to: &str) -> Json {
    step(
        node,
        "csv.read",
        json!({"path":literal("FilePath", json!(path)),"encoding":literal("Text", json!("utf-8")),
            "delimiter":literal("Text", json!(","))}),
        json!({"table":to}),
    )
}

/// A read step whose path, or folder, comes from `input`.
pub fn read_from(node: &str, action: &str, input: Json, to: &str) -> Json {
    let (key, output) = match action {
        "csv.read" => return with_path(read(node, "", to), input),
        "excel.read_file" => ("path", "table"),
        "file.read_text" => ("path", "text"),
        "file.checksum" => ("path", "sha256"),
        "file.info" => ("path", "info"),
        "file.exists" => ("path", "exists"),
        "file.list" => ("folder", "files"),
        _ => panic!("no read step {action}"),
    };
    let mut inputs = json!({});
    inputs[key] = input;
    if action == "file.read_text" {
        inputs["encoding"] = literal("Text", json!("utf-8"));
    }
    if action == "excel.read_file" {
        inputs["sheet"] = literal("Text", json!("Data"));
    }
    let mut outputs = json!({});
    outputs[output] = json!(to);
    step(node, action, inputs, outputs)
}

fn with_path(mut step: Json, input: Json) -> Json {
    step["inputs"]["path"] = input;
    step
}

pub fn each(node: &str, items: &str, item: &str, body: Vec<Json>) -> Json {
    json!({"id":node,"kind":"for_each","items":items,"item":item,"body":body})
}

pub fn rules(table: &str, rules: &[(&str, &str, &str)]) -> Json {
    let all: Vec<_> = rules
        .iter()
        .map(|(name, op, text)| {
            json!({"column":{"table_id":table,"provider_id":"p","schema_id":"s",
                "schema_revision":"r","column_id":name},"op":op,"text":text})
        })
        .collect();
    literal("JSON", json!({ "all": all }))
}

pub fn filter(node: &str, table: &str, all: &[(&str, &str, &str)], to: &str) -> Json {
    step(
        node,
        "data.filter",
        json!({"table":from(table),"condition":rules(table, all)}),
        json!({"table":to}),
    )
}

pub fn sort(node: &str, table: &str, keys: &[(&str, &str)], to: &str) -> Json {
    let keys: Vec<_> = keys
        .iter()
        .map(|(name, direction)| {
            json!({"type":"Record","value":{"column":tagged(table, name),"direction":text(direction)}})
        })
        .collect();
    step(
        node,
        "data.sort",
        json!({"table":from(table),"columns":literal("List", json!(keys))}),
        json!({"table":to}),
    )
}

pub fn keys(table: &str, names: &[&str]) -> Json {
    let keys: Vec<_> = names.iter().map(|name| tagged(table, name)).collect();
    literal("List", json!(keys))
}

pub fn group(node: &str, table: &str, names: &[&str], count: &str, to: &str) -> Json {
    step(
        node,
        "data.group",
        json!({"table":from(table),"keys":keys(table, names),
            "aggregations":literal("JSON", json!({"op":"count_rows","alias":count}))}),
        json!({"table":to}),
    )
}

pub fn pairs(left: &str, right: &str, names: &[(&str, &str)]) -> Json {
    let pairs: Vec<_> = names
        .iter()
        .map(|(a, b)| {
            json!({"type":"Record","value":{"left":tagged(left, a),"right":tagged(right, b)}})
        })
        .collect();
    literal("List", json!(pairs))
}

/// `variables` are (id, type, scope).
pub fn wire(variables: &[(&str, &str, &str)], body: Vec<Json>) -> Vec<u8> {
    let variables: Vec<_> = variables
        .iter()
        .map(|(id, ty, scope)| json!({"id":id,"name":id,"type":ty,"scope":scope}))
        .collect();
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"demo","name":"Tables","revision":7,
        "variables":variables,"resources":[],"subflows":[],"layout":{"positions":{}},"body":body
    }))
    .unwrap()
}

pub fn run_key(wire: &[u8]) -> RunKey {
    let document: Json = serde_json::from_slice(wire).expect("saved workflow JSON");
    RunKey {
        workflow_id: id("demo"),
        revision: document["revision"].as_u64().expect("workflow revision"),
        revision_hash: Sha256::digest(wire).into(),
        generation: 3,
    }
}

pub struct Run<'a> {
    pub wire: &'a [u8],
    pub columns: &'a Columns,
    pub files: &'a dyn FileHost,
    pub stop: &'a StopSignal,
    pub inputs: HashMap<Id, Value>,
}

impl Run<'_> {
    pub fn report(&self) -> RunReport {
        self.watched(&|_| {})
    }

    pub fn watched(&self, deliver: &dyn Fn(StepUpdate)) -> RunReport {
        self.watched_with_key(run_key(self.wire), deliver)
    }

    /// The host captures the new revision after an editor command.
    pub fn watched_with_key(&self, key: RunKey, deliver: &dyn Fn(StepUpdate)) -> RunReport {
        run_with(
            Request {
                workflow: self.wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &self.inputs,
                control: &self.stop.control(),
                deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
            },
            Host {
                columns: self.columns,
                files: self.files,
                ..Host::default()
            },
            deliver,
        )
    }
}

/// One line for the header and one per row, cells joined by `|`.
pub fn show(table: &DataTable) -> Vec<String> {
    let header: Vec<_> = table.columns().map(|c| c.name.to_owned()).collect();
    std::iter::once(header.join("|"))
        .chain(table.rows().iter().map(|row| row.cells().join("|")))
        .collect()
}

pub fn output(report: &RunReport, name: &str) -> Vec<String> {
    let value = report.outputs.iter().find(|(key, _)| key.as_str() == name);
    match value {
        Some((_, Value::Table(table))) => show(table),
        _ => panic!("no table in {name}: {:?}", report.terminal),
    }
}
