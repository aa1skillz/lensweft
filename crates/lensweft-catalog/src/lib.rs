//! Offline descriptor metadata only. No executor, adapter checks or permission grants.
#![forbid(unsafe_code)]

use std::sync::LazyLock;

mod excel_v36;
mod v37;
pub use excel_v36::{
    EXCEL_PRINT_PAPER_CHOICES, EXCEL_READ_CELL_ID, EXCEL_READ_CELL_TYPED_VERSION,
    EXCEL_SET_PRINT_AREA_AUTHORING_VERSION, EXCEL_SET_PRINT_AREA_ID, EXCEL_WRITE_CELL_ID,
    EXCEL_WRITE_CELL_TYPED_VERSION,
};

pub use v37::{
    v37_date_fields, v37_list_fields, v37_scalar_fields, v37_text_fields, TEXT_PAD_SIDES,
    V37_DATE_IDS, V37_LIST_IDS, V37_SCALAR_IDS, V37_TEXT_IDS,
};

#[rustfmt::skip]
mod form_choices;
#[rustfmt::skip]
mod generated;
use generated::{
    DATE_BOUNDARY_END_OF_MONTH, DATE_BOUNDARY_START_OF_MONTH, SYSTEM_WAIT_MILLISECONDS_ENTRY,
};
pub use generated::{ENTRIES, FILE_WRITE_TEXT_FAIL_IF_EXISTS, FILE_WRITE_TEXT_UTF8};

pub const TEXT_CASE_MODES: &[&str] = &["upper", "lower"];
pub const TEXT_LENGTH_UNITS: &[&str] = &["unicode_scalar"];
pub const TEXT_TRANSFORM_MAX_BYTES: usize = 8192;

/// Exact directed V36 profiles; descriptor information alone grants no execution.
pub fn text_transform_fields(id: &str, version: u32) -> Option<[&'static Field; 3]> {
    let (option, choices, output, ty) = match (id, version) {
        ("text.length", 1) => ("unit", TEXT_LENGTH_UNITS, "length", FieldType::Integer),
        ("text.case", 1) => ("mode", TEXT_CASE_MODES, "text", FieldType::Text),
        _ => return None,
    };
    let Kind::Action(action) = &resolve(id, Some(version)).ok()?.kind else {
        return None;
    };
    let [source, setting, destination] = action.fields else {
        return None;
    };
    let exact = |field: &Field, key, role, ty, choices| {
        field.key == key
            && field.role == role
            && field.ty == ty
            && field.required
            && field.choices == choices
    };
    (action.effect == Effect::Pure
        && action.version == 1
        && action.capabilities.is_empty()
        && exact(
            source,
            "text",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        )
        && exact(
            setting,
            option,
            Role::Input,
            FieldType::Text,
            Choices::Known(choices),
        )
        && exact(destination, output, Role::Output, ty, Choices::Unspecified))
    .then_some([source, setting, destination])
}

/// Owner V35: exact bounded Text comparison authoring contract.
pub const TEXT_COMPARE_ID: &str = "text.compare";
pub const TEXT_COMPARE_OPERATORS: &[&str] = &["eq", "ne", "contains", "starts_with", "ends_with"];
pub const TEXT_COMPARE_MAX_BYTES: usize = 8192;

