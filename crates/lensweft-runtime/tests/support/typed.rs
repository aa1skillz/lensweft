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

/// The names of a pair, how each side is read, and whether extra spaces count.
pub type Pair<'a> = ([&'a str; 2], [Json; 2], bool);

/// `columns` are those to add; none for all.
pub fn typed_join(
    node: &str,
    tables: [&str; 2],
    pairs: &[Pair<'_>],
    [alone, several]: [&str; 2],
    columns: Option<&[&str]>,
    [to, unmatched]: [&str; 2],
) -> Json {
    let pairs: Vec<_> = pairs
        .iter()
        .map(|([left, right], compare, ignore_spaces)| {
            json!({"left":plain(tables[0], left),"right":plain(tables[1], right),
                "compare":{"left":compare[0],"right":compare[1],"ignore_spaces":ignore_spaces}})
        })
        .collect();
    let columns = match columns {
        Some(names) => names.iter().map(|name| plain(tables[1], name)).collect(),
        None => json!("all"),
    };
    let options = json!({"pairs":pairs,"alone":alone,"several":several,"columns":columns});
    version_2(step(
        node,
        "data.join",
        json!({"left":from(tables[0]),"right":from(tables[1]),"options":literal("JSON", options)}),
        json!({"table":to,"unmatched":unmatched}),
    ))
}

/// A calculation of a group: "count_rows", or another one with its column.
pub fn work(table: &str, name: &str, work: &str, of: Option<(&str, &Json)>) -> Json {
    // An average is "average 2" here, with its decimal places.
    let (work, decimals) = work.split_once(' ').unwrap_or((work, ""));
    let mut value = json!({"name":name,"work":work});
    if let Some((column, compare)) = of {
        value["column"] = plain(table, column);
        value["compare"] = compare.clone();
    }
    if !decimals.is_empty() {
        value["decimals"] = json!(decimals);
    }
    value
}

/// `keys` are a name, whether to ignore case and whether to ignore spaces.
pub fn typed_group(
    node: &str,
    table: &str,
    keys: &[(&str, bool, bool)],
    [empty, unfit]: [&str; 2],
    calculations: &[Json],
    to: &str,
) -> Json {
    let keys: Vec<_> = keys
        .iter()
        .map(|(name, case, spaces)| {
            json!({"column":plain(table, name),"ignore_case":case,"ignore_spaces":spaces})
        })
        .collect();
    let options = json!({"keys":keys,"empty":empty,"unfit":unfit,"calculations":calculations});
    version_2(step(
        node,
        "data.group",
        json!({"table":from(table),"options":literal("JSON", options)}),
        json!({"table":to}),
    ))
}

/// A column of Map columns that is there, or a part of a text.
pub fn cell(table: &str, name: &str) -> Json {
    json!({"kind":"cell","column":plain(table, name)})
}

/// A number in a calculation.
pub fn number_cell(table: &str, name: &str, compare: &Json) -> Json {
    json!({"kind":"cell","column":plain(table, name),"compare":compare})
}

pub fn calculation([left, right]: [&Json; 2], operator: &str, decimals: &str) -> Json {
    json!({"kind":"calculation","left":left,"operator":operator,"right":right,
        "decimals":decimals})
}

/// `columns` are a name, or "" to keep the present one, with its value.
pub fn typed_columns(
    node: &str,
    table: &str,
    [others, unfit]: [&str; 2],
    columns: &[(&str, Json)],
    to: &str,
) -> Json {
    let columns: Vec<_> = columns
        .iter()
        .map(|(name, value)| json!({"name":name,"value":value}))
        .collect();
    let options = json!({"others":others,"unfit":unfit,"columns":columns});
    version_2(step(
        node,
        "data.map_columns",
        json!({"table":from(table),"options":literal("JSON", options)}),
        json!({"table":to}),
    ))
}

/// `no_row` is None to refuse. `result` is the column of the cell to give.
pub fn typed_lookup(
    node: &str,
    table: &str,
    rule_match: &str,
    rules: &[Json],
    (result, no_row, several): (&str, Option<&str>, &str),
    to: &str,
) -> Json {
    let no_row = match no_row {
        Some(text) => json!({"kind":"give","text":text}),
        None => json!({"kind":"refuse"}),
    };
    let options = json!({"match":rule_match,"rules":rules,"result":plain(table, result),
        "no_row":no_row,"several":several});
    version_2(step(
        node,
        "data.lookup",
        json!({"table":from(table),"options":literal("JSON", options)}),
        json!({"value":to}),
    ))
}
