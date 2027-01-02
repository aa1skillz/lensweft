//! What an action looks like: the glyph names the action, the family names the
//! kind of value it works on. Presentation only.
use crate::style::{Family, Icon};

pub(in crate::studio) fn compare_tables() -> Icon {
    Icon::Equal
}

/// Actions the catalog gives a general or an unbundled icon name.
pub(in crate::studio) fn glyph(id: &str) -> Option<Icon> {
    Some(match id {
        "data.filter" => Icon::Filter,
        "data.sort" => Icon::Sort,
        "data.group" => Icon::Group,
        "data.join" => Icon::Combine,
        "text.trim" => Icon::Trim,
        "text.replace" => Icon::Replace,
        "text.regex" => Icon::Regex,
        "text.index_of" => Icon::TextIndex,
        "text.length" => Icon::Hash,
        "text.count" => Icon::Calculator,
        "text.repeat" => Icon::Refresh,
        "text.split" => Icon::Split,
        "text.join" => Icon::Combine,
        "data.deduplicate" => Icon::Deduplicate,
        "number.compare" | "text.compare" => Icon::Equal,
        "text.sanitize_filename" => Icon::RenameFile,
        "control.if" => Icon::Branch,
        "control.try" => Icon::Shield,
        "control.stop" => Icon::Stop,
        "control.break" => Icon::Redo,
        "control.continue" => Icon::Right,
        "control.for_each" => Icon::Refresh,
        "script.javascript" | "script.python" => Icon::Code,
        _ if id.starts_with("number.") => Icon::Calculator,
        _ if id.starts_with("list.") => Icon::List,
        _ if id.starts_with("boolean.") => Icon::Toggle,
        _ => return None,
    })
}

pub(in crate::studio) fn family(id: &str) -> Family {
    match id.split_once('.').map_or(id, |(family, _)| family) {
        _ if matches!(id, "data.parse_json" | "data.extract_json") => Family::Text,
        "excel" | "csv" | "data" => Family::Table,
        "text" | "clipboard" => Family::Text,
        "number" | "date" => Family::Number,
        "control" | "boolean" | "list" => Family::Logic,
        "file" | "pdf" => Family::File,
        _ if id == "script.python" => Family::Logic,
        _ if id == "system.log" => Family::Text,
        _ => Family::Neutral,
    }
}