/// One directed canonical descriptor; never a runtime grant.
pub fn text_compare_fields() -> Option<[&'static Field; 4]> {
    let entry = resolve(TEXT_COMPARE_ID, Some(1)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    let [left, right, operator, result] = action.fields else {
        return None;
    };
    let exact = |field: &Field, key, role, ty, choices| {
        field.key == key
            && field.role == role
            && field.ty == ty
            && field.required
            && field.choices == choices
    };
    (action.version == 1
        && action.effect == Effect::Pure
        && action.capabilities.is_empty()
        && exact(
            left,
            "left",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        )
        && exact(
            right,
            "right",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        )
        && exact(
            operator,
            "operator",
            Role::Input,
            FieldType::Text,
            Choices::Known(TEXT_COMPARE_OPERATORS),
        )
        && exact(
            result,
            "result",
            Role::Output,
            FieldType::Boolean,
            Choices::Unspecified,
        ))
    .then_some([left, right, operator, result])
}

pub const NUMBER_COMPARE_OPERATORS: &[&str] = &["eq", "ne", "lt", "le", "gt", "ge"];

pub const TEXT_JOIN_ID: &str = "text.join";

pub const SYSTEM_WAIT_ID: &str = "system.wait";
/// Authoring profile version, not a workflow schema version or an execution grant.
pub const SYSTEM_WAIT_MILLISECONDS_VERSION: u32 = 2;

pub const DATA_EXTRACT_JSON_ID: &str = "data.extract_json";
/// V2 is the exact closed JSON Pointer profile, not V1 opaque Path.
pub const DATA_EXTRACT_JSON_POINTER_VERSION: u32 = 2;

const DATA_EXTRACT_JSON_V2_FIELDS: [Field; 3] = [
    Field {
        key: "value",
        role: Role::Input,
        ty: FieldType::JSON,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "path",
        role: Role::Input,
        ty: FieldType::Text,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "value",
        role: Role::Output,
        ty: FieldType::JSON,
        required: true,
        choices: Choices::Unspecified,
    },
];

static DATA_EXTRACT_JSON_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(DATA_EXTRACT_JSON_ID).expect("Extract JSON v1 catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have a versioned profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Pure);
    assert!(action.capabilities.is_empty());
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: DATA_EXTRACT_JSON_POINTER_VERSION,
            effect: Effect::Pure,
            capabilities: action.capabilities,
            fields: &DATA_EXTRACT_JSON_V2_FIELDS,
        }),
    }
});

pub const DATA_SORT_ID: &str = "data.sort";
pub const DATA_FILTER_ID: &str = "data.filter";
/// V2 stores in each key and rule how it compares: Text, Number or Date.
/// It has the fields of V1; only the content of the two settings differs.
pub const TYPED_TABLE_VERSION: u32 = 2;

fn typed_table(id: &str) -> Entry {
    let fields = |action: &Action| action.fields;
    typed_profile(id, TYPED_TABLE_VERSION, fields)
}

pub const DATA_JOIN_ID: &str = "data.join";
pub const DATA_GROUP_ID: &str = "data.group";
pub const DATA_MAP_COLUMNS_ID: &str = "data.map_columns";
pub const DATA_LOOKUP_ID: &str = "data.lookup";
/// V2 has one setting: the keys and calculations of a Group, or the list of
/// columns.
pub static TYPED_GROUP_FIELDS: [Field; 3] = [
    typed_field("table", Role::Input, FieldType::DataTable),
    typed_field("options", Role::Input, FieldType::JSON),
    typed_field("table", Role::Output, FieldType::DataTable),
];

/// V2 finds a row with rules and gives the text of one of its cells.
pub static TYPED_LOOKUP_FIELDS: [Field; 3] = [
    typed_field("table", Role::Input, FieldType::DataTable),
    typed_field("options", Role::Input, FieldType::JSON),
    typed_field("value", Role::Output, FieldType::Text),
];

const fn typed_field(key: &'static str, role: Role, ty: FieldType) -> Field {
    Field {
        key,
        role,
        ty,
        required: true,
        choices: Choices::Unspecified,
    }
}

/// V2 keeps its two tables and results. One setting says which rows belong
/// together, what happens to the others and which columns are added.
pub const TYPED_JOIN_VERSION: u32 = 2;

pub static TYPED_JOIN_FIELDS: [Field; 5] = [
    typed_field("left", Role::Input, FieldType::DataTable),
    typed_field("right", Role::Input, FieldType::DataTable),
    typed_field("options", Role::Input, FieldType::JSON),
    typed_field("table", Role::Output, FieldType::DataTable),
    typed_field("unmatched", Role::Output, FieldType::DataTable),
];

/// A later version of a pure step: only its number and its fields differ.
fn typed_profile(id: &str, version: u32, fields: impl Fn(&Action) -> &'static [Field]) -> Entry {
    let original = lookup(id).expect("v1 catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have a versioned profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Pure);
    assert!(action.capabilities.is_empty());
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version,
            effect: Effect::Pure,
            capabilities: action.capabilities,
            fields: fields(action),
        }),
    }
}

