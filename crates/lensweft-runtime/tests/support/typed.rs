// Sort and Filter version 2 as the workflow file holds them.
use crate::tables::{from, literal, step};
use serde_json::{json, Value as Json};

pub fn text(ignore_case: bool) -> Json {
    json!({"kind":"text","ignore_case":ignore_case})
}

pub fn number(decimal: &str, group: &str) -> Json {
    json!({"kind":"number","decimal":decimal,"group":group})
}

pub fn date(pattern: &str) -> Json {
    json!({"kind":"date","pattern":pattern})
}

/// The token of a column that is saved with its name.
pub fn token(name: &str) -> String {
    let serial = name.bytes().fold(7_u64, |n, b| n * 31 + u64::from(b));
    format!("column_p_{serial:016x}:{name}")
}

fn plain(table: &str, name: &str) -> Json {
    json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r",
        "column_id":token(name)})
}

fn tagged(value: &Json) -> Json {
    match value {
        Json::Object(fields) => {
            let fields: serde_json::Map<_, _> =
                fields.iter().map(|(k, v)| (k.clone(), tagged(v))).collect();
            json!({"type":"Record","value":fields})
        }
        Json::Bool(_) => json!({"type":"Boolean","value":value}),
        _ => json!({"type":"Text","value":value}),
    }
}

fn version_2(mut step: Json) -> Json {
    step["version"] = json!(2);
    step
}

pub fn typed_sort(node: &str, table: &str, keys: &[(&str, &str, Json)], to: &str) -> Json {
    let keys: Vec<_> = keys
        .iter()
        .map(|(name, direction, compare)| {
            tagged(&json!({"column":plain(table, name),"direction":direction,"compare":compare}))
        })
        .collect();
    version_2(step(
        node,
        "data.sort",
        json!({"table":from(table),"columns":literal("List", json!(keys))}),
        json!({"table":to}),
    ))
}

pub fn typed(value: &str) -> Json {
    json!({"kind":"literal","value":value})
}

pub fn rule(table: &str, name: &str, compare: &Json, op: &str, values: &[Json]) -> Json {
    json!({"column":plain(table, name),"compare":compare,"op":op,"values":values})
}

pub fn typed_filter(
    node: &str,
    table: &str,
    [rule_match, rows]: [&str; 2],
    rules: &[Json],
    to: &str,
) -> Json {
    let condition = json!({"match":rule_match,"rows":rows,"rules":rules});
    version_2(step(
        node,
        "data.filter",
        json!({"table":from(table),"condition":literal("JSON", condition)}),
        json!({"table":to}),
    ))
}
