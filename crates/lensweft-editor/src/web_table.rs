//! Saved JSON-to-table settings for the versioned HTTP GET profile.
use crate::{workflow::json_pointer::JsonPointer, Input, Scalar};
use serde_json::Value;
use std::collections::HashSet;

pub const MAX_PAGES: usize = 512;
pub const MAX_ROWS: usize = 100_000;
pub const MAX_COLUMNS: usize = 64;
pub const MAX_PAUSE_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellType {
    Text,
    Integer,
    Decimal,
    Boolean,
    UnixDate(i64),
    Json,
}

impl CellType {
    pub fn scalar(self) -> Scalar {
        match self {
            Self::Integer => Scalar::Integer,
            Self::Boolean => Scalar::Boolean,
            Self::UnixDate(_) => Scalar::Date,
            Self::Text | Self::Decimal | Self::Json => Scalar::Text,
        }
    }
}

pub struct Column {
    pub name: String,
    pub pointer: JsonPointer,
    pub kind: CellType,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pages {
    parameter: String,
    start: u32,
    offset: bool,
    pub max_pages: usize,
    pub pause_ms: u64,
    pub short_page: Option<usize>,
    pub stop_status: Option<u16>,
}

impl Pages {
    /// Append a single parameter to the confirmed path. Refuse ambiguous query
    /// names, including an encoded spelling that a server may decode twice.
    pub fn path(&self, base: &str, index: usize, rows: usize) -> Option<String> {
        if index >= self.max_pages || rows > MAX_ROWS || (index == 0 && rows != 0) {
            return None;
        }
        let query = base.split_once('?').map(|(_, query)| query);
        if query.is_some_and(|query| {
            query.contains(';')
                || query.split('&').any(|part| {
                    let name = part.split_once('=').map_or(part, |(key, _)| key);
                    name.contains('%') || name.eq_ignore_ascii_case(&self.parameter)
                })
        }) {
            return None;
        }
        let advance = if self.offset { rows } else { index };
        let number = self.start.checked_add(u32::try_from(advance).ok()?)?;
        let join = if query.is_some() { '&' } else { '?' };
        Some(format!("{base}{join}{}={number}", self.parameter))
    }

    pub fn widest_path(&self, base: &str) -> Option<String> {
        let rows = if self.offset && self.max_pages > 1 {
            MAX_ROWS
        } else {
            0
        };
        self.path(base, self.max_pages - 1, rows)
    }

    fn read(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let number = |key| u32::try_from(object.get(key)?.as_u64()?).ok();
        let parameter = object.get("parameter")?.as_str()?;
        if parameter.is_empty()
            || parameter.len() > 32
            || !parameter
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        let offset = match object.get("mode")?.as_str()? {
            "page" if !object.contains_key("stride") => false,
            "offset" => {
                if object.contains_key("stride")
                    && !(1..=MAX_ROWS as u32).contains(&number("stride")?)
                {
                    return None;
                }
                true
            }
            _ => return None,
        };
        let max_pages = usize::try_from(number("max_pages")?).ok()?;
        let pause_ms = object.get("pause_ms")?.as_u64()?;
        let start = number("start")?;
        if !(1..=MAX_PAGES).contains(&max_pages) || pause_ms > MAX_PAUSE_MS {
            return None;
        }
        let farthest = if offset { MAX_ROWS } else { max_pages - 1 };
        start.checked_add(u32::try_from(farthest).ok()?)?;
        let short_page = match object.get("short_page") {
            Some(value) => {
                let size = usize::try_from(value.as_u64()?).ok()?;
                Some((1..=MAX_ROWS).contains(&size).then_some(size)?)
            }
            None => None,
        };
        let stop_status = match object.get("stop_status") {
            Some(value) => {
                let status = u16::try_from(value.as_u64()?).ok()?;
                Some((400..=599).contains(&status).then_some(status)?)
            }
            None => None,
        };
        if object.keys().any(|key| {
            !matches!(
                key.as_str(),
                "mode"
                    | "parameter"
                    | "start"
                    | "stride"
                    | "max_pages"
                    | "pause_ms"
                    | "short_page"
                    | "stop_status"
            )
        }) {
            return None;
        }
        Some(Self {
            parameter: parameter.into(),
            start,
            offset,
            max_pages,
            pause_ms,
            short_page,
            stop_status,
        })
    }
}

pub struct Projection {
    pub list: JsonPointer,
    pub columns: Vec<Column>,
    pub max_rows: usize,
    pub pages: Option<Pages>,
}

impl Projection {
    pub fn from_input(input: Option<&Input>) -> Option<Self> {
        let Some(Input::Json(value)) = input else {
            return None;
        };
        Self::read(value.as_value())
    }

    pub fn read(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "list" | "columns" | "max_rows" | "pages"))
        {
            return None;
        }
        let list = JsonPointer::parse(object.get("list")?.as_str()?).ok()?;
        let max_rows = usize::try_from(object.get("max_rows")?.as_u64()?).ok()?;
        let fields = object.get("columns")?.as_array()?;
        if !(1..=MAX_ROWS).contains(&max_rows) || !(1..=MAX_COLUMNS).contains(&fields.len()) {
            return None;
        }
        let mut names = HashSet::new();
        let mut columns = Vec::with_capacity(fields.len());
        for field in fields {
            let object = field.as_object()?;
            let name = object.get("name")?.as_str()?;
            if name.trim() != name
                || name.is_empty()
                || name.len() > 128
                || name.chars().any(char::is_control)
                || !names.insert(name)
            {
                return None;
            }
            let pointer = JsonPointer::parse(object.get("path")?.as_str()?).ok()?;
            let kind = match object.get("type")?.as_str()? {
                "text" => CellType::Text,
                "integer" => CellType::Integer,
                "decimal" => CellType::Decimal,
                "boolean" => CellType::Boolean,
                "json" => CellType::Json,
                "unix_date" => {
                    let offset = object.get("utc_offset_minutes")?.as_i64()?;
                    if !(-840..=840).contains(&offset) {
                        return None;
                    }
                    CellType::UnixDate(offset)
                }
                _ => return None,
            };
            if object.len()
                != if matches!(kind, CellType::UnixDate(_)) {
                    4
                } else {
                    3
                }
            {
                return None;
            }
            columns.push(Column {
                name: name.into(),
                pointer,
                kind,
            });
        }
        let pages = match object.get("pages") {
            Some(value) => Some(Pages::read(value)?),
            None => None,
        };
        Some(Self {
            list,
            columns,
            max_rows,
            pages,
        })
    }
}