static DATA_SORT_V2: LazyLock<Entry> = LazyLock::new(|| typed_table(DATA_SORT_ID));
static DATA_FILTER_V2: LazyLock<Entry> = LazyLock::new(|| typed_table(DATA_FILTER_ID));
static DATA_GROUP_V2: LazyLock<Entry> =
    LazyLock::new(|| typed_profile(DATA_GROUP_ID, TYPED_TABLE_VERSION, |_| &TYPED_GROUP_FIELDS));
static DATA_MAP_COLUMNS_V2: LazyLock<Entry> = LazyLock::new(|| {
    typed_profile(DATA_MAP_COLUMNS_ID, TYPED_TABLE_VERSION, |_| {
        &TYPED_GROUP_FIELDS
    })
});
static DATA_LOOKUP_V2: LazyLock<Entry> = LazyLock::new(|| {
    typed_profile(DATA_LOOKUP_ID, TYPED_TABLE_VERSION, |_| {
        &TYPED_LOOKUP_FIELDS
    })
});
pub const COMPARE_VERSION: u32 = 3;
pub static COMPARE_FIELDS: [Field; 4] = [
    typed_field("left", Role::Input, FieldType::DataTable),
    typed_field("right", Role::Input, FieldType::DataTable),
    typed_field("options", Role::Input, FieldType::JSON),
    typed_field("table", Role::Output, FieldType::DataTable),
];

static DATA_JOIN_V3: LazyLock<Entry> = LazyLock::new(|| Entry {
    title: Titles {
        en: "Compare tables",
        vi: "So sánh bảng",
    },
    aliases: &[
        "compare",
        "reconcile",
        "differences",
        "match",
        "đối soát",
        "so sánh",
        "chênh lệch",
    ],
    ..typed_profile(DATA_JOIN_ID, COMPARE_VERSION, |_| &COMPARE_FIELDS)
});

static DATA_JOIN_V2: LazyLock<Entry> =
    LazyLock::new(|| typed_profile(DATA_JOIN_ID, TYPED_JOIN_VERSION, |_| &TYPED_JOIN_FIELDS));

pub const TEXT_FORMAT_ID: &str = "text.format";
/// One setting holds typed text and variables in their order. V1 has a template
/// and a Record instead.
pub const TEXT_FORMAT_PIECES_VERSION: u32 = 2;
static TEXT_FORMAT_FIELDS: [Field; 2] = [
    typed_field("pieces", Role::Input, FieldType::JSON),
    typed_field("text", Role::Output, FieldType::Text),
];
static TEXT_FORMAT_V2: LazyLock<Entry> = LazyLock::new(|| {
    typed_profile(TEXT_FORMAT_ID, TEXT_FORMAT_PIECES_VERSION, |_| {
        &TEXT_FORMAT_FIELDS
    })
});

pub const DATE_NOW_ID: &str = "date.now";
/// The day of today and nothing else, in the time zone of the computer.
pub const DATE_TODAY_VERSION: u32 = 2;
static DATE_TODAY: LazyLock<Entry> = LazyLock::new(|| Entry {
    title: Titles {
        en: "Get today's date",
        vi: "Lấy ngày hôm nay",
    },
    aliases: &[
        "date.now",
        "Get today's date",
        "Lấy ngày hôm nay",
        "today",
        "hôm nay",
    ],
    kind: Kind::Action(Action {
        version: DATE_TODAY_VERSION,
        effect: Effect::Read,
        capabilities: &[],
        fields: &[Field {
            key: "date",
            role: Role::Output,
            ty: FieldType::Date,
            required: true,
            choices: Choices::Unspecified,
        }],
    }),
    ..*lookup(DATE_NOW_ID).expect("date.now v1 catalog row")
});

pub const HTTP_REQUEST_ID: &str = "http.request";
/// Only reads (GET). The server and the connection are written in the step, so
/// that no data of a run can choose where it is sent.
pub const HTTP_GET_VERSION: u32 = 2;
pub const HTTP_TABLE_VERSION: u32 = 3;
pub const fn is_http_get_version(version: u32) -> bool {
    matches!(version, HTTP_GET_VERSION | HTTP_TABLE_VERSION)
}
const WEB_HOST: Field = typed_field("host", Role::Input, FieldType::Text);
const WEB_PATH: Field = typed_field("path", Role::Input, FieldType::Text);
// The ID of a connection. Its secret is never in a workflow.
const WEB_CONNECTION: Field = Field {
    required: false,
    ..typed_field("connection", Role::Input, FieldType::Text)
};
// Whole seconds.
const WEB_TIMEOUT: Field = Field {
    required: false,
    ..typed_field("timeout", Role::Input, FieldType::Integer)
};
static HTTP_GET_FIELDS: [Field; 5] = [
    WEB_HOST,
    WEB_PATH,
    WEB_CONNECTION,
    WEB_TIMEOUT,
    typed_field("text", Role::Output, FieldType::Text),
];
static HTTP_GET: LazyLock<Entry> = LazyLock::new(|| Entry {
    title: Titles {
        en: "Send HTTP request",
        vi: "Gửi yêu cầu HTTP",
    },
    aliases: &[
        "http.request",
        "Send HTTP request",
        "Gửi yêu cầu HTTP",
        "Read from a web service",
        "Đọc từ dịch vụ web",
        "HTTP GET",
        "API",
    ],
    kind: Kind::Action(Action {
        version: HTTP_GET_VERSION,
        effect: Effect::Read,
        capabilities: &["network.request"],
        fields: &HTTP_GET_FIELDS,
    }),
    ..*lookup(HTTP_REQUEST_ID).expect("http.request v1 catalog row")
});

static HTTP_TABLE_FIELDS: [Field; 6] = [
    WEB_HOST,
    WEB_PATH,
    WEB_CONNECTION,
    WEB_TIMEOUT,
    typed_field("projection", Role::Input, FieldType::JSON),
    typed_field("table", Role::Output, FieldType::DataTable),
];
static HTTP_TABLE: LazyLock<Entry> = LazyLock::new(|| Entry {
    title: Titles {
        en: "Read web results into a table",
        vi: "Đọc kết quả web thành bảng",
    },
    kind: Kind::Action(Action {
        version: HTTP_TABLE_VERSION,
        effect: Effect::Read,
        capabilities: &["network.request"],
        fields: &HTTP_TABLE_FIELDS,
    }),
    ..*HTTP_GET
});

pub const SYSTEM_CONFIRM_ID: &str = "system.confirm";
/// Authoring profile only, not permission to prompt or execute.
pub const SYSTEM_CONFIRM_AUTHORING_VERSION: u32 = 2;

const SYSTEM_CONFIRM_V2_FIELDS: [Field; 3] = [
    Field {
        key: "message",
        role: Role::Input,
        ty: FieldType::Text,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "timeout",
        role: Role::Input,
        ty: FieldType::Duration,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "approved",
        role: Role::Output,
        ty: FieldType::Boolean,
        required: true,
        choices: Choices::Unspecified,
    },
];

static SYSTEM_CONFIRM_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(SYSTEM_CONFIRM_ID).expect("Confirm v1 signed catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have an authoring profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Conditional);
    assert_eq!(action.capabilities, &["user.prompt"]);
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: SYSTEM_CONFIRM_AUTHORING_VERSION,
            effect: Effect::Conditional,
            capabilities: action.capabilities,
            fields: &SYSTEM_CONFIRM_V2_FIELDS,
        }),
    }
});

pub const FILE_RENAME_ID: &str = "file.rename";
/// Inert authoring only, not permission to inspect, rename or access a file.
pub const FILE_RENAME_AUTHORING_VERSION: u32 = 2;

const FILE_RENAME_V2_FIELDS: [Field; 4] = [
    Field {
        key: "source",
        role: Role::Input,
        ty: FieldType::FilePath,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "name",
        role: Role::Input,
        ty: FieldType::Text,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "collision",
        role: Role::Input,
        ty: FieldType::Text,
        required: true,
        choices: Choices::Unconfirmed,
    },
    Field {
        key: "file",
        role: Role::Output,
        ty: FieldType::FilePath,
        required: true,
        choices: Choices::Unspecified,
    },
];
static FILE_RENAME_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(FILE_RENAME_ID).expect("Rename v1 signed catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have an authoring profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Mutation);
    assert_eq!(action.capabilities, &["file.write", "file.delete"]);
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: FILE_RENAME_AUTHORING_VERSION,
            effect: Effect::Mutation,
            capabilities: action.capabilities,
            fields: &FILE_RENAME_V2_FIELDS,
        }),
    }
});

pub const SYSTEM_REQUEST_INPUT_ID: &str = "system.request_input";
/// Exact authoring descriptor; not permission to prompt or execute.
pub const SYSTEM_REQUEST_INPUT_VERSION: u32 = 2;

static SYSTEM_REQUEST_INPUT_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(SYSTEM_REQUEST_INPUT_ID).expect("Request Input v1 signed catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have an authoring profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Conditional);
    assert_eq!(action.capabilities, &["user.prompt"]);
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: SYSTEM_REQUEST_INPUT_VERSION,
            effect: Effect::Conditional,
            capabilities: action.capabilities,
            fields: action.fields,
        }),
    }
});

/// Set variable v2 uses the legacy descriptor's directed Any shape only as
/// metadata. Its closed authoring/runtime adapter admits exactly Text,
/// Boolean or Integer with same-type destination; there is no Any value.
pub const SET_VARIABLE_ID: &str = "var.set";
pub const SET_VARIABLE_SCALAR_VERSION: u32 = 2;

const SET_VARIABLE_V2_FIELDS: [Field; 2] = [
    Field {
        key: "value",
        role: Role::Input,
        ty: FieldType::Any,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "value",
        role: Role::Output,
        ty: FieldType::Any,
        required: true,
        choices: Choices::Unspecified,
    },
];

/// Set variable v3 works out a formula, a setting of the step. The formula
/// says the type: Text, Integer, Boolean or Date.
pub const SET_VARIABLE_FORMULA_VERSION: u32 = 3;

const SET_VARIABLE_V3_FIELDS: [Field; 2] = [
    Field {
        key: "formula",
        role: Role::Input,
        ty: FieldType::JSON,
        required: true,
        choices: Choices::Unspecified,
    },
    Field {
        key: "value",
        role: Role::Output,
        ty: FieldType::Any,
        required: true,
        choices: Choices::Unspecified,
    },
];

static SET_VARIABLE_V2: LazyLock<Entry> =
    LazyLock::new(|| set_variable_profile(SET_VARIABLE_SCALAR_VERSION, &SET_VARIABLE_V2_FIELDS));
static SET_VARIABLE_V3: LazyLock<Entry> =
    LazyLock::new(|| set_variable_profile(SET_VARIABLE_FORMULA_VERSION, &SET_VARIABLE_V3_FIELDS));

fn set_variable_profile(version: u32, fields: &'static [Field]) -> Entry {
    let original = lookup(SET_VARIABLE_ID).expect("Set variable v1 signed catalog row");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only Actions have an authoring profile");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, Effect::Pure);
    assert!(action.capabilities.is_empty());
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version,
            effect: Effect::Pure,
            capabilities: &[],
            fields,
        }),
    }
}

pub const SCRIPT_JAVASCRIPT_ID: &str = "script.javascript";

/// V2 holds its code itself and gives it no right to files, the network or other
/// programs. V1 names a file of code and may do anything.
pub const SCRIPT_JAVASCRIPT_PURE_VERSION: u32 = 2;

/// `script` has the code and what goes in and comes out. Each result has its
/// own output, with the name that the code gives it.
static SCRIPT_JAVASCRIPT_V2_FIELDS: [Field; 2] = [
    typed_field("script", Role::Input, FieldType::JSON),
    typed_field("results", Role::Output, FieldType::Record),
];

static SCRIPT_JAVASCRIPT_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(SCRIPT_JAVASCRIPT_ID).expect("v1 catalog row");
    Entry {
        id: original.id,
        title: Titles {
            en: "Run JavaScript",
            vi: "Chạy JavaScript",
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: SCRIPT_JAVASCRIPT_PURE_VERSION,
            effect: Effect::Pure,
            capabilities: &[],
            fields: &SCRIPT_JAVASCRIPT_V2_FIELDS,
        }),
    }
});

pub const SCRIPT_PYTHON_ID: &str = "script.python";
pub const SCRIPT_PYTHON_AUTHORING_VERSION: u32 = 2;

/// The source is part of the workflow. Saving it grants no permission to run it.
static SCRIPT_PYTHON_V2: LazyLock<Entry> = LazyLock::new(|| {
    let original = lookup(SCRIPT_PYTHON_ID).expect("v1 catalog row");
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: SCRIPT_PYTHON_AUTHORING_VERSION,
            effect: Effect::Arbitrary,
            capabilities: &[SCRIPT_PYTHON_ID],
            fields: &SCRIPT_PYTHON_V2_FIELDS,
        }),
    }
});

static SCRIPT_PYTHON_V2_FIELDS: [Field; 2] = [
    typed_field("script", Role::Input, FieldType::JSON),
    Field {
        required: false,
        ..typed_field("results", Role::Output, FieldType::Record)
    },
];

/// The exact case-sensitive Text vocabulary for date.boundary@1.which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthBoundary {
    Start,
    End,
}

impl MonthBoundary {
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            DATE_BOUNDARY_START_OF_MONTH => Some(Self::Start),
            DATE_BOUNDARY_END_OF_MONTH => Some(Self::End),
            _ => None,
        }
    }

    pub const fn wire(self) -> &'static str {
        match self {
            Self::Start => DATE_BOUNDARY_START_OF_MONTH,
            Self::End => DATE_BOUNDARY_END_OF_MONTH,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Locale {
    En,
    Vi,
}

#[derive(Debug)]
pub struct Titles {
    pub en: &'static str,
    pub vi: &'static str,
}

#[derive(Debug)]
pub struct Group {
    pub id: &'static str,
    pub title: Titles,
    pub section: &'static str,
    pub icon: &'static str,
}

#[derive(Debug)]
pub struct Entry {
    pub id: &'static str,
    pub title: Titles,
    pub aliases: &'static [&'static str],
    pub icon: &'static str,
    pub group: &'static Group,
    pub subgroup: &'static str,
    pub subgroup_title: Option<&'static str>,
    pub kind: Kind,
}

#[derive(Debug)]
pub enum Kind {
    Action(Action),
    /// Structural workflow kind, without an adapter version.
    Control(&'static str),
}

#[derive(Debug)]
pub struct Action {
    pub version: u32,
    pub effect: Effect,
    pub capabilities: &'static [&'static str],
    pub fields: &'static [Field],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Pure,
    Read,
    Conditional,
    Mutation,
    Destructive,
    Arbitrary,
}

#[derive(Debug)]
pub struct Field {
    pub key: &'static str,
    pub role: Role,
    pub ty: FieldType,
    pub required: bool,
    pub choices: Choices,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Choices {
    Unspecified,
    /// Enum-shaped field without confirmed choices.
    Unconfirmed,
    Known(&'static [&'static str]),
}

#[derive(Debug, PartialEq, Eq)]
pub enum FieldType {
    Null,
    Boolean,
    Integer,
    Decimal,
    Text,
    Date,
    Time,
    DateTime,
    Duration,
    List,
    Record,
    DataTable,
    JSON,
    FilePath,
    FolderPath,
    CredentialRef,
    TargetRef,
    ScriptRef,
    ExcelSession,
    WordSession,
    BrowserSession,
    WindowSession,
    ProcessSession,
    ImageMatch,
    ArtifactRef,
    /// Registry constraint only. Never a stored variable or literal type.
    Any,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Role {
    Input,
    VariableInput,
    CredentialInput,
    Output,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Binding {
    Literal,
    Variable,
    Resource,
    Expression,
    /// Workflow schema binding. No per-field picker advertises this mode.
    Field,
}

impl Role {
    /// Descriptor picker modes only. Output mappings are variable IDs in the workflow.
    pub fn modes(&self) -> &'static [Binding] {
        use Binding::*;
        match self {
            Self::Input => &[Literal, Variable, Resource, Expression],
            Self::VariableInput | Self::Output => &[Variable],
            Self::CredentialInput => &[Resource, Variable],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Availability {
    Unsupported,
    Structural,
    UnknownId,
    UnknownVersion,
}

pub fn lookup(id: &str) -> Option<&'static Entry> {
    ENTRIES
        .binary_search_by_key(&id, |entry| entry.id)
        .ok()
        .map(|i| &ENTRIES[i])
}

/// Controls require None. Never fall back to the current version.
pub fn resolve(id: &str, version: Option<u32>) -> Result<&'static Entry, Availability> {
    let entry = lookup(id).ok_or(Availability::UnknownId)?;
    if let Some(profile) = excel_v36::resolve_v2(id, version) {
        return Ok(profile);
    }
    if id == DATA_EXTRACT_JSON_ID && version == Some(DATA_EXTRACT_JSON_POINTER_VERSION) {
        return Ok(&DATA_EXTRACT_JSON_V2);
    }
    if id == DATA_SORT_ID && version == Some(TYPED_TABLE_VERSION) {
        return Ok(&DATA_SORT_V2);
    }
    if id == DATA_FILTER_ID && version == Some(TYPED_TABLE_VERSION) {
        return Ok(&DATA_FILTER_V2);
    }
    if id == DATA_GROUP_ID && version == Some(TYPED_TABLE_VERSION) {
        return Ok(&DATA_GROUP_V2);
    }
    if id == DATA_MAP_COLUMNS_ID && version == Some(TYPED_TABLE_VERSION) {
        return Ok(&DATA_MAP_COLUMNS_V2);
    }
    if id == DATA_LOOKUP_ID && version == Some(TYPED_TABLE_VERSION) {
        return Ok(&DATA_LOOKUP_V2);
    }
    if id == DATA_JOIN_ID && version == Some(COMPARE_VERSION) {
        return Ok(&DATA_JOIN_V3);
    }
    if id == DATA_JOIN_ID && version == Some(TYPED_JOIN_VERSION) {
        return Ok(&DATA_JOIN_V2);
    }
    if id == TEXT_FORMAT_ID && version == Some(TEXT_FORMAT_PIECES_VERSION) {
        return Ok(&TEXT_FORMAT_V2);
    }
    if id == DATE_NOW_ID && version == Some(DATE_TODAY_VERSION) {
        return Ok(&DATE_TODAY);
    }
    if id == SYSTEM_WAIT_ID && version == Some(SYSTEM_WAIT_MILLISECONDS_VERSION) {
        return Ok(&SYSTEM_WAIT_MILLISECONDS_ENTRY);
    }
    if id == HTTP_REQUEST_ID && version == Some(HTTP_TABLE_VERSION) {
        return Ok(&HTTP_TABLE);
    }
    if id == HTTP_REQUEST_ID && version == Some(HTTP_GET_VERSION) {
        return Ok(&HTTP_GET);
    }
    if id == SYSTEM_CONFIRM_ID && version == Some(SYSTEM_CONFIRM_AUTHORING_VERSION) {
        return Ok(&SYSTEM_CONFIRM_V2);
    }
    if id == FILE_RENAME_ID && version == Some(FILE_RENAME_AUTHORING_VERSION) {
        return Ok(&FILE_RENAME_V2);
    }
    if id == SYSTEM_REQUEST_INPUT_ID && version == Some(SYSTEM_REQUEST_INPUT_VERSION) {
        return Ok(&SYSTEM_REQUEST_INPUT_V2);
    }
    if id == SET_VARIABLE_ID && version == Some(SET_VARIABLE_SCALAR_VERSION) {
        return Ok(&SET_VARIABLE_V2);
    }
    if id == SET_VARIABLE_ID && version == Some(SET_VARIABLE_FORMULA_VERSION) {
        return Ok(&SET_VARIABLE_V3);
    }
    if id == SCRIPT_PYTHON_ID && version == Some(SCRIPT_PYTHON_AUTHORING_VERSION) {
        return Ok(&SCRIPT_PYTHON_V2);
    }
    if id == SCRIPT_JAVASCRIPT_ID && version == Some(SCRIPT_JAVASCRIPT_PURE_VERSION) {
        return Ok(&SCRIPT_JAVASCRIPT_V2);
    }
    let expected = match &entry.kind {
        Kind::Action(action) => Some(action.version),
        Kind::Control(_) => None,
    };
    if version != expected {
        return Err(Availability::UnknownVersion);
    }
    Ok(entry)
}

/// Closed literal choices for an input in one exact form. This read-only
/// projection preserves the original descriptor and binding grammar, including
/// unconfirmed adapter choices for editor-only actions. It grants no execution.
pub fn form_input_choices(id: &str, version: u32, key: &str) -> Option<&'static [&'static str]> {
    let Kind::Action(action) = &resolve(id, Some(version)).ok()?.kind else {
        return None;
    };
    let field = action
        .fields
        .iter()
        .find(|field| field.key == key && field.role == Role::Input)?;
    if let Choices::Known(values) = field.choices {
        return Some(values);
    }
    let index = form_choices::FORM_CHOICES
        .binary_search_by_key(&(id, version, key), |&(name, v, input, _)| (name, v, input))
        .ok()?;
    Some(form_choices::FORM_CHOICES[index].3)
}

pub fn availability(id: &str, version: Option<u32>) -> Availability {
    match resolve(id, version) {
        Err(reason) => reason,
        Ok(Entry {
            kind: Kind::Control(_),
            ..
        }) => Availability::Structural,
        Ok(_) => Availability::Unsupported,
    }
}

fn fold(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{300}'..='\u{36f}' => continue,
            'đ' => 'd',
            c if "àáảãạăằắẳẵặâầấẩẫậ".contains(c) => 'a',
            c if "èéẻẽẹêềếểễệ".contains(c) => 'e',
            c if "ìíỉĩị".contains(c) => 'i',
            c if "òóỏõọôồốổỗộơờớởỡợ".contains(c) => 'o',
            c if "ùúủũụưừứửữự".contains(c) => 'u',
            c if "ỳýỷỹỵ".contains(c) => 'y',
            c if c.is_whitespace() => {
                if !result.is_empty() && !result.ends_with(' ') {
                    result.push(' ')
                }
                continue;
            }
            c => c,
        };
        result.push(c);
    }
    if result.ends_with(' ') {
        result.pop();
    }
    result
}

struct SearchRow {
    entry: &'static Entry,
    titles: [String; 2],
    aliases: Vec<String>,
    text: String,
}

impl SearchRow {
    fn new(entry: &'static Entry) -> Self {
        let titles = [fold(entry.title.en), fold(entry.title.vi)];
        let aliases: Vec<_> = entry.aliases.iter().map(|a| fold(a)).collect();
        let group = entry.group;
        let path = fold(
            &[
                entry.id,
                group.section,
                group.id,
                group.title.en,
                group.title.vi,
                entry.subgroup,
                entry.subgroup_title.unwrap_or_default(),
            ]
            .join(" "),
        );
        let text = [path, titles.join(" "), aliases.join(" ")].join(" ");
        Self {
            entry,
            titles,
            aliases,
            text,
        }
    }

    fn rank(&self, query: &str) -> Option<u8> {
        if self.titles.iter().any(|t| t == query) {
            Some(0)
        } else if self.titles.iter().any(|t| t.starts_with(query)) {
            Some(1)
        } else if self.aliases.iter().any(|a| a == query) {
            Some(2)
        } else if query
            .split_whitespace()
            .all(|term| self.text.contains(term))
        {
            Some(3)
        } else {
            None
        }
    }
}

/// Match either language. Display locale breaks ties, then stable ID.
pub fn search(query: &str, locale: Locale) -> Vec<&'static Entry> {
    static INDEX: LazyLock<Vec<SearchRow>> =
        LazyLock::new(|| ENTRIES.iter().map(SearchRow::new).collect());
    let query = fold(query);
    if query.is_empty() {
        return Vec::new();
    }
    let index = match locale {
        Locale::En => 0,
        Locale::Vi => 1,
    };
    let mut matches: Vec<_> = INDEX
        .iter()
        .filter_map(|row| {
            Some((
                (row.rank(&query)?, &row.titles[index], row.entry.id),
                row.entry,
            ))
        })
        .collect();
    matches.sort_unstable_by_key(|(key, _)| *key);
    matches.into_iter().map(|(_, entry)| entry).collect()
}

#[cfg(test)]
mod tests;
