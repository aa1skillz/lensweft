// Bounded projections of R3 action-taxonomy and R3.1 action fields.
// Display strings never identify a command or a field.
use lensweft_catalog::{Choices, Effect, Field, FieldType, Kind, MonthBoundary, Role, resolve};
use lensweft_catalog::{
    FILE_RENAME_AUTHORING_VERSION, FILE_RENAME_ID, SYSTEM_CONFIRM_AUTHORING_VERSION,
    SYSTEM_CONFIRM_ID, SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION,
};
pub(crate) use lensweft_catalog::{SYSTEM_REQUEST_INPUT_ID, SYSTEM_REQUEST_INPUT_VERSION};
pub(crate) use lensweft_editor::SET_VARIABLE_ID;
use lensweft_editor::{Action, Control};

include!(concat!(env!("OUT_DIR"), "/log_metadata.rs"));

#[path = "i18n.rs"]
mod i18n;
pub use i18n::{Locale, Msg, Pattern};

// Properties wiring is separately owned; this API is qualified in isolation.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "consumer wiring awaits independent qualification")
)]
#[path = "catalog/action_factory.rs"]
pub(crate) mod action_factory;
#[path = "catalog/pure.rs"]
mod pure;
pub(crate) use lensweft_editor::workflow::excel_session::excel_session_v1_fields;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    System,
    Desktop,
    Browser,
    File,
    Excel,
    Pdf,
    Text,
    Data,
    Flow,
    Clipboard,
}

impl Group {
    pub fn labels(self) -> Msg {
        match self {
            Self::System => Msg::GroupSystem,
            Self::Desktop => Msg::GroupDesktop,
            Self::Text => Msg::GroupText,
            Self::Data => {
                let titles = &resolve("data.lookup", Some(1))
                    .expect("R3 lookup")
                    .group
                    .title;
                Msg::Source(titles.en, titles.vi)
            }
            Self::Flow => {
                let titles = &resolve(IF_ID, None).expect("R3 If").group.title;
                Msg::Source(titles.en, titles.vi)
            }
            Self::Clipboard => Msg::Source("Clipboard", "Clipboard"),
            Self::Excel => Msg::GroupExcel,
            Self::Pdf => {
                let titles = &resolve(PDF_EXTRACT_ID, Some(1))
                    .expect("signed PDF Extract")
                    .group
                    .title;
                Msg::Source(titles.en, titles.vi)
            }
            Self::File => Msg::GroupFile,
            Self::Browser => Msg::GroupBrowser,
        }
    }
}

#[derive(Default)]
pub struct Filter {
    pub locale: Locale,
    pub group: Option<Group>,
}

impl Filter {
    pub fn group_name(&self) -> &'static str {
        self.locale
            .label(self.group.map(Group::labels).unwrap_or(Msg::GroupAll))
    }

    pub fn next_group(&mut self) {
        self.group = match self.group {
            None => Some(Group::System),
            Some(Group::System) => Some(Group::Desktop),
            Some(Group::Desktop) => Some(Group::Browser),
            Some(Group::Browser) => Some(Group::File),
            Some(Group::File) => Some(Group::Excel),
            Some(Group::Excel) => Some(Group::Pdf),
            Some(Group::Pdf) => Some(Group::Text),
            Some(Group::Text) => Some(Group::Data),
            Some(Group::Data) => Some(Group::Flow),
            Some(Group::Flow) => Some(Group::Clipboard),
            Some(Group::Clipboard) => None,
        }
    }

    /// The panel asks for these a few times in every frame, and they are the
    /// same until the words or the group change.
    pub fn results(&self, query: &str) -> Vec<&'static Entry> {
        type Known = Vec<(Option<Group>, String, Vec<&'static Entry>)>;
        const KNOWN: usize = 4;
        thread_local! {
            static LAST: std::cell::RefCell<Known> = const { std::cell::RefCell::new(Vec::new()) };
        }
        LAST.with_borrow_mut(|last| {
            let same = |(group, words, _): &(Option<Group>, String, _)| {
                (*group, words.as_str()) == (self.group, query)
            };
            if let Some((_, _, found)) = last.iter().find(|known| same(known)) {
                return found.clone();
            }
            let found = self.search(query);
            last.truncate(KNOWN - 1);
            last.insert(0, (self.group, query.to_owned(), found.clone()));
            found
        })
    }

    fn search(&self, query: &str) -> Vec<&'static Entry> {
        if let Some((id, version)) = versioned_action_query(query.trim()) {
            // Search IDs copied from diagnostics or workflow descriptions
            // literally. Never substitute the latest action or bypass the
            // Studio provider projection or its active family.
            return version
                .parse::<u32>()
                .ok()
                .and_then(|version| registered_entry(&id.to_ascii_lowercase(), version))
                .filter(|entry| self.group.is_none_or(|group| group == entry.group))
                .into_iter()
                .collect();
        }
        let query = fold_search(query);
        ENTRIES
            .iter()
            .filter(|entry| {
                self.group.is_none_or(|group| group == entry.group)
                    && entry.matches(&query)
                    && registered_entry(entry.id, entry.version).is_some()
            })
            .collect()
    }
}

pub(super) fn versioned_action_query(query: &str) -> Option<(&str, &str)> {
    let (id, version) = query.split_once('@')?;
    (id.contains('.')
        && id.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        })
        && !version.is_empty()
        && version.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some((id, version))
}

pub struct Entry {
    pub id: &'static str,
    pub version: u32,
    binding_form: bool,
    pub title: Msg,
    pub group: Group,
    terms: &'static [&'static str],
    path: &'static str,
}

pub const LOG: Entry = Entry {
    id: LOG_ID,
    version: LOG_VERSION,
    binding_form: false,
    title: Msg::Source(LOG_NAME, LOG_VI),
    group: Group::System,
    terms: LOG_SEARCH_TERMS,
    path: "Files & system system",
};

pub(crate) const LOOP_ID: &str = "control.for_each";
pub(crate) const LOOP_TITLE: Msg = Msg::Source("For each item", "Lặp từng phần tử");
/// The rows of the flow group are controls, not actions: they have no fields
/// and their own forms.
const fn control(id: &'static str, title: Msg, terms: &'static [&'static str]) -> Entry {
    Entry {
        id,
        version: 1,
        binding_form: false,
        title,
        group: Group::Flow,
        terms,
        path: "Logic & data flow control",
    }
}
pub(crate) const LOOP: Entry = control(
    LOOP_ID,
    LOOP_TITLE,
    &["for_each foreach loop repeat iterate list vòng lặp lặp lại danh sách"],
);
pub(crate) const IF_ID: &str = "control.if";
const IF: Entry = control(
    IF_ID,
    Msg::Source("If / Else", "Nếu / Ngược lại"),
    &["if else condition branch decision when điều kiện rẽ nhánh nếu"],
);
pub(crate) const TRY_ID: &str = "control.try";
const TRY: Entry = control(
    TRY_ID,
    Msg::Source("Try, and catch errors", "Thử, và bắt lỗi"),
    &["try catch error exception retry again fail thử lại bắt lỗi"],
);

fn control_entry(kind: Control) -> Entry {
    let row = resolve(kind.catalog_id(), None).expect("catalog control");
    control(row.id, Msg::Source(row.title.en, row.title.vi), row.aliases)
}

const WAIT_HINT: &str = "Wait for an explicit supported condition within one shared action deadline. Chờ điều kiện được hỗ trợ trong ngân sách thời gian chung của hành động.";
const NAVIGATION: Entry = Entry {
    id: BROWSER_NAVIGATE_ID,
    version: 1,
    group: Group::Browser,
    title: Msg::NavigateUrl,
    path: "Applications browser Navigation",
    terms: &["Origin/redirect policy; bounded load"],
    binding_form: false,
};
pub(crate) const BROWSER_LAUNCH_ID: &str = "browser.launch";
pub(crate) const BROWSER_NAVIGATE_ID: &str = "browser.navigate";
pub(crate) const BROWSER_WAIT_ID: &str = "browser.wait";
pub(crate) const BROWSER_GET_TEXT_ID: &str = "browser.get_text";
pub(crate) const BROWSER_EXTRACT_TABLE_ID: &str = "browser.extract_table";
pub(crate) const BROWSER_CLOSE_ID: &str = "browser.close";

pub(crate) const BUSINESS_ID: &str = "queue.raise_business";
pub(crate) const ENVIRONMENT_ID: &str = "system.environment";
pub(crate) const NOTIFY_ID: &str = "system.notify";
pub(crate) const CLIPBOARD_READ_ID: &str = "clipboard.read";
pub(crate) const CLIPBOARD_WRITE_ID: &str = "clipboard.write";
pub(crate) use lensweft_editor::{
    SYSTEM_CHOOSE_FILE_ID, SYSTEM_CHOOSE_FOLDER_ID, system_choose_file_authoring_fields,
    system_choose_folder_authoring_field,
};
pub(crate) const SYSTEM_SESSION_ID: &str = "system.session";
pub(crate) const FORMAT_ID: &str = "text.format";
/// Version 2 of it, which has a form of its own.
pub(crate) const COMPOSE_NAME: Msg = Msg::Source("Put text together", "Ghép văn bản");
/// Version 3 of Set variable, which has a form of its own.
pub(crate) const CALCULATE_NAME: Msg = Msg::Source("Calculate a value", "Tính một giá trị");
pub(crate) const REGEX_ID: &str = "text.regex";
pub(crate) const PDF_EXTRACT_ID: &str = "pdf.extract_pages";
pub(crate) const PDF_SPLIT_ID: &str = "pdf.split";
pub(crate) const PDF_MERGE_ID: &str = "pdf.merge";
pub(crate) const ZIP_ID: &str = "file.zip";
pub(crate) const EXCEL_CREATE_FILE_ID: &str = "excel.create_file";
pub(crate) const EXCEL_SESSION_CREATE_ID: &str = "excel.create";
pub(crate) const EXCEL_SESSION_READ_RANGE_ID: &str = "excel.read_range";
pub(crate) const EXCEL_SESSION_CLOSE_ID: &str = "excel.close";
pub(crate) use lensweft_editor::excel_create_file_v1_fields;
pub(crate) use lensweft_editor::{EXCEL_READ_FILE_ID, excel_read_file_v1_fields};

// Only these explicit registrations opt into the binding form. A catalog
// descriptor alone never enables editing or execution.
pub(crate) const DATE_ADD_ID: &str = "date.add";
pub(crate) const DATE_FORMAT_ID: &str = "date.format";
pub(crate) const DATE_ADD_AMOUNT: Msg = Msg::Source("Amount (integer)", "Số lượng (số nguyên)");
pub(crate) const DATE_ADD_UNIT: Msg = Msg::Source("Unit (day)", "Đơn vị (day)");

pub(crate) fn form_entry(id: &'static str, group: Group, binding_form: bool) -> Entry {
    let canonical = resolve(id, Some(1)).expect("built-in v1 action");
    Entry {
        id: canonical.id,
        version: 1,
        binding_form,
        title: Msg::Source(canonical.title.en, canonical.title.vi),
        group,
        terms: canonical.aliases,
        path: match group {
            Group::System if id == BUSINESS_ID => "Logic & data Work queues Business exception",
            Group::System
                if matches!(
                    id,
                    ENVIRONMENT_ID
                        | NOTIFY_ID
                        | SYSTEM_SESSION_ID
                        | SYSTEM_CHOOSE_FILE_ID
                        | SYSTEM_CHOOSE_FOLDER_ID
                ) =>
            {
                "Files & system system"
            }
            Group::File => "Files & system file",
            Group::Excel if matches!(id, EXCEL_CREATE_FILE_ID | EXCEL_READ_FILE_ID) => {
                "Applications Excel Excel files"
            }
            Group::Excel
                if matches!(
                    id,
                    EXCEL_SESSION_CREATE_ID | EXCEL_SESSION_READ_RANGE_ID | EXCEL_SESSION_CLOSE_ID
                ) =>
            {
                "Applications Excel Installed Excel"
            }
            Group::Excel => "Applications Excel CSV",
            Group::Pdf if matches!(id, PDF_EXTRACT_ID | PDF_SPLIT_ID | PDF_MERGE_ID) => {
                "Applications Word & PDF PDF"
            }
            Group::Text
                if matches!(
                    id,
                    DATE_ADD_ID
                        | DATE_FORMAT_ID
                        | "date.boundary"
                        | "date.parse"
                        | "date.difference"
                        | lensweft_catalog::DATE_NOW_ID
                        | "date.compare"
                        | "date.weekday"
                        | "date.components"
                ) =>
            {
                "Logic & data Text & date/time Date & time"
            }
            Group::Text => "Logic & data text",
            Group::Data
                if id == SET_VARIABLE_ID
                    || id.starts_with("number.")
                    || id.starts_with("boolean.") =>
            {
                "Logic & data"
            }
            Group::Data => "Logic & data data Data tables & JSON",
            Group::Clipboard => "Applications Mouse & keyboard Chuột và bàn phím Input Clipboard",
            Group::Browser => match canonical.subgroup {
                "session" => "Applications browser session Sessions & tabs",
                "wait_extract" => "Applications browser wait_extract Wait & extract",
                _ => "Applications browser Browser automation",
            },
            _ => unreachable!(),
        },
    }
}

fn confirm_authoring_entry() -> Entry {
    let canonical = resolve(SYSTEM_CONFIRM_ID, Some(SYSTEM_CONFIRM_AUTHORING_VERSION))
        .expect("built-in Confirm v2 authoring");
    Entry {
        id: canonical.id,
        version: SYSTEM_CONFIRM_AUTHORING_VERSION,
        binding_form: true,
        title: Msg::Source(canonical.title.en, canonical.title.vi),
        group: Group::System,
        terms: canonical.aliases,
        path: "Files & system system",
    }
}

fn request_input_authoring_entry() -> Entry {
    let canonical = resolve(SYSTEM_REQUEST_INPUT_ID, Some(SYSTEM_REQUEST_INPUT_VERSION))
        .expect("built-in Request Input v2 authoring");
    Entry {
        id: canonical.id,
        version: SYSTEM_REQUEST_INPUT_VERSION,
        binding_form: true,
        title: Msg::Source(canonical.title.en, canonical.title.vi),
        group: Group::System,
        terms: canonical.aliases,
        path: "Files & system system",
    }
}

fn rename_authoring_entry() -> Entry {
    let canonical = resolve(FILE_RENAME_ID, Some(FILE_RENAME_AUTHORING_VERSION))
        .expect("built-in Rename v2 authoring");
    Entry {
        id: canonical.id,
        version: FILE_RENAME_AUTHORING_VERSION,
        binding_form: true,
        title: Msg::Source(canonical.title.en, canonical.title.vi),
        group: Group::File,
        terms: canonical.aliases,
        path: "Files & system file",
    }
}

pub(crate) use lensweft_editor::{FILE_WRITE_TEXT_ID, file_write_text_authoring_fields};

pub(crate) const FILE_INFO_ID: &str = "file.info";
pub(crate) const FILE_COPY_ID: &str = "file.copy";
pub(crate) const FILE_MOVE_ID: &str = "file.move";

pub(crate) fn file_transfer_authoring_fields(
    id: &str,
    version: u32,
) -> Option<[&'static Field; 4]> {
    match (id, version) {
        (FILE_COPY_ID, 1) => lensweft_editor::file_copy_authoring_fields(),
        (FILE_MOVE_ID, 1) => lensweft_editor::file_move_authoring_fields(),
        _ => None,
    }
}

pub(crate) const FILE_MKDIR_ID: &str = "file.mkdir";
pub(crate) const FILE_LIST_ID: &str = "file.list";
pub(crate) const FILE_UNZIP_ID: &str = "file.unzip";
pub(crate) use lensweft_editor::{
    file_list_authoring_fields, file_mkdir_authoring_fields, file_unzip_authoring_fields,
};

pub(crate) static ENTRIES: std::sync::LazyLock<[Entry; 107]> = std::sync::LazyLock::new(|| {
    [
        LOG,
        form_entry(BUSINESS_ID, Group::System, true),
        form_entry(ENVIRONMENT_ID, Group::System, true),
        form_entry(NOTIFY_ID, Group::System, true),
        confirm_authoring_entry(),
        request_input_authoring_entry(),
        wait_v2_entry().expect("built-in Wait v2 authoring"),
        form_entry(SYSTEM_SESSION_ID, Group::System, true),
        form_entry(SYSTEM_CHOOSE_FILE_ID, Group::System, true),
        form_entry(SYSTEM_CHOOSE_FOLDER_ID, Group::System, true),
        Entry {
            id: "desktop.wait",
            version: 1,
            group: Group::Desktop,
            title: Msg::WaitDesktop,
            path: "Applications desktop UI elements & applications",
            terms: &[
                "Wait for element",
                "wait for window element",
                "chờ giao diện",
                WAIT_HINT,
            ],
            binding_form: false,
        },
        form_entry(BROWSER_LAUNCH_ID, Group::Browser, true),
        Entry {
            terms: &[
                "Wait for element",
                "wait until visible",
                "chờ trang web",
                WAIT_HINT,
            ],
            ..form_entry(BROWSER_WAIT_ID, Group::Browser, true)
        },
        form_entry(BROWSER_GET_TEXT_ID, Group::Browser, true),
        form_entry(BROWSER_EXTRACT_TABLE_ID, Group::Browser, true),
        form_entry(BROWSER_CLOSE_ID, Group::Browser, true),
        Entry {
            binding_form: true,
            ..NAVIGATION
        },
        Entry {
            id: "browser.back",
            title: Msg::BrowserBack,
            terms: &["Verify navigation"],
            ..NAVIGATION
        },
        Entry {
            id: "browser.forward",
            title: Msg::BrowserForward,
            terms: &["Verify navigation"],
            ..NAVIGATION
        },
        Entry {
            id: "browser.reload",
            title: Msg::BrowserReload,
            terms: &["Warn if form resubmission"],
            ..NAVIGATION
        },
        form_entry("file.checksum", Group::File, true),
        form_entry("file.read_text", Group::File, true),
        form_entry("file.exists", Group::File, true),
        form_entry(FILE_INFO_ID, Group::File, true),
        form_entry(FILE_WRITE_TEXT_ID, Group::File, true),
        rename_authoring_entry(),
        form_entry(ZIP_ID, Group::File, true),
        form_entry(FILE_COPY_ID, Group::File, true),
        form_entry(FILE_MOVE_ID, Group::File, true),
        form_entry(FILE_MKDIR_ID, Group::File, true),
        form_entry(FILE_LIST_ID, Group::File, true),
        form_entry(FILE_UNZIP_ID, Group::File, true),
        form_entry("csv.read", Group::Excel, true),
        form_entry(CSV_WRITE_ID, Group::Excel, true),
        form_entry(EXCEL_CREATE_FILE_ID, Group::Excel, true),
        form_entry(EXCEL_READ_FILE_ID, Group::Excel, true),
        form_entry(EXCEL_SESSION_CREATE_ID, Group::Excel, true),
        form_entry(EXCEL_SESSION_READ_RANGE_ID, Group::Excel, true),
        form_entry(EXCEL_SESSION_CLOSE_ID, Group::Excel, true),
        form_entry(PDF_EXTRACT_ID, Group::Pdf, true),
        form_entry(PDF_SPLIT_ID, Group::Pdf, true),
        form_entry(PDF_MERGE_ID, Group::Pdf, true),
        form_entry("text.replace", Group::Text, true),
        form_entry("text.sanitize_filename", Group::Text, true),
        form_entry("text.split", Group::Text, true),
        form_entry("text.trim", Group::Text, true),
        form_entry(DATE_ADD_ID, Group::Text, true),
        form_entry("date.boundary", Group::Text, true),
        form_entry("date.parse", Group::Text, true),
        form_entry(DATE_FORMAT_ID, Group::Text, true),
        Entry {
            title: COMPOSE_NAME,
            ..pure::version(
                FORMAT_ID,
                lensweft_catalog::TEXT_FORMAT_PIECES_VERSION,
                Group::Text,
            )
        },
        form_entry(FORMAT_ID, Group::Text, true),
        form_entry(REGEX_ID, Group::Text, true),
        form_entry("text.case", Group::Text, true),
        form_entry("text.length", Group::Text, true),
        form_entry("text.compare", Group::Text, true),
        form_entry("text.join", Group::Text, true),
        form_entry("text.substring", Group::Text, true),
        form_entry("text.index_of", Group::Text, true),
        form_entry("text.repeat", Group::Text, true),
        form_entry("text.pad", Group::Text, true),
        form_entry("text.count", Group::Text, true),
        form_entry("date.difference", Group::Text, true),
        pure::version(
            lensweft_catalog::DATE_NOW_ID,
            lensweft_catalog::DATE_TODAY_VERSION,
            Group::Text,
        ),
        form_entry("date.compare", Group::Text, true),
        form_entry("date.weekday", Group::Text, true),
        form_entry("date.components", Group::Text, true),
        form_entry(SET_VARIABLE_ID, Group::Data, true),
        pure::v2(
            SET_VARIABLE_ID,
            Msg::Source(
                "Set data item · Text, Boolean or Integer",
                "Đặt mục dữ liệu · Text, Boolean hoặc Integer",
            ),
        ),
        Entry {
            title: CALCULATE_NAME,
            terms: &[
                "formula",
                "fx",
                "ƒx",
                "Excel",
                "expression",
                "công thức",
                "hàm",
                "tính",
            ],
            ..pure::version(
                SET_VARIABLE_ID,
                lensweft_catalog::SET_VARIABLE_FORMULA_VERSION,
                Group::Data,
            )
        },
        form_entry("boolean.and", Group::Data, true),
        form_entry("boolean.not", Group::Data, true),
        form_entry("boolean.or", Group::Data, true),
        form_entry("number.add", Group::Data, true),
        form_entry("number.compare", Group::Data, true),
        form_entry("number.divide", Group::Data, true),
        form_entry("number.multiply", Group::Data, true),
        form_entry("number.subtract", Group::Data, true),
        form_entry("number.remainder", Group::Data, true),
        form_entry("number.abs", Group::Data, true),
        form_entry("number.min", Group::Data, true),
        form_entry("number.max", Group::Data, true),
        form_entry("number.negate", Group::Data, true),
        form_entry("number.clamp", Group::Data, true),
        form_entry("list.length", Group::Data, true),
        form_entry("list.get", Group::Data, true),
        form_entry("list.contains", Group::Data, true),
        form_entry("list.slice", Group::Data, true),
        form_entry("list.reverse", Group::Data, true),
        pure::version(
            lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
            lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION,
            Group::Data,
        ),
        Entry {
            title: Msg::Source("Python script", "Mã Python"),
            ..pure::version(
                lensweft_catalog::SCRIPT_PYTHON_ID,
                lensweft_catalog::SCRIPT_PYTHON_AUTHORING_VERSION,
                Group::Data,
            )
        },
        Entry {
            binding_form: false,
            ..pure::version("data.join", lensweft_catalog::COMPARE_VERSION, Group::Data)
        },
        pure::version(
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_GET_VERSION,
            Group::Data,
        ),
        Entry {
            title: Msg::Source("Get a table over HTTP", "Lấy bảng qua HTTP"),
            ..pure::version(
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_TABLE_VERSION,
                Group::Data,
            )
        },
        form_entry("data.map_columns", Group::Data, true),
        form_entry("data.lookup", Group::Data, true),
        form_entry("data.parse_json", Group::Data, true),
        form_entry(EXTRACT_JSON_ID, Group::Data, true),
        pure::v2(
            EXTRACT_JSON_ID,
            Msg::Source(
                "Extract JSON · JSON Pointer",
                "Trích xuất JSON · Con trỏ JSON",
            ),
        ),
        IF,
        LOOP,
        TRY,
        control_entry(Control::Stop),
        control_entry(Control::Break),
        control_entry(Control::Continue),
        form_entry(CLIPBOARD_READ_ID, Group::Clipboard, true),
        form_entry(CLIPBOARD_WRITE_ID, Group::Clipboard, true),
    ]
});

pub(crate) const MONTH_BOUNDARIES: [MonthBoundary; 2] = [MonthBoundary::Start, MonthBoundary::End];

pub(crate) fn month_boundary_field(field: &Field) -> bool {
    matches!(
        (&field.role, field.key, &field.ty, field.required, &field.choices),
        (Role::Input, "which", FieldType::Text, true, Choices::Known(values))
            if *values == MONTH_BOUNDARIES.map(MonthBoundary::wire).as_slice()
    )
}

/// Exact historical Date Add day-only shape, shared by Insert and saved Single.
pub(crate) fn date_add_v1_fields() -> Option<[&'static Field; 4]> {
    let descriptor = resolve(DATE_ADD_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    let [value, amount, unit, destination] = action.fields else {
        return None;
    };
    let fields = [value, amount, unit, destination];
    let shapes = [
        (Role::Input, "value", FieldType::Date),
        (Role::Input, "amount", FieldType::Integer),
        (Role::Input, "unit", FieldType::Text),
        (Role::Output, "date", FieldType::Date),
    ];
    (descriptor.icon == "calendar-add"
        && action.version == 1
        && action.effect == Effect::Pure
        && action.capabilities.is_empty()
        && fields
            .into_iter()
            .zip(shapes)
            .all(|(field, (role, key, ty))| {
                field.role == role
                    && field.key == key
                    && field.ty == ty
                    && field.required
                    && field.choices == Choices::Unspecified
            }))
    .then_some(fields)
}

/// Exact existing Date Format v1 descriptor. Its Any input is rendered only
/// by the literal Date control in the initial form.
pub(crate) fn date_format_v1_fields() -> Option<[&'static Field; 4]> {
    let descriptor = resolve(DATE_FORMAT_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    let [value, format, locale, output] = action.fields else {
        return None;
    };
    let fields = [value, format, locale, output];
    let expected = [
        (Role::Input, "value", FieldType::Any, true),
        (Role::Input, "format", FieldType::Text, true),
        (Role::Input, "locale", FieldType::Text, false),
        (Role::Output, "text", FieldType::Text, true),
    ];
    (descriptor.icon == "calendar"
        && action.version == 1
        && action.effect == Effect::Pure
        && action.capabilities.is_empty()
        && fields
            .into_iter()
            .zip(expected)
            .all(|(field, (role, key, ty, required))| {
                field.role == role
                    && field.key == key
                    && field.ty == ty
                    && field.required == required
                    && field.choices == Choices::Unspecified
            }))
    .then_some(fields)
}

/// Existing Date Parse v1, initial Factory projection only.
pub(crate) fn date_parse_v1_fields() -> Option<[&'static Field; 4]> {
    let descriptor = resolve("date.parse", Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "calendar"
        || action.version != 1
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
    {
        return None;
    }
    let [
        text @ Field {
            role: Role::Input,
            key: "text",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        format @ Field {
            role: Role::Input,
            key: "format",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        timezone @ Field {
            role: Role::Input,
            key: "timezone",
            ty: FieldType::Text,
            required: false,
            choices: Choices::Unspecified,
        },
        output @ Field {
            role: Role::Output,
            key: "date",
            ty: FieldType::Date,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([text, format, timezone, output])
}

// Labels are shared only for controls with identical directed contracts.
// An unfamiliar role, type, required flag or choice policy needs review.
/// The exact inert Map Columns v1 Insert contract, never a writable table value.
pub(crate) fn map_columns_v1_fields() -> Option<[&'static Field; 3]> {
    let Kind::Action(action) = &resolve("data.map_columns", Some(1)).ok()?.kind else {
        return None;
    };
    if action.version != 1 || action.effect != Effect::Pure || !action.capabilities.is_empty() {
        return None;
    }
    let [
        table @ Field {
            role: Role::Input,
            key: "table",
            ty: FieldType::DataTable,
            required: true,
            choices: Choices::Unspecified,
        },
        mapping @ Field {
            role: Role::Input,
            key: "mapping",
            ty: FieldType::Record,
            required: true,
            choices: Choices::Unspecified,
        },
        output @ Field {
            role: Role::Output,
            key: "table",
            ty: FieldType::DataTable,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([table, mapping, output])
}

/// Clipboard Read v1 authoring only. Descriptor metadata is not a grant.
pub(crate) fn clipboard_read_v1_field() -> Option<&'static Field> {
    let descriptor = resolve(CLIPBOARD_READ_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    let [field] = action.fields else {
        return None;
    };
    (action.version == 1
        && descriptor.group.id == "input"
        && descriptor.subgroup == "clipboard"
        && descriptor.icon == "clipboard-read"
        && action.effect == Effect::Read
        && action.capabilities == ["clipboard.read"]
        && matches!(
            field,
            Field {
                role: Role::Output,
                key: "text",
                ty: FieldType::Text,
                required: true,
                choices: Choices::Unspecified,
            }
        ))
    .then_some(field)
}

/// Clipboard Write v1 authoring only. Descriptor metadata is not a grant.
pub(crate) fn clipboard_write_v1_field() -> Option<&'static Field> {
    let descriptor = resolve(CLIPBOARD_WRITE_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    let [field] = action.fields else {
        return None;
    };
    (descriptor.group.id == "input"
        && descriptor.subgroup == "clipboard"
        && descriptor.icon == "clipboard-write"
        && action.effect == Effect::Mutation
        && action.capabilities == ["clipboard.write"]
        && matches!(
            field,
            Field {
                role: Role::Input,
                key: "text",
                ty: FieldType::Text,
                required: true,
                choices: Choices::Unspecified,
            }
        ))
    .then_some(field)
}

/// Notification v1 authoring only. The descriptor's capability is not a grant.
pub(crate) fn notify_v1_fields() -> Option<[&'static Field; 2]> {
    let descriptor = resolve(NOTIFY_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "bell"
        || action.version != 1
        || action.effect != Effect::Mutation
        || action.capabilities != ["user.notify"]
    {
        return None;
    }
    let [
        title @ Field {
            role: Role::Input,
            key: "title",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        message @ Field {
            role: Role::Input,
            key: "message",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([title, message])
}

/// Existing Text Format v1 Insert only; no template resolution or Record access.
pub(crate) fn format_v1_fields() -> Option<[&'static Field; 3]> {
    let descriptor = resolve(FORMAT_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "text"
        || action.version != 1
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
    {
        return None;
    }
    let [
        template @ Field {
            role: Role::Input,
            key: "template",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        values @ Field {
            role: Role::Input,
            key: "values",
            ty: FieldType::Record,
            required: true,
            choices: Choices::Unspecified,
        },
        output @ Field {
            role: Role::Output,
            key: "text",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([template, values, output])
}

/// Existing Regex v1 authoring contract. Pattern and Source stay opaque.
pub(crate) fn regex_v1_fields() -> Option<[&'static Field; 3]> {
    let descriptor = resolve(REGEX_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "regex"
        || action.version != 1
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
    {
        return None;
    }
    let [
        source @ Field {
            role: Role::Input,
            key: "text",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        pattern @ Field {
            role: Role::Input,
            key: "pattern",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        output @ Field {
            role: Role::Output,
            key: "matches",
            ty: FieldType::List,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([source, pattern, output])
}

pub(crate) fn confirm_v2_fields() -> Option<[&'static Field; 3]> {
    let descriptor = resolve(SYSTEM_CONFIRM_ID, Some(SYSTEM_CONFIRM_AUTHORING_VERSION)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "message"
        || descriptor.group.id != "system"
        || descriptor.subgroup != "system"
        || action.version != SYSTEM_CONFIRM_AUTHORING_VERSION
        || action.effect != Effect::Conditional
        || action.capabilities != ["user.prompt"]
    {
        return None;
    }
    let [
        message @ Field {
            role: Role::Input,
            key: "message",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        },
        timeout @ Field {
            role: Role::Input,
            key: "timeout",
            ty: FieldType::Duration,
            required: true,
            choices: Choices::Unspecified,
        },
        output @ Field {
            role: Role::Output,
            key: "approved",
            ty: FieldType::Boolean,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([message, timeout, output])
}

pub(crate) fn request_input_v2_fields() -> Option<[&'static Field; 3]> {
    let descriptor = resolve(SYSTEM_REQUEST_INPUT_ID, Some(SYSTEM_REQUEST_INPUT_VERSION)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.icon != "form"
        || descriptor.group.id != "system"
        || descriptor.subgroup != "system"
        || action.version != SYSTEM_REQUEST_INPUT_VERSION
        || action.effect != Effect::Conditional
        || action.capabilities != ["user.prompt"]
    {
        return None;
    }
    let [schema, timeout, values] = action.fields else {
        return None;
    };
    for (field, role, key, ty) in [
        (schema, Role::Input, "schema", FieldType::JSON),
        (timeout, Role::Input, "timeout", FieldType::Duration),
        (values, Role::Output, "values", FieldType::Record),
    ] {
        if (
            &field.role,
            field.key,
            &field.ty,
            field.required,
            &field.choices,
        ) != (&role, key, &ty, true, &Choices::Unspecified)
        {
            return None;
        }
    }
    Some([schema, timeout, values])
}

pub(crate) fn rename_v2_fields() -> Option<[&'static Field; 4]> {
    let descriptor = resolve(FILE_RENAME_ID, Some(FILE_RENAME_AUTHORING_VERSION)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.group.id != "file"
        || descriptor.subgroup != "file"
        || descriptor.icon != "rename"
        || action.version != FILE_RENAME_AUTHORING_VERSION
        || action.effect != Effect::Mutation
        || action.capabilities != ["file.write", "file.delete"]
    {
        return None;
    }
    let [source, name, collision, output] = action.fields else {
        return None;
    };
    for (field, key, role, ty, choices) in [
        (
            source,
            "source",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            name,
            "name",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return None;
        }
    }
    Some([source, name, collision, output])
}

// Only the explicit literal file-list Insert families have these directed rows.
pub(crate) fn file_collection_v1_fields(id: &str) -> Option<[&'static Field; 4]> {
    let (group, subgroup, icon, target_key) = match id {
        ZIP_ID => ("file", "file", "archive", "destination"),
        PDF_MERGE_ID => ("word", "pdf", "merge", "path"),
        _ => return None,
    };
    let descriptor = resolve(id, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.group.id != group
        || descriptor.subgroup != subgroup
        || descriptor.icon != icon
        || action.version != 1
        || action.effect != Effect::Conditional
        || action.capabilities != ["file.read", "file.write"]
    {
        return None;
    }
    let [files, destination, collision, output] = action.fields else {
        return None;
    };
    for (field, key, role, ty, choices) in [
        (
            files,
            "files",
            Role::Input,
            FieldType::List,
            Choices::Unspecified,
        ),
        (
            destination,
            target_key,
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return None;
        }
    }
    Some([files, destination, collision, output])
}

pub(crate) fn pdf_pages_v1_fields(id: &str) -> Option<[&'static Field; 5]> {
    let (icon, target_key, target_type, output_key, output_type) = match id {
        PDF_EXTRACT_ID => (
            "export",
            "destination",
            FieldType::FilePath,
            "file",
            FieldType::FilePath,
        ),
        PDF_SPLIT_ID => (
            "split",
            "folder",
            FieldType::FolderPath,
            "files",
            FieldType::List,
        ),
        _ => return None,
    };
    let descriptor = resolve(id, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.group.id != "word"
        || descriptor.subgroup != "pdf"
        || descriptor.icon != icon
        || action.version != 1
        || action.effect != Effect::Conditional
        || action.capabilities != ["file.read", "file.write"]
    {
        return None;
    }
    let [path, pages, target, collision, output] = action.fields else {
        return None;
    };
    for (field, key, role, ty, choices) in [
        (
            path,
            "path",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            pages,
            "pages",
            Role::Input,
            FieldType::List,
            Choices::Unspecified,
        ),
        (
            target,
            target_key,
            Role::Input,
            target_type,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            output_key,
            Role::Output,
            output_type,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return None;
        }
    }
    Some([path, pages, target, collision, output])
}

pub(crate) const EXTRACT_JSON_ID: &str = "data.extract_json";

/// The existing signed Extract v1, with distinct input and output "value".
pub(crate) fn extract_json_v1_fields() -> Option<[&'static Field; 3]> {
    let Kind::Action(action) = &resolve(EXTRACT_JSON_ID, Some(1)).ok()?.kind else {
        return None;
    };
    if action.effect != Effect::Pure || !action.capabilities.is_empty() {
        return None;
    }
    let [value, path, output] = action.fields else {
        return None;
    };
    for (field, role, key, ty) in [
        (value, Role::Input, "value", FieldType::JSON),
        (path, Role::Input, "path", FieldType::Text),
        (output, Role::Output, "value", FieldType::JSON),
    ] {
        if (
            &field.role,
            field.key,
            &field.ty,
            field.required,
            &field.choices,
        ) != (&role, key, &ty, true, &Choices::Unspecified)
        {
            return None;
        }
    }
    Some([value, path, output])
}

pub(crate) const CSV_WRITE_ID: &str = "csv.write";

/// The signed CSV Write description still contains optional delimiter; its
/// approved Insert form deliberately projects no delimiter or encoding.
pub(crate) fn csv_write_v1_fields() -> Option<[&'static Field; 4]> {
    let Kind::Action(action) = &resolve(CSV_WRITE_ID, Some(1)).ok()?.kind else {
        return None;
    };
    let [table, path, collision, delimiter, file] = action.fields else {
        return None;
    };
    let expected = [
        (
            "table",
            Role::Input,
            FieldType::DataTable,
            true,
            Choices::Unspecified,
        ),
        (
            "path",
            Role::Input,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
        (
            "collision",
            Role::Input,
            FieldType::Text,
            true,
            Choices::Unconfirmed,
        ),
        (
            "delimiter",
            Role::Input,
            FieldType::Text,
            false,
            Choices::Unspecified,
        ),
        (
            "file",
            Role::Output,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
    ];
    if action.effect != Effect::Conditional || action.capabilities != ["file.write"] {
        return None;
    }
    for (field, (key, role, ty, required, choices)) in [table, path, collision, delimiter, file]
        .into_iter()
        .zip(expected)
    {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, required, &choices)
        {
            return None;
        }
    }
    Some([table, path, collision, file])
}

pub(crate) const WAIT_MILLISECONDS_LABEL: Msg = Msg::Source("Duration (ms)", "Thời lượng (ms)");

pub(crate) fn wait_v2_authoring_field() -> Option<&'static Field> {
    let descriptor = resolve(SYSTEM_WAIT_ID, Some(SYSTEM_WAIT_MILLISECONDS_VERSION)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if action.version != SYSTEM_WAIT_MILLISECONDS_VERSION
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || descriptor.group.id != "system"
        || descriptor.subgroup != "system"
        || descriptor.icon != "clock"
    {
        return None;
    }
    let [
        field @ Field {
            role: Role::Input,
            key: "duration",
            ty: FieldType::Duration,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some(field)
}

fn wait_v2_entry() -> Option<Entry> {
    let descriptor = resolve(SYSTEM_WAIT_ID, Some(SYSTEM_WAIT_MILLISECONDS_VERSION)).ok()?;
    Some(Entry {
        id: descriptor.id,
        version: SYSTEM_WAIT_MILLISECONDS_VERSION,
        binding_form: true,
        title: Msg::Source(descriptor.title.en, descriptor.title.vi),
        group: Group::System,
        terms: descriptor.aliases,
        path: "Files & system system",
    })
}

/// The signed Windows session descriptor identifies one inert writable Record.
pub(crate) fn system_session_v1_field() -> Option<&'static Field> {
    let descriptor = resolve(SYSTEM_SESSION_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.group.id != "system"
        || descriptor.subgroup != "system"
        || descriptor.icon != "user"
        || action.effect != Effect::Read
        || action.capabilities != ["system.inspect"]
    {
        return None;
    }
    let [
        field @ Field {
            key: "state",
            role: Role::Output,
            ty: FieldType::Record,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some(field)
}

/// Signed File Info v1, used only by the inert initial authoring route.
pub(crate) fn file_info_v1_fields() -> Option<[&'static Field; 2]> {
    let descriptor = resolve(FILE_INFO_ID, Some(1)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.group.id != "file"
        || descriptor.subgroup != "file"
        || descriptor.icon != "info"
        || action.version != 1
        || action.effect != Effect::Read
        || action.capabilities != ["file.read"]
    {
        return None;
    }
    let [
        path @ Field {
            role: Role::Input,
            key: "path",
            ty: FieldType::FilePath,
            required: true,
            choices: Choices::Unspecified,
        },
        record @ Field {
            role: Role::Output,
            key: "info",
            ty: FieldType::Record,
            required: true,
            choices: Choices::Unspecified,
        },
    ] = action.fields
    else {
        return None;
    };
    Some([path, record])
}

pub(crate) fn http_fields(version: u32) -> &'static [Field] {
    let entry =
        resolve(lensweft_catalog::HTTP_REQUEST_ID, Some(version)).expect("HTTP GET descriptor");
    let Kind::Action(action) = &entry.kind else {
        unreachable!("HTTP GET is an action");
    };
    action.fields
}

pub fn binding_label(field: &Field) -> Option<Msg> {
    if [
        lensweft_catalog::HTTP_GET_VERSION,
        lensweft_catalog::HTTP_TABLE_VERSION,
    ]
    .into_iter()
    .flat_map(http_fields)
    .any(|one| std::ptr::eq(one, field))
    {
        return Some(match field.key {
            "host" => Msg::Source("HTTPS server", "Máy chủ HTTPS"),
            "path" => Msg::Source("Path and query", "Đường dẫn và truy vấn"),
            "connection" => Msg::Source("Connection", "Kết nối"),
            "timeout" => Msg::Source("Timeout (seconds)", "Thời gian chờ (giây)"),
            "text" => Msg::Source("Response text", "Văn bản phản hồi"),
            "table" => Msg::Source("Response table", "Bảng phản hồi"),
            "projection" => Msg::Source("JSON to table", "Chuyển JSON thành bảng"),
            _ => return None,
        });
    }
    if let Some(label) = pure::label(field) {
        return Some(label);
    }
    let profiles: [(&str, &[Msg]); 3] = [
        (
            EXCEL_SESSION_CREATE_ID,
            &[Msg::Source(
                "New local Excel session",
                "Phiên Excel cục bộ mới",
            )],
        ),
        (
            EXCEL_SESSION_READ_RANGE_ID,
            &[
                Msg::Source("Earlier Excel session", "Phiên Excel trước đó"),
                Msg::Source("Worksheet", "Trang tính"),
                Msg::Source("Range", "Vùng ô"),
                Msg::FieldTable,
            ],
        ),
        (
            EXCEL_SESSION_CLOSE_ID,
            &[
                Msg::Source("Earlier Excel session", "Phiên Excel trước đó"),
                Msg::Source("Close policy", "Cách đóng phiên"),
            ],
        ),
    ];
    for (id, labels) in profiles {
        if let Some(fields) = excel_session_v1_fields(id)
            && let Some(label) = fields
                .iter()
                .zip(labels)
                .find_map(|(expected, label)| std::ptr::eq(expected, field).then_some(*label))
        {
            return Some(label);
        }
    }
    if let Some([source, destination, collision, files]) = file_unzip_authoring_fields() {
        if std::ptr::eq(source, field) {
            return Some(Msg::Source("Archive file path", "Đường dẫn tệp nén"));
        }
        if std::ptr::eq(destination, field) {
            return Some(Msg::Source(
                "Destination folder path",
                "Đường dẫn thư mục đích",
            ));
        }
        if std::ptr::eq(collision, field) {
            return Some(Msg::Source("If destination exists", "Khi đích đã tồn tại"));
        }
        if std::ptr::eq(files, field) {
            return Some(Msg::Source(
                "Extracted files list destination",
                "Đích danh sách tệp đã giải nén",
            ));
        }
    }
    if let Some([source, destination]) = file_mkdir_authoring_fields() {
        if std::ptr::eq(field, source) {
            return Some(Msg::Source("Folder path", "Đường dẫn thư mục"));
        }
        if std::ptr::eq(field, destination) {
            return Some(Msg::Source("FolderPath destination", "Đích FolderPath"));
        }
    }
    if system_choose_folder_authoring_field().is_some_and(|output| std::ptr::eq(output, field)) {
        return Some(Msg::Source("FolderPath destination", "Đích FolderPath"));
    }
    if let Some([filter, output]) = system_choose_file_authoring_fields() {
        if std::ptr::eq(field, filter) {
            return Some(Msg::Source("Optional file filter", "Bộ lọc tệp (tùy chọn)"));
        }
        if std::ptr::eq(field, output) {
            return Some(Msg::Source("FilePath destination", "Đích FilePath"));
        }
    }
    if file_info_v1_fields().is_some_and(|[_, output]| std::ptr::eq(output, field)) {
        return Some(Msg::Source("File Info destination", "Đích thông tin tệp"));
    }
    for [source, destination, collision, result] in [FILE_COPY_ID, FILE_MOVE_ID]
        .into_iter()
        .filter_map(|id| file_transfer_authoring_fields(id, 1))
    {
        for (canonical, copy) in [
            (
                source,
                Msg::Source("Source file path", "Đường dẫn tệp nguồn"),
            ),
            (
                destination,
                Msg::Source("Destination file path", "Đường dẫn tệp đích"),
            ),
            (
                collision,
                Msg::Source("If the destination exists", "Nếu tệp đích đã tồn tại"),
            ),
            (
                result,
                Msg::Source("Result FilePath data item", "Mục dữ liệu FilePath kết quả"),
            ),
        ] {
            if std::ptr::eq(canonical, field) {
                return Some(copy);
            }
        }
    }
    if let Some(fields) = request_input_v2_fields() {
        for (canonical, label) in fields.into_iter().zip([
            Msg::Source("Input schema", "Lược đồ nhập liệu"),
            Msg::Source("Input timeout (ms)", "Thời hạn nhập liệu (ms)"),
            Msg::Source("Values Record destination", "Đích Record cho giá trị"),
        ]) {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    if system_session_v1_field().is_some_and(|output| std::ptr::eq(output, field)) {
        return Some(Msg::Source("Record destination", "Đích Record"));
    }
    if let Some([folder, pattern, files]) = file_list_authoring_fields() {
        for (field_exact, msg) in [
            (folder, Msg::Source("Folder path", "Đường dẫn thư mục")),
            (pattern, Msg::Source("Optional pattern", "Mẫu (tùy chọn)")),
            (files, Msg::Source("List destination", "Đích List")),
        ] {
            if std::ptr::eq(field_exact, field) {
                return Some(msg);
            }
        }
    }
    if let Some([path, text, collision, encoding, output]) = file_write_text_authoring_fields() {
        if std::ptr::eq(field, path) {
            return Some(Msg::Source("FilePath", "Đường dẫn tệp"));
        }
        if std::ptr::eq(field, text) {
            return Some(Msg::Source("Text to write", "Văn bản cần ghi"));
        }
        if std::ptr::eq(field, collision) {
            return Some(Msg::Source("If destination exists", "Khi đích đã tồn tại"));
        }
        if std::ptr::eq(field, encoding) {
            return Some(Msg::FieldEncoding);
        }
        if std::ptr::eq(field, output) {
            return Some(Msg::Source("FilePath destination", "Đích FilePath"));
        }
    }
    if let Some([input, output]) = lensweft_editor::set_variable_text_fields() {
        if std::ptr::eq(field, input) {
            return Some(Msg::Source("Text value", "Giá trị văn bản"));
        }
        if std::ptr::eq(field, output) {
            return Some(Msg::Source("Text destination", "Đích Text"));
        }
    }
    if wait_v2_authoring_field().is_some_and(|canonical| std::ptr::eq(canonical, field)) {
        return Some(WAIT_MILLISECONDS_LABEL);
    }
    use FieldType::{Boolean, DataTable, Date, FilePath, JSON, List, Record, Text};
    use Role::{Input, Output};
    if let Some(rows) = excel_read_file_v1_fields() {
        for (canonical, label) in rows.into_iter().zip([
            Msg::Source("File path", "Đường dẫn tệp"),
            Msg::Source("Worksheet", "Trang tính"),
            Msg::Source("Range", "Vùng"),
            Msg::Source("Table destination", "Bảng đích"),
        ]) {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    if let Some([table, path, sheet, collision, output]) = excel_create_file_v1_fields() {
        for (canonical, label) in [
            (table, Msg::Source("Source table", "Bảng nguồn")),
            (path, Msg::Source("File path", "Đường dẫn tệp")),
            (sheet, Msg::Source("Worksheet name", "Tên trang tính")),
            (
                collision,
                Msg::Source("If destination exists", "Khi đích đã tồn tại"),
            ),
            (
                output,
                Msg::Source("FilePath result data item", "Mục dữ liệu kết quả FilePath"),
            ),
        ] {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    if let Some([_, amount, unit, _]) = date_add_v1_fields() {
        if std::ptr::eq(field, amount) {
            return Some(DATE_ADD_AMOUNT);
        }
        if std::ptr::eq(field, unit) {
            return Some(DATE_ADD_UNIT);
        }
    }
    if let Some([value, format, locale, _]) = date_format_v1_fields() {
        if std::ptr::eq(field, value) {
            return Some(Msg::Source("Date (YYYY-MM-DD)", "Ngày (YYYY-MM-DD)"));
        }
        if std::ptr::eq(field, format) {
            return Some(Msg::Source("Date format", "Định dạng ngày"));
        }
        if std::ptr::eq(field, locale) {
            return Some(Msg::Source("Optional locale", "Thiết lập vùng (tùy chọn)"));
        }
    }
    if let Some([value, path, _]) = extract_json_v1_fields() {
        if std::ptr::eq(field, value) {
            return Some(Msg::Source("JSON value", "Giá trị JSON"));
        }
        if std::ptr::eq(field, path) {
            return Some(Msg::Source("JSON path", "Đường dẫn JSON"));
        }
    }
    if let Some([_, _, collision, file]) = csv_write_v1_fields() {
        if std::ptr::eq(field, collision) {
            return Some(Msg::Source(
                "If the destination exists",
                "Nếu tệp đích đã tồn tại",
            ));
        }
        if std::ptr::eq(field, file) {
            return Some(Msg::Source(
                "Result FilePath data item",
                "Mục dữ liệu FilePath kết quả",
            ));
        }
    }
    if map_columns_v1_fields().is_some_and(|[_, mapping, _]| std::ptr::eq(mapping, field)) {
        return Some(Msg::Source("Column mapping", "Ánh xạ cột"));
    }
    if let Some([template, values, _]) = format_v1_fields() {
        if std::ptr::eq(field, template) {
            return Some(Msg::Source("Template input", "Mẫu đầu vào"));
        }
        if std::ptr::eq(field, values) {
            return Some(Msg::Source("Record input", "Đầu vào Record"));
        }
    }
    if let Some([_, pattern, output]) = regex_v1_fields() {
        if std::ptr::eq(field, pattern) {
            return Some(Msg::Source("Pattern input", "Mẫu regex đầu vào"));
        }
        if std::ptr::eq(field, output) {
            return Some(Msg::Source("Matches destination", "Đích kết quả Regex"));
        }
    }
    for id in [PDF_EXTRACT_ID, PDF_SPLIT_ID] {
        let Some(fields) = pdf_pages_v1_fields(id) else {
            continue;
        };
        let (target, collision, output) = if id == PDF_SPLIT_ID {
            (
                Msg::Source("Destination folder path", "Đường dẫn thư mục đích"),
                Msg::Source("If an output file exists", "Nếu tệp kết quả đã tồn tại"),
                Msg::Source("Result List data item", "Mục dữ liệu List kết quả"),
            )
        } else {
            (
                Msg::Source("Destination PDF path", "Đường dẫn PDF đích"),
                Msg::Source("If the destination exists", "Nếu tệp đích đã tồn tại"),
                Msg::Source("Result FilePath data item", "Mục dữ liệu FilePath kết quả"),
            )
        };
        for (canonical, label) in fields.into_iter().zip([
            Msg::Source("Source PDF path", "Đường dẫn PDF nguồn"),
            Msg::Source(
                "Pages in order (one number per line)",
                "Trang theo thứ tự (mỗi dòng một số)",
            ),
            target,
            collision,
            output,
        ]) {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    for id in [ZIP_ID, PDF_MERGE_ID] {
        let Some(fields) = file_collection_v1_fields(id) else {
            continue;
        };
        let target = if id == PDF_MERGE_ID {
            Msg::Source("Merged PDF destination path", "Đường dẫn tệp PDF gộp đích")
        } else {
            Msg::Source("Archive destination path", "Đường dẫn tệp nén đích")
        };
        for (canonical, label) in fields.into_iter().zip([
            Msg::Source(
                "File paths (ordered JSON string array)",
                "Đường dẫn tệp (mảng chuỗi JSON có thứ tự)",
            ),
            target,
            Msg::Source("If the destination exists", "Nếu tệp đích đã tồn tại"),
            Msg::Source("Result FilePath data item", "Mục dữ liệu FilePath kết quả"),
        ]) {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    if let Some(fields) = rename_v2_fields() {
        for (canonical, label) in fields.into_iter().zip([
            Msg::Source("Source FilePath input", "Đầu vào FilePath nguồn"),
            Msg::Source(
                "New file name (no folders)",
                "Tên tệp mới (không kèm thư mục)",
            ),
            Msg::Source("If the name exists", "Nếu tên đã tồn tại"),
            Msg::Source(
                "Result FilePath destination",
                "Mục dữ liệu đích FilePath kết quả",
            ),
        ]) {
            if std::ptr::eq(field, canonical) {
                return Some(label);
            }
        }
    }
    if let Some([message, timeout, output]) = confirm_v2_fields() {
        if std::ptr::eq(field, message) {
            return Some(Msg::Source("Confirmation message", "Nội dung xác nhận"));
        }
        if std::ptr::eq(field, timeout) {
            return Some(Msg::Source("Timeout (ms)", "Thời hạn (ms)"));
        }
        if std::ptr::eq(field, output) {
            return Some(Msg::Source(
                "Approval destination",
                "Mục dữ liệu đích lưu kết quả xác nhận",
            ));
        }
    }
    if let Some([title, message]) = notify_v1_fields() {
        if std::ptr::eq(field, title) {
            return Some(Msg::Source("Notification title", "Tiêu đề thông báo"));
        }
        if std::ptr::eq(field, message) {
            return Some(Msg::Source("Notification message", "Nội dung thông báo"));
        }
    }
    if month_boundary_field(field) {
        return Some(Msg::Source("Month boundary", "Mốc trong tháng"));
    }
    if lensweft_editor::workflow::browser::fields(BROWSER_WAIT_ID, 1)
        .and_then(|fields| fields.iter().find(|field| field.key == "condition"))
        .is_some_and(|condition| std::ptr::eq(condition, field))
    {
        return Some(Msg::Source("Condition", "Điều kiện"));
    }
    if field.choices != Choices::Unspecified {
        return None;
    }
    Some(match (&field.role, field.key, &field.ty, field.required) {
        (Input, "path", FilePath, true) => Msg::FieldPath,
        (Input, "delimiter", Text, false) => Msg::FieldDelimiter,
        (Input, "delimiter", Text, true) => Msg::FieldSplitDelimiter,
        (Input, "encoding", Text, false) => Msg::FieldEncoding,
        (Input, "text", Text, true) => Msg::FieldSource,
        (Input, "format", Text, true)
            if date_parse_v1_fields()
                .is_some_and(|[_, format, _, _]| std::ptr::eq(field, format)) =>
        {
            Msg::Source("Date format", "Định dạng ngày")
        }
        (Input, "timezone", Text, false)
            if date_parse_v1_fields()
                .is_some_and(|[_, _, timezone, _]| std::ptr::eq(field, timezone)) =>
        {
            Msg::Source("Optional time zone", "Múi giờ (tùy chọn)")
        }
        (Input, "value", Date, true) => Msg::Source("Date (YYYY-MM-DD)", "Ngày (YYYY-MM-DD)"),
        (Output, "date", Date, true) => Msg::Source("Destination date", "Ngày đích"),
        (Input, "from", Text, true) => Msg::FieldFind,
        (Input, "to", Text, true) => Msg::FieldReplacement,
        (Output, "exists", Boolean, true) => Msg::FieldExists,
        (Output, "table", DataTable, true) => Msg::FieldTable,
        (Input, "table", DataTable, true) => Msg::Source("Table", "Bảng"),
        (Input, "key", Record, true) => Msg::Source("Key", "Khóa"),
        (Input, "name", Text, true) => {
            Msg::Source("Environment variable name", "Tên biến môi trường")
        }
        (Output, "value", Text, true) => Msg::Source("Text destination", "Đích Text"),
        (Input, "code", Text, true) => {
            Msg::Source("Business exception code", "Mã ngoại lệ nghiệp vụ")
        }
        (Input, "message", Text, false) => Msg::Source("Optional message", "Thông báo (tùy chọn)"),
        (Input, "profile", Text, true) => Msg::Source("Browser profile", "Hồ sơ trình duyệt"),
        (Input, "headless", Boolean, true) => Msg::Source("Run headless", "Chạy không giao diện"),
        (Input, "url", Text, true) => Msg::Source("URL", "URL"),
        (Role::Input, "target", FieldType::TargetRef, true) => {
            Msg::Source("Web target", "Mục tiêu web")
        }
        (Role::Input, "timeout", FieldType::Duration, true) => {
            Msg::Source("Timeout (ms)", "Thời hạn (ms)")
        }
        (Input, "expected", Text, false) => Msg::Source("Expected text", "Văn bản mong đợi"),
        (Role::Input, "stable_ms", FieldType::Duration, false) => {
            Msg::Source("Stable for (ms)", "Ổn định trong (ms)")
        }
        (Role::Output, "session", FieldType::BrowserSession, true)
        | (Role::VariableInput, "session", FieldType::BrowserSession, true) => {
            Msg::Source("Browser session", "Phiên trình duyệt")
        }
        (Output, "record", Record, true) => Msg::Source("Record", "Bản ghi"),
        (Output, "sha256", Text, true) => Msg::FieldSha256,
        (Output, "text", Text, true) => Msg::FieldText,
        (Output, "name", Text, true) => Msg::FieldFilename,
        (Output, "parts", List, true) => Msg::FieldParts,
        (Output, "value", JSON, true) => Msg::Source("JSON destination", "Đích JSON"),
        _ => return None,
    })
}

fn unique_entry<'a>(entries: &'a [Entry], id: &str, version: u32) -> Option<&'a Entry> {
    let mut matches = entries
        .iter()
        .filter(|entry| (entry.id, entry.version) == (id, version));
    let only = matches.next()?;
    matches.next().is_none().then_some(only)
}

// Resolve the Studio registration before checking whether its mode permits
// authoring. An insertable/view-only duplicate must not pick either one.
pub(crate) fn registered_entry(id: &str, version: u32) -> Option<&'static Entry> {
    unique_entry(ENTRIES.as_slice(), id, version)
}

pub fn binding_entry(action: &Action) -> Option<&'static Entry> {
    registered_entry(action.id(), action.version()).filter(|entry| {
        entry.uses_binding_form()
            && !entry.factory_insert_only()
            // Its Properties open a form of its own.
            && !entry.has_own_form()
    })
}

impl Entry {
    pub(crate) fn http_get(&self) -> bool {
        self.id == lensweft_catalog::HTTP_REQUEST_ID
            && lensweft_catalog::is_http_get_version(self.version)
    }

    pub fn fields(&self) -> impl Iterator<Item = &'static Field> {
        let fields = match resolve(self.id, Some(self.version)).map(|e| &e.kind) {
            Ok(Kind::Action(action)) => action.fields,
            _ => &[],
        };
        let csv_write = self.csv_write_insert();
        fields.iter().filter(move |f| {
            if csv_write && f.key == "delimiter" {
                return false;
            }
            // #79 leaves only the optional CSV JSON schema outside the read form.
            !matches!(
                (self.id, self.version, &f.role, f.key, &f.ty, f.required),
                ("csv.read", 1, Role::Input, "schema", FieldType::JSON, false)
            )
        })
    }

    pub(crate) fn date_add_insert(&self) -> bool {
        (self.id, self.version, self.group) == (DATE_ADD_ID, 1, Group::Text)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && date_add_v1_fields().is_some()
    }

    pub(crate) fn date_format_insert(&self) -> bool {
        (self.id, self.version, self.group) == (DATE_FORMAT_ID, 1, Group::Text)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && date_format_v1_fields().is_some()
    }

    pub(crate) fn extract_json_insert(&self) -> bool {
        (self.id, self.version, self.group) == (EXTRACT_JSON_ID, 1, Group::Data)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && extract_json_v1_fields().is_some()
    }

    pub(crate) fn excel_create_file_insert(&self) -> bool {
        if (self.id, self.version, self.group) != (EXCEL_CREATE_FILE_ID, 1, Group::Excel)
            || !self.binding_form
            || !registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            || excel_create_file_v1_fields().is_none()
        {
            return false;
        }
        resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
            descriptor.group.id == "excel"
                && descriptor.subgroup == "excel_file"
                && descriptor.icon == "file-new"
        })
    }

    pub(crate) fn excel_read_file_insert(&self) -> bool {
        (self.id, self.version, self.group) == (EXCEL_READ_FILE_ID, 1, Group::Excel)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && excel_read_file_v1_fields().is_some()
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "excel"
                    && descriptor.subgroup == "excel_file"
                    && descriptor.icon == "spreadsheet"
            })
    }

    pub(crate) fn excel_session_insert(&self) -> bool {
        let expected_icon = match (self.id, self.version, self.group) {
            (EXCEL_SESSION_CREATE_ID, 1, Group::Excel) => "file-new",
            (EXCEL_SESSION_READ_RANGE_ID, 1, Group::Excel) => "range",
            (EXCEL_SESSION_CLOSE_ID, 1, Group::Excel) => "close",
            _ => return false,
        };
        self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && excel_session_v1_fields(self.id).is_some()
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "excel"
                    && descriptor.subgroup == "excel_office"
                    && descriptor.icon == expected_icon
            })
    }

    pub(crate) fn file_info_insert(&self) -> bool {
        (self.id, self.version, self.group) == (FILE_INFO_ID, 1, Group::File)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && file_info_v1_fields().is_some()
    }

    pub(crate) fn file_transfer_insert(&self) -> bool {
        let icon = match (self.id, self.version, self.group) {
            (FILE_COPY_ID, 1, Group::File) => "copy",
            (FILE_MOVE_ID, 1, Group::File) => "folder-move",
            _ => return false,
        };
        self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "file"
                    && descriptor.subgroup == "file"
                    && descriptor.icon == icon
            })
            && file_transfer_authoring_fields(self.id, self.version).is_some()
    }

    pub(crate) fn csv_write_insert(&self) -> bool {
        (self.id, self.version, self.group) == (CSV_WRITE_ID, 1, Group::Excel)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && csv_write_v1_fields().is_some()
    }

    pub(crate) fn file_unzip_insert(&self) -> bool {
        (self.id, self.version, self.group) == (FILE_UNZIP_ID, 1, Group::File)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "file"
                    && descriptor.subgroup == "file"
                    && descriptor.icon == "archive"
            })
            && file_unzip_authoring_fields().is_some()
    }

    pub(crate) fn file_mkdir_insert(&self) -> bool {
        (self.id, self.version, self.group) == (FILE_MKDIR_ID, 1, Group::File)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "file"
                    && descriptor.subgroup == "file"
                    && descriptor.icon == "folder-new"
            })
            && file_mkdir_authoring_fields().is_some()
    }

    pub(crate) fn file_list_insert(&self) -> bool {
        (self.id, self.version, self.group) == (FILE_LIST_ID, 1, Group::File)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && resolve(self.id, Some(self.version)).is_ok_and(|descriptor| {
                descriptor.group.id == "file"
                    && descriptor.subgroup == "file"
                    && descriptor.icon == "folder-list"
            })
            && file_list_authoring_fields().is_some()
    }

    pub(crate) fn file_write_text_insert(&self) -> bool {
        (self.id, self.version, self.group) == (FILE_WRITE_TEXT_ID, 1, Group::File)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(entry, self))
            && file_write_text_authoring_fields().is_some()
    }

    pub(crate) fn pdf_pages_insert(&self) -> bool {
        matches!((self.id, self.version), (PDF_EXTRACT_ID | PDF_SPLIT_ID, 1))
            && self.group == Group::Pdf
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && pdf_pages_v1_fields(self.id).is_some()
    }

    pub(crate) fn wait_v2_insert(&self) -> bool {
        (self.id, self.version, self.group)
            == (
                SYSTEM_WAIT_ID,
                SYSTEM_WAIT_MILLISECONDS_VERSION,
                Group::System,
            )
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && wait_v2_authoring_field().is_some()
    }

    pub(crate) fn file_collection_insert(&self) -> bool {
        matches!(
            (self.id, self.group),
            (ZIP_ID, Group::File) | (PDF_MERGE_ID, Group::Pdf)
        ) && self.version == 1
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && file_collection_v1_fields(self.id).is_some()
    }

    pub(crate) fn rename_insert(&self) -> bool {
        (self.id, self.version) == (FILE_RENAME_ID, FILE_RENAME_AUTHORING_VERSION)
            && self.group == Group::File
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && rename_v2_fields().is_some()
    }

    pub(crate) fn clipboard_read_insert(&self) -> bool {
        (self.id, self.version, self.group) == (CLIPBOARD_READ_ID, 1, Group::Clipboard)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|exact| std::ptr::eq(self, exact))
            && clipboard_read_v1_field().is_some()
    }

    pub(crate) fn clipboard_write_insert(&self) -> bool {
        (self.id, self.version, self.group) == (CLIPBOARD_WRITE_ID, 1, Group::Clipboard)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|exact| std::ptr::eq(self, exact))
            && clipboard_write_v1_field().is_some()
    }

    pub(crate) fn set_variable_text_insert(&self) -> bool {
        (self.id, self.version, self.group) == (SET_VARIABLE_ID, 1, Group::Data)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|exact| std::ptr::eq(self, exact))
            && lensweft_editor::set_variable_text_fields().is_some()
    }

    pub(crate) fn request_input_insert(&self) -> bool {
        (self.id, self.version, self.group)
            == (
                SYSTEM_REQUEST_INPUT_ID,
                SYSTEM_REQUEST_INPUT_VERSION,
                Group::System,
            )
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && request_input_v2_fields().is_some()
    }

    pub(crate) fn browser_insert(&self) -> bool {
        self.group == Group::Browser
            && self.binding_form
            && lensweft_editor::workflow::browser::fields(self.id, self.version).is_some()
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
    }

    pub(crate) fn confirm_insert(&self) -> bool {
        (self.id, self.version) == (SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION)
            && self.group == Group::System
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && confirm_v2_fields().is_some()
    }

    pub(crate) fn choose_folder_insert(&self) -> bool {
        (self.id, self.version, self.group) == (SYSTEM_CHOOSE_FOLDER_ID, 1, Group::System)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(entry, self))
            && system_choose_folder_authoring_field().is_some()
    }

    pub(crate) fn choose_file_insert(&self) -> bool {
        (self.id, self.version, self.group) == (SYSTEM_CHOOSE_FILE_ID, 1, Group::System)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && system_choose_file_authoring_fields().is_some()
    }

    pub(crate) fn system_session_insert(&self) -> bool {
        (self.id, self.version, self.group) == (SYSTEM_SESSION_ID, 1, Group::System)
            && self.binding_form
            && registered_entry(self.id, self.version)
                .is_some_and(|entry| std::ptr::eq(self, entry))
            && system_session_v1_field().is_some()
    }

    /// This offered form is for initial insertion only; extant steps keep their
    /// dedicated masked Properties. Do not widen modes based on a lookalike row.
    pub fn factory_insert_only(&self) -> bool {
        if matches!(self.id, FILE_COPY_ID | FILE_MOVE_ID) {
            return self.file_transfer_insert();
        }
        if self.id == SYSTEM_REQUEST_INPUT_ID {
            return self.request_input_insert();
        }
        if self.id == FILE_INFO_ID {
            return self.file_info_insert();
        }
        if self.id == CLIPBOARD_READ_ID {
            return self.clipboard_read_insert();
        }
        if self.id == CLIPBOARD_WRITE_ID {
            return self.clipboard_write_insert();
        }
        if self.id == SYSTEM_CHOOSE_FOLDER_ID {
            return self.choose_folder_insert();
        }
        if self.id == SYSTEM_CHOOSE_FILE_ID {
            return self.choose_file_insert();
        }
        if self.id == SYSTEM_SESSION_ID {
            return self.system_session_insert();
        }
        if self.id == SET_VARIABLE_ID {
            return self.set_variable_text_insert();
        }
        if self.id == DATE_ADD_ID {
            return self.date_add_insert();
        }
        if self.id == DATE_FORMAT_ID {
            return self.date_format_insert();
        }
        if self.id == EXTRACT_JSON_ID {
            return self.extract_json_insert();
        }
        if self.id == CSV_WRITE_ID {
            return self.csv_write_insert();
        }
        if self.id == EXCEL_CREATE_FILE_ID {
            return self.excel_create_file_insert();
        }
        if self.id == EXCEL_READ_FILE_ID {
            return self.excel_read_file_insert();
        }
        if matches!(
            self.id,
            EXCEL_SESSION_CREATE_ID | EXCEL_SESSION_READ_RANGE_ID | EXCEL_SESSION_CLOSE_ID
        ) {
            return self.excel_session_insert();
        }
        if self.id == SYSTEM_WAIT_ID {
            return self.wait_v2_insert();
        }
        if self.id == SYSTEM_CONFIRM_ID {
            return self.confirm_insert();
        }
        if self.group == Group::Browser {
            return false;
        }
        if self.id == FILE_UNZIP_ID {
            return self.file_unzip_insert();
        }
        if self.id == FILE_MKDIR_ID {
            return self.file_mkdir_insert();
        }
        if self.id == FILE_LIST_ID {
            return self.file_list_insert();
        }
        if self.id == FILE_WRITE_TEXT_ID {
            return self.file_write_text_insert();
        }
        if self.id == FILE_RENAME_ID {
            return self.rename_insert();
        }
        if matches!(self.id, ZIP_ID | PDF_MERGE_ID) {
            return self.file_collection_insert();
        }
        if matches!(self.id, PDF_EXTRACT_ID | PDF_SPLIT_ID) {
            return self.pdf_pages_insert();
        }
        if !self.binding_form || self.version != 1 {
            return false;
        }
        if self.id == "date.parse" {
            return self.group == Group::Text && date_parse_v1_fields().is_some();
        }
        if self.id == NOTIFY_ID {
            return self.group == Group::System && notify_v1_fields().is_some();
        }
        if self.id == FORMAT_ID && self.version == 1 {
            return self.group == Group::Text && format_v1_fields().is_some();
        }
        if self.id == REGEX_ID {
            return self.group == Group::Text && regex_v1_fields().is_some();
        }
        if self.id == "data.map_columns" {
            return self.group == Group::Data && map_columns_v1_fields().is_some();
        }
        let Ok(Kind::Action(action)) =
            resolve(self.id, Some(self.version)).map(|entry| &entry.kind)
        else {
            return false;
        };
        if (self.id, self.group) == (ENVIRONMENT_ID, Group::System) {
            // Read and system.inspect describe R3; this offer cannot grant either.
            return action.effect == Effect::Read
                && action.capabilities == ["system.inspect"]
                && matches!(
                    action.fields,
                    [
                        Field {
                            role: Role::Input,
                            key: "name",
                            ty: FieldType::Text,
                            required: true,
                            choices: Choices::Unspecified
                        },
                        Field {
                            role: Role::Output,
                            key: "value",
                            ty: FieldType::Text,
                            required: true,
                            choices: Choices::Unspecified
                        },
                    ]
                );
        }
        if action.effect != Effect::Pure || !action.capabilities.is_empty() {
            return false;
        }
        matches!(
            (self.id, self.group, action.fields),
            (
                "data.parse_json",
                Group::Data,
                [
                    Field {
                        role: Role::Input,
                        key: "text",
                        ty: FieldType::Text,
                        required: true,
                        choices: Choices::Unspecified
                    },
                    Field {
                        role: Role::Output,
                        key: "value",
                        ty: FieldType::JSON,
                        required: true,
                        choices: Choices::Unspecified
                    },
                ]
            ) | (
                BUSINESS_ID,
                Group::System,
                [
                    Field {
                        role: Role::Input,
                        key: "code",
                        ty: FieldType::Text,
                        required: true,
                        choices: Choices::Unspecified
                    },
                    Field {
                        role: Role::Input,
                        key: "message",
                        ty: FieldType::Text,
                        required: false,
                        choices: Choices::Unspecified
                    },
                ]
            )
        )
    }

    /// The panel asks this of every action in every frame, and the answer lies
    /// in the catalog, which never changes.
    pub fn uses_binding_form(&self) -> bool {
        type Key = (&'static str, u32, usize, bool);
        thread_local! {
            static KNOWN: std::cell::RefCell<std::collections::HashMap<Key, bool>> =
                Default::default();
        }
        let key = (
            self.id,
            self.version,
            self.group as usize,
            self.binding_form,
        );
        if let Some(known) = KNOWN.with_borrow(|all| all.get(&key).copied()) {
            return known;
        }
        let binds = self.has_binding_form();
        KNOWN.with_borrow_mut(|all| all.insert(key, binds));
        binds
    }

    fn has_binding_form(&self) -> bool {
        if self.group == Group::Browser {
            return self.browser_insert();
        }
        if self.has_script_form() || self.calculates_value() || self.http_get() {
            return true;
        }
        if self.typed_pure_form() {
            return self.fields().all(|f| pure::label(f).is_some());
        }
        if matches!(
            self.id,
            "data.parse_json"
                | EXTRACT_JSON_ID
                | SET_VARIABLE_ID
                | CLIPBOARD_READ_ID
                | CLIPBOARD_WRITE_ID
                | "data.map_columns"
                | "date.parse"
                | DATE_ADD_ID
                | DATE_FORMAT_ID
                | BUSINESS_ID
                | ENVIRONMENT_ID
                | NOTIFY_ID
                | SYSTEM_CONFIRM_ID
                | SYSTEM_WAIT_ID
                | SYSTEM_SESSION_ID
                | SYSTEM_CHOOSE_FILE_ID
                | SYSTEM_CHOOSE_FOLDER_ID
                | SYSTEM_REQUEST_INPUT_ID
                | FILE_RENAME_ID
                | FILE_WRITE_TEXT_ID
                | FILE_MKDIR_ID
                | FILE_LIST_ID
                | FILE_UNZIP_ID
                | CSV_WRITE_ID
                | FILE_INFO_ID
                | FILE_COPY_ID
                | FILE_MOVE_ID
                | EXCEL_CREATE_FILE_ID
                | EXCEL_READ_FILE_ID
                | EXCEL_SESSION_CREATE_ID
                | EXCEL_SESSION_READ_RANGE_ID
                | EXCEL_SESSION_CLOSE_ID
                | ZIP_ID
                | PDF_MERGE_ID
                | PDF_EXTRACT_ID
                | PDF_SPLIT_ID
                | FORMAT_ID
                | REGEX_ID
        ) {
            return self.factory_insert_only();
        }
        if !self.binding_form {
            return false;
        }
        let mut fields = self.fields().peekable();
        fields.peek().is_some_and(|f| f.role == Role::Input)
            && fields.all(|f| binding_label(f).is_some())
    }

    pub(crate) fn matches(&self, query: &str) -> bool {
        let path = fold_search(&format!(
            "{} {}",
            self.path,
            self.group.labels().search_text()
        ));
        let mut leaf = query;
        if query.contains('/') {
            let parts = query.replace('/', " ");
            if parts.trim().is_empty() {
                return false;
            }
            if parts.split_whitespace().all(|term| path.contains(term)) {
                return true;
            }
            // Narrow a category path with the same free-text search as a plain query.
            // Consume only taxonomy segments: a hint like Origin/redirect stays literal.
            while let Some((segment, rest)) = leaf.split_once('/') {
                if segment.trim().is_empty()
                    || !segment.split_whitespace().all(|term| path.contains(term))
                {
                    break;
                }
                // A separator is not a search term, even if the hint contains '/'.
                if rest.trim_start().starts_with('/') {
                    return false;
                }
                leaf = rest;
            }
        }
        // After consuming its shared Excel/CSV directory, only this restored
        // workbook row uses its own subgroup in the leaf search. In particular,
        // the directory's "CSV" cannot turn "Excel và CSV / Đọc CSV" into a
        // workbook match. The existing broad/nonqualified search is unchanged.
        let leaf_path =
            if (self.excel_read_file_insert() || self.excel_session_insert()) && leaf != query {
                self.path
            } else {
                &path
            };
        let index = fold_search(&format!(
            "{} {} {} {}",
            self.id,
            self.title.search_text(),
            leaf_path,
            self.terms.join(" ")
        ));
        leaf.split_whitespace().all(|term| index.contains(term))
    }

    fn log_fields<'a>(mut fields: impl Iterator<Item = &'a Field>) -> bool {
        matches!(
            fields.next(),
            Some(Field {
                role: Role::Input,
                key: "message",
                ty: FieldType::Text,
                required: true,
                choices: Choices::Unspecified
            })
        ) && fields.next().is_none()
    }

    pub(crate) fn is_control(&self) -> bool {
        self.group == Group::Flow
    }

    pub fn can_insert(&self) -> bool {
        self.compares_tables()
            || self.uses_binding_form()
            || self.is_control()
            || ((self.id, self.version) == (LOG_ID, LOG_VERSION) && Self::log_fields(self.fields()))
    }

    pub fn bind(&self, value: &str) -> Result<Action, &'static str> {
        if (self.id, self.version) != (LOG_ID, LOG_VERSION) || !self.can_insert() {
            return Err("This action is unavailable in this editor.");
        }
        if value.trim().is_empty() {
            return Err("Enter a message before adding this action.");
        }
        let action = Action::Log {
            message: value.into(),
        };
        if (action.id(), action.version()) != (self.id, self.version) {
            return Err("The action definition changed.");
        }
        Ok(action)
    }
}
pub(crate) fn fold_search(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|letter| {
            Some(match letter {
                'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ'
                | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' => 'a',
                'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => {
                    'e'
                }
                'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
                'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ'
                | 'ớ' | 'ở' | 'ỡ' | 'ợ' => 'o',
                'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => {
                    'u'
                }
                'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
                'đ' => 'd',
                '\u{0300}' | '\u{0301}' | '\u{0302}' | '\u{0303}' | '\u{0306}' | '\u{0309}'
                | '\u{031b}' | '\u{0323}' => return None,
                _ => letter,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versioned_search_is_exact_and_never_promotes_unprojected_versions() {
        let filter = Filter::default();
        let current = filter.results(" SYSTEM.CONFIRM@2 ");
        assert!(matches!(current.as_slice(), [entry]
            if (entry.id, entry.version) == ("system.confirm", 2) && entry.can_insert()));
        for missing in [
            "system.confirm@1",
            "system.confirm@999",
            "system.confirm@4294967296",
        ] {
            assert!(
                filter.results(missing).is_empty(),
                "unexpected fallback for {missing}"
            );
        }
        let family = Filter {
            group: Some(Group::Text),
            ..filter
        };
        assert!(family.results("system.confirm@2").is_empty());
        assert!(matches!(family.results("text.trim@1").as_slice(), [entry]
            if (entry.id, entry.version) == ("text.trim", 1) && entry.can_insert()));
    }

    #[test]
    fn registration_refuses_duplicate_identity_before_deciding_authoring_mode() {
        let regular = form_entry("text.trim", Group::Text, true);
        let view_only = Entry {
            binding_form: false,
            group: Group::System,
            ..form_entry("text.trim", Group::Text, true)
        };
        let next_version = Entry {
            version: 2,
            ..form_entry("text.trim", Group::Text, true)
        };
        let mut candidates = [regular, view_only, next_version];
        assert!(unique_entry(&candidates, "text.trim", 1).is_none());
        candidates.swap(0, 1);
        assert!(unique_entry(&candidates, "text.trim", 1).is_none());
        assert!(std::ptr::eq(
            unique_entry(&candidates, "text.trim", 2).unwrap(),
            &candidates[2]
        ));
        assert!(unique_entry(&candidates, "text.trim", 0).is_none());
        assert!(unique_entry(&candidates, "text.replace", 1).is_none());
    }

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    enum Key {
        Input(&'static str),
        Output(&'static str),
    }
    use Key::{Input, Output};

    fn keys(entry: &Entry) -> Vec<Key> {
        entry
            .fields()
            .map(|f| {
                if f.role == Role::Output {
                    Output(f.key)
                } else {
                    Input(f.key)
                }
            })
            .collect()
    }

    #[test]
    fn log_search_matches_r3_id_titles_category_and_hint() {
        for query in [
            "  ",
            "SYSTEM.LOG",
            "message log",
            "Ghi Nhật Ký",
            "ghi nhat ky",
            "ghi nha\u{0323}\u{0302}t ky\u{0301}",
            "hệ thống",
            "files system",
            "system interaction",
            "redact secrets",
            "ĐẦU VÀO",
            "dau vao",
            "message kiem tra",
        ] {
            assert!(LOG.matches(&fold_search(query)), "{query:?}");
        }
        for query in ["excel", "log python", "if else", "dau vao excel"] {
            assert!(!LOG.matches(&fold_search(query)), "{query:?}");
        }
    }

    #[test]
    fn groups_and_languages_preserve_wait_bindings() {
        let mut filter = Filter::default();
        let both = filter.results("Wait for element");
        assert_eq!(both.len(), 2);
        for locale in [Locale::En, Locale::Vi] {
            filter.locale = locale;
            filter.next_group();
            let wait = filter.results("wait");
            let [wait] = wait.as_slice() else {
                panic!("only one exact System Wait profile");
            };
            assert_eq!(
                (wait.id, wait.version),
                (SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION)
            );
            assert!(wait.wait_v2_insert());
            assert_eq!(keys(wait), &[Input("duration")]);
            assert!(filter.results("system.wait@1").is_empty());
            let log = filter.results("Files & system / System")[0];
            assert_eq!((log.id, log.version), ("system.log", 1));
            assert_eq!(keys(log), &[Input("message")]);
            assert_eq!(
                log.bind(" x ").unwrap(),
                Action::Log {
                    message: " x ".into()
                }
            );
            filter.next_group();
            let desktop = filter.results("cho giao dien")[0];
            assert!(std::ptr::eq(desktop, both[0]));
            assert_eq!((desktop.id, desktop.version), ("desktop.wait", 1));
            assert_eq!(
                keys(desktop),
                &[
                    Input("target"),
                    Input("timeout"),
                    Output("exists"),
                    Input("condition"),
                    Input("expected"),
                    Input("stable_ms")
                ]
            );
            assert!(desktop.bind("x").is_err());
            assert!(filter.results("browser.wait").is_empty());
            filter.next_group();
            let web = filter.results("cho trang web")[0];
            assert!(std::ptr::eq(web, both[1]));
            assert_eq!((web.id, web.version), ("browser.wait", 1));
            assert_eq!(
                keys(web),
                &[
                    Input("session"),
                    Input("target"),
                    Input("timeout"),
                    Input("condition"),
                    Input("expected"),
                    Input("stable_ms")
                ]
            );
            assert!(web.bind("x").is_err());
            assert!(filter.results("desktop.wait").is_empty());
            filter.next_group();
            assert_eq!(
                filter.results("tinh ma kiem tra tep")[0].id,
                "file.checksum"
            );
            assert_eq!(filter.results("read text file")[0].id, "file.read_text");
            filter.next_group();
            for query in ["csv.read", "Read CSV", "đọc CSV", "doc csv"] {
                let csv = filter.results(query)[0];
                assert_eq!((csv.id, csv.version), ("csv.read", 1));
                assert_eq!(
                    locale.label(csv.title),
                    if locale == Locale::En {
                        "Read CSV"
                    } else {
                        "Đọc CSV"
                    }
                );
            }
            filter.next_group();
            assert_eq!(filter.group, Some(Group::Pdf));
            for query in [
                "pdf.extract_pages",
                "Extract PDF pages",
                "Trích xuất trang PDF",
                "trich xuat trang pdf",
            ] {
                let pdf = filter.results(query)[0];
                assert_eq!((pdf.id, pdf.version), ("pdf.extract_pages", 1));
                assert_eq!(
                    locale.label(pdf.title),
                    if locale == Locale::En {
                        "Extract PDF pages"
                    } else {
                        "Trích xuất trang PDF"
                    }
                );
            }
            assert!(filter.results("thay the van ban").is_empty());
            filter.next_group();
            assert_eq!(filter.group, Some(Group::Text));
            assert_eq!(filter.results("thay the van ban")[0].id, "text.replace");
            assert_eq!(filter.results("tach van ban")[0].id, "text.split");
            assert_eq!(filter.results("split text")[0].id, "text.split");
            assert_eq!(
                filter.results("chuan hoa ten tep")[0].id,
                "text.sanitize_filename"
            );
            filter.next_group();
            let lookup = filter.results("tra cuu gia tri");
            assert_eq!(
                lookup.iter().map(|entry| entry.id).collect::<Vec<_>>(),
                ["data.lookup"]
            );
            assert!(lookup[0].can_insert());
            filter.next_group();
            assert_eq!(filter.group, Some(Group::Flow));
            assert_eq!(filter.results("for each")[0].id, LOOP_ID);
            filter.next_group();
            assert_eq!(filter.group, Some(Group::Clipboard));
            let clipboard = filter.results("clipboard.write@1");
            assert_eq!(
                clipboard
                    .iter()
                    .map(|e| (e.id, e.version))
                    .collect::<Vec<_>>(),
                [(CLIPBOARD_WRITE_ID, 1)]
            );
            assert!(clipboard[0].clipboard_write_insert());
            let reads = filter.results("clipboard.read@1");
            assert_eq!(reads.len(), 1);
            assert_eq!((reads[0].id, reads[0].version), (CLIPBOARD_READ_ID, 1));
            assert!(reads[0].clipboard_read_insert() && !reads[0].clipboard_write_insert());
            assert!(filter.results("clipboard.read@2").is_empty());
            assert!(filter.results("clipboard.write@2").is_empty());
            filter.next_group();
            assert_eq!(filter.group, None);
            for query in [
                "Applications / Browser automation / Wait & extract",
                "Applications / Tự động hóa trình duyệt / Wait & extract",
                "browser/wait_extract",
            ] {
                let found = filter.results(query);
                assert_eq!(
                    found
                        .iter()
                        .map(|entry| (entry.id, entry.version))
                        .collect::<Vec<_>>(),
                    [
                        (BROWSER_WAIT_ID, 1),
                        (BROWSER_GET_TEXT_ID, 1),
                        (BROWSER_EXTRACT_TABLE_ID, 1),
                    ],
                    "{query}"
                );
                for entry in found {
                    assert!(entry.browser_insert());
                    assert!(entry.bind("x").is_err());
                    assert_eq!(
                        lensweft_catalog::availability(entry.id, Some(entry.version)),
                        lensweft_catalog::Availability::Unsupported
                    );
                }
            }
            assert_ne!(locale.label(desktop.title), locale.label(web.title));
        }
    }

    #[test]
    fn navigation_paths_preserve_taxonomy_ids_in_both_locales() {
        let expected = [
            ("browser.back", ["Go back", "Quay lại trang"]),
            ("browser.forward", ["Go forward", "Tiến tới trang"]),
            ("browser.navigate", ["Navigate to URL", "Đi đến URL"]),
            ("browser.reload", ["Reload page", "Tải lại trang"]),
        ];
        for locale in [Locale::En, Locale::Vi] {
            let mut filter = Filter {
                locale,
                group: None,
            };
            for query in [
                "browser/navigation",
                "Browser automation / Navigation",
                "Applications / Tự động hóa trình duyệt / Navigation",
                "tu dong hoa trinh duyet/navigation",
            ] {
                let mut entries = filter.results(query);
                entries.sort_by_key(|entry| entry.id);
                assert_eq!(entries.len(), expected.len(), "{query}");
                for (entry, (id, title)) in entries.into_iter().zip(expected) {
                    assert_eq!(
                        (entry.group, entry.id, entry.version),
                        (Group::Browser, id, 1)
                    );
                    assert_eq!(
                        locale.label(entry.title),
                        title[usize::from(locale == Locale::Vi)]
                    );
                    assert_eq!(
                        filter.results(id).iter().map(|e| e.id).collect::<Vec<_>>(),
                        [id]
                    );
                    assert!(entry.bind("x").is_err());
                }
            }
            for (query, id) in [
                ("browser navigation reload", "browser.reload"),
                ("trinh duyet quay lai trang", "browser.back"),
                ("Origin/redirect", "browser.navigate"),
                ("tien toi trang", "browser.forward"),
            ] {
                let found = filter.results(query);
                assert_eq!(found.len(), 1, "{query}");
                assert_eq!(found[0].id, id);
            }
            for query in [
                "/",
                " / / ",
                "desktop/navigation",
                "browser/missing",
                "no-such-catalog-entry",
            ] {
                assert!(filter.results(query).is_empty(), "{query}");
            }
            filter.group = Some(Group::Desktop);
            assert!(filter.results("browser/navigation").is_empty());
            filter.group = Some(Group::Browser);
            assert_eq!(filter.results("browser/navigation").len(), 4);
        }
    }

    #[test]
    fn taxonomy_paths_can_narrow_to_an_action_without_changing_eligibility() {
        for locale in [Locale::En, Locale::Vi] {
            let mut filter = Filter {
                locale,
                group: None,
            };
            for (query, id, insertable) in [
                ("browser/navigation/reload", "browser.reload", false),
                (
                    "Browser automation / Navigation / Reload page",
                    "browser.reload",
                    false,
                ),
                (
                    "Tự động hóa trình duyệt / Navigation / Ta\u{309}i la\u{323}i trang",
                    "browser.reload",
                    false,
                ),
                (
                    "browser/navigation/Origin/redirect",
                    "browser.navigate",
                    true,
                ),
                ("desktop/Wait for element", "desktop.wait", false),
                ("browser/Wait for element", BROWSER_WAIT_ID, true),
                (
                    "browser/wait_extract/shared action deadline",
                    BROWSER_WAIT_ID,
                    true,
                ),
                (
                    "Tự động hóa trình duyệt / Wait & extract / Đọc văn bản web",
                    BROWSER_GET_TEXT_ID,
                    true,
                ),
                ("browser/session/browser.close", BROWSER_CLOSE_ID, true),
                (
                    "Browser automation / Sessions & tabs / Launch browser",
                    BROWSER_LAUNCH_ID,
                    true,
                ),
                ("Text & date/time / text.trim", "text.trim", true),
                ("Excel và CSV / Đọc CSV", "csv.read", true),
                ("Excel files / Read Excel file", EXCEL_READ_FILE_ID, true),
                ("Excel và CSV / Đọc tệp Excel", EXCEL_READ_FILE_ID, true),
                (
                    "Applications / Excel / Create Excel file",
                    EXCEL_CREATE_FILE_ID,
                    true,
                ),
                ("Excel và CSV / Tạo tệp Excel", EXCEL_CREATE_FILE_ID, true),
                ("data/lookup", "data.lookup", true),
                ("data / Tra cứu giá trị", "data.lookup", true),
            ] {
                let found = filter.results(query);
                assert_eq!(found.len(), 1, "{query}");
                let original = filter.results(id);
                assert!(std::ptr::eq(found[0], original[0]), "{query}");
                assert_eq!(
                    (found[0].id, found[0].version, found[0].can_insert()),
                    (id, 1, insertable)
                );
            }
            for query in [
                "desktop/navigation/reload",
                "browser/navigation/wait",
                "browser/wait_extract/launch",
                "browser/wait_extract/browser.wait_url",
                "browser//reload",
                "browser/ / redirect",
                "Text & date/time // trim",
                "/reload",
                "reload/browser",
                "text/Origin/redirect",
            ] {
                assert!(filter.results(query).is_empty(), "{query}");
            }
            assert_eq!(filter.results("browser/navigation").len(), 4);
            assert_eq!(filter.results("Wait for element").len(), 2);
            // Broad terms can span the action title and its localized taxonomy.
            assert_eq!(
                filter
                    .results("browser/session/Đóng trình duyệt")
                    .iter()
                    .map(|entry| (entry.id, entry.version))
                    .collect::<Vec<_>>(),
                [(BROWSER_LAUNCH_ID, 1), (BROWSER_CLOSE_ID, 1)]
            );
            filter.group = Some(Group::Desktop);
            assert!(filter.results("browser/navigation/reload").is_empty());
        }
    }

    #[test]
    fn studio_projections_match_catalog_contracts() {
        let ids = [
            "system.log",
            BUSINESS_ID,
            ENVIRONMENT_ID,
            NOTIFY_ID,
            SYSTEM_CONFIRM_ID,
            SYSTEM_REQUEST_INPUT_ID,
            SYSTEM_WAIT_ID,
            SYSTEM_SESSION_ID,
            SYSTEM_CHOOSE_FILE_ID,
            SYSTEM_CHOOSE_FOLDER_ID,
            "desktop.wait",
            BROWSER_LAUNCH_ID,
            "browser.wait",
            BROWSER_GET_TEXT_ID,
            BROWSER_EXTRACT_TABLE_ID,
            BROWSER_CLOSE_ID,
            "browser.navigate",
            "browser.back",
            "browser.forward",
            "browser.reload",
            "file.checksum",
            "file.read_text",
            "file.exists",
            FILE_INFO_ID,
            FILE_WRITE_TEXT_ID,
            FILE_RENAME_ID,
            ZIP_ID,
            FILE_COPY_ID,
            FILE_MOVE_ID,
            FILE_MKDIR_ID,
            FILE_LIST_ID,
            FILE_UNZIP_ID,
            "csv.read",
            CSV_WRITE_ID,
            EXCEL_CREATE_FILE_ID,
            EXCEL_READ_FILE_ID,
            EXCEL_SESSION_CREATE_ID,
            EXCEL_SESSION_READ_RANGE_ID,
            EXCEL_SESSION_CLOSE_ID,
            PDF_EXTRACT_ID,
            PDF_SPLIT_ID,
            PDF_MERGE_ID,
            "text.replace",
            "text.sanitize_filename",
            "text.split",
            "text.trim",
            DATE_ADD_ID,
            "date.boundary",
            "date.parse",
            DATE_FORMAT_ID,
            FORMAT_ID,
            FORMAT_ID,
            REGEX_ID,
            "text.case",
            "text.length",
            "text.compare",
            "text.join",
            "text.substring",
            "text.index_of",
            "text.repeat",
            "text.pad",
            "text.count",
            "date.difference",
            lensweft_catalog::DATE_NOW_ID,
            "date.compare",
            "date.weekday",
            "date.components",
            SET_VARIABLE_ID,
            SET_VARIABLE_ID,
            SET_VARIABLE_ID,
            "boolean.and",
            "boolean.not",
            "boolean.or",
            "number.add",
            "number.compare",
            "number.divide",
            "number.multiply",
            "number.subtract",
            "number.remainder",
            "number.abs",
            "number.min",
            "number.max",
            "number.negate",
            "number.clamp",
            "list.length",
            "list.get",
            "list.contains",
            "list.slice",
            "list.reverse",
            lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
            lensweft_catalog::SCRIPT_PYTHON_ID,
            "data.join",
            lensweft_catalog::HTTP_REQUEST_ID,
            lensweft_catalog::HTTP_REQUEST_ID,
            "data.map_columns",
            "data.lookup",
            "data.parse_json",
            EXTRACT_JSON_ID,
            EXTRACT_JSON_ID,
            IF_ID,
            LOOP_ID,
            TRY_ID,
            "control.stop",
            "control.break",
            "control.continue",
            CLIPBOARD_READ_ID,
            CLIPBOARD_WRITE_ID,
        ];
        assert_eq!(ENTRIES.each_ref().map(|entry| entry.id), ids);
        for entry in ENTRIES.iter() {
            if entry.is_control() {
                // A control row: the contract lists it as control flow, not as an action.
                let control = resolve(entry.id, None).unwrap();
                assert_eq!(control.id, entry.id);
                assert!(!matches!(control.kind, Kind::Action(_)));
                assert!(entry.can_insert() && !entry.uses_binding_form());
                assert_eq!(entry.fields().count(), 0);
                continue;
            }
            let canonical = resolve(entry.id, Some(entry.version)).unwrap();
            let Kind::Action(action) = &canonical.kind else {
                panic!("expected action {}", entry.id);
            };
            let approved_version = match entry.id {
                SYSTEM_CONFIRM_ID => SYSTEM_CONFIRM_AUTHORING_VERSION,
                SYSTEM_REQUEST_INPUT_ID => SYSTEM_REQUEST_INPUT_VERSION,
                SYSTEM_WAIT_ID => SYSTEM_WAIT_MILLISECONDS_VERSION,
                FILE_RENAME_ID => FILE_RENAME_AUTHORING_VERSION,
                EXTRACT_JSON_ID | SET_VARIABLE_ID if entry.version == 2 => 2,
                SET_VARIABLE_ID if entry.version == 3 => 3,
                "data.join" => lensweft_catalog::COMPARE_VERSION,
                lensweft_catalog::HTTP_REQUEST_ID
                    if entry.version == lensweft_catalog::HTTP_TABLE_VERSION =>
                {
                    lensweft_catalog::HTTP_TABLE_VERSION
                }
                lensweft_catalog::HTTP_REQUEST_ID => lensweft_catalog::HTTP_GET_VERSION,
                FORMAT_ID if entry.version == 2 => 2,
                lensweft_catalog::DATE_NOW_ID => 2,
                lensweft_catalog::SCRIPT_JAVASCRIPT_ID => {
                    lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION
                }
                lensweft_catalog::SCRIPT_PYTHON_ID => {
                    lensweft_catalog::SCRIPT_PYTHON_AUTHORING_VERSION
                }
                _ => 1,
            };
            assert_eq!((canonical.id, action.version), (entry.id, approved_version));
            assert_eq!(entry.version, approved_version);
            // Keep directed expectations independent of the projection.
            let expected: &[Key] = match entry.id {
                BROWSER_LAUNCH_ID => &[Input("profile"), Input("headless"), Output("session")],
                "browser.navigate" => &[Input("session"), Input("url")],
                BROWSER_WAIT_ID => &[
                    Input("session"),
                    Input("target"),
                    Input("timeout"),
                    Input("condition"),
                    Input("expected"),
                    Input("stable_ms"),
                ],
                BROWSER_GET_TEXT_ID => &[Input("session"), Input("target"), Output("text")],
                BROWSER_EXTRACT_TABLE_ID => &[Input("session"), Input("target"), Output("table")],
                BROWSER_CLOSE_ID => &[Input("session")],
                "browser.back" | "browser.forward" | "browser.reload" => &[Input("session")],
                "file.checksum" => &[Input("path"), Output("sha256")],
                "file.exists" => &[Input("path"), Output("exists")],
                FILE_INFO_ID => &[Input("path"), Output("info")],
                PDF_MERGE_ID => &[
                    Input("files"),
                    Input("path"),
                    Input("collision"),
                    Output("file"),
                ],
                FILE_WRITE_TEXT_ID => &[
                    Input("path"),
                    Input("text"),
                    Input("collision"),
                    Input("encoding"),
                    Output("file"),
                ],
                FILE_COPY_ID | FILE_MOVE_ID => &[
                    Input("source"),
                    Input("destination"),
                    Input("collision"),
                    Output("file"),
                ],
                FILE_UNZIP_ID => &[
                    Input("source"),
                    Input("destination"),
                    Input("collision"),
                    Output("files"),
                ],
                FILE_MKDIR_ID => &[Input("folder"), Output("folder")],
                FILE_LIST_ID => &[Input("folder"), Input("pattern"), Output("files")],
                ZIP_ID => &[
                    Input("files"),
                    Input("destination"),
                    Input("collision"),
                    Output("file"),
                ],
                FILE_RENAME_ID => &[
                    Input("source"),
                    Input("name"),
                    Input("collision"),
                    Output("file"),
                ],
                "file.read_text" => &[Input("path"), Input("encoding"), Output("text")],
                "csv.read" => {
                    assert_eq!(action.fields.len(), 5);
                    let schema = &action.fields[3];
                    assert_eq!(
                        (schema.key, &schema.role, &schema.ty, schema.required),
                        ("schema", &Role::Input, &FieldType::JSON, false)
                    );
                    assert_eq!(action.fields[4].ty, FieldType::DataTable);
                    &[
                        Input("path"),
                        Input("delimiter"),
                        Input("encoding"),
                        Output("table"),
                    ]
                }
                EXCEL_CREATE_FILE_ID => &[
                    Input("table"),
                    Input("path"),
                    Input("sheet"),
                    Input("collision"),
                    Output("file"),
                ],
                EXCEL_READ_FILE_ID => &[
                    Input("path"),
                    Input("sheet"),
                    Input("range"),
                    Output("table"),
                ],
                EXCEL_SESSION_CREATE_ID => &[Output("session")],
                EXCEL_SESSION_READ_RANGE_ID => {
                    assert_eq!(action.fields[0].role, Role::VariableInput);
                    &[
                        Input("session"),
                        Input("sheet"),
                        Input("range"),
                        Output("table"),
                    ]
                }
                EXCEL_SESSION_CLOSE_ID => {
                    assert_eq!(action.fields[0].role, Role::VariableInput);
                    &[Input("session"), Input("save")]
                }
                CSV_WRITE_ID => {
                    assert_eq!(action.fields.len(), 5);
                    let delimiter = &action.fields[3];
                    assert_eq!(
                        (
                            delimiter.key,
                            &delimiter.role,
                            &delimiter.ty,
                            delimiter.required
                        ),
                        ("delimiter", &Role::Input, &FieldType::Text, false)
                    );
                    &[
                        Input("table"),
                        Input("path"),
                        Input("collision"),
                        Output("file"),
                    ]
                }
                PDF_EXTRACT_ID => &[
                    Input("path"),
                    Input("pages"),
                    Input("destination"),
                    Input("collision"),
                    Output("file"),
                ],
                PDF_SPLIT_ID => &[
                    Input("path"),
                    Input("pages"),
                    Input("folder"),
                    Input("collision"),
                    Output("files"),
                ],
                DATE_ADD_ID => {
                    let [value, amount, unit, date] = date_add_v1_fields().unwrap();
                    assert_eq!(
                        (&value.ty, &amount.ty, &unit.ty, &date.ty),
                        (
                            &FieldType::Date,
                            &FieldType::Integer,
                            &FieldType::Text,
                            &FieldType::Date
                        )
                    );
                    &[
                        Input("value"),
                        Input("amount"),
                        Input("unit"),
                        Output("date"),
                    ]
                }
                "date.boundary" => {
                    assert_eq!(action.fields[0].ty, FieldType::Date);
                    assert_eq!(
                        action.fields[1].choices,
                        Choices::Known(&["start_of_month", "end_of_month"])
                    );
                    assert_eq!(action.fields[2].ty, FieldType::Date);
                    &[Input("value"), Input("which"), Output("date")]
                }
                "date.parse" => {
                    assert!(!action.fields[2].required);
                    assert_eq!(action.fields[3].ty, FieldType::Date);
                    &[
                        Input("text"),
                        Input("format"),
                        Input("timezone"),
                        Output("date"),
                    ]
                }
                DATE_FORMAT_ID => {
                    let [value, _, locale, _] = date_format_v1_fields().unwrap();
                    assert_eq!(value.ty, FieldType::Any);
                    assert!(!locale.required);
                    &[
                        Input("value"),
                        Input("format"),
                        Input("locale"),
                        Output("text"),
                    ]
                }
                lensweft_catalog::SCRIPT_JAVASCRIPT_ID | lensweft_catalog::SCRIPT_PYTHON_ID => {
                    &[Input("script"), Output("results")]
                }
                FORMAT_ID if entry.version == 2 => &[Input("pieces"), Output("text")],
                FORMAT_ID => &[Input("template"), Input("values"), Output("text")],
                REGEX_ID => &[Input("text"), Input("pattern"), Output("matches")],
                lensweft_catalog::HTTP_REQUEST_ID
                    if entry.version == lensweft_catalog::HTTP_TABLE_VERSION =>
                {
                    &[
                        Input("host"),
                        Input("path"),
                        Input("connection"),
                        Input("timeout"),
                        Input("projection"),
                        Output("table"),
                    ]
                }
                lensweft_catalog::HTTP_REQUEST_ID => &[
                    Input("host"),
                    Input("path"),
                    Input("connection"),
                    Input("timeout"),
                    Output("text"),
                ],
                "data.join" => &[
                    Input("left"),
                    Input("right"),
                    Input("options"),
                    Output("table"),
                ],
                "data.map_columns" => &[Input("table"), Input("mapping"), Output("table")],
                "data.lookup" => &[Input("table"), Input("key"), Output("record")],
                "data.parse_json" => &[Input("text"), Output("value")],
                SET_VARIABLE_ID if entry.version == 3 => &[Input("formula"), Output("value")],
                SET_VARIABLE_ID => &[Input("value"), Output("value")],
                CLIPBOARD_READ_ID => &[Output("text")],
                CLIPBOARD_WRITE_ID => &[Input("text")],
                EXTRACT_JSON_ID => &[Input("value"), Input("path"), Output("value")],
                BUSINESS_ID => &[Input("code"), Input("message")],
                ENVIRONMENT_ID => &[Input("name"), Output("value")],
                NOTIFY_ID => &[Input("title"), Input("message")],
                SYSTEM_CONFIRM_ID => &[Input("message"), Input("timeout"), Output("approved")],
                SYSTEM_REQUEST_INPUT_ID => &[Input("schema"), Input("timeout"), Output("values")],
                SYSTEM_WAIT_ID => {
                    assert_eq!(action.fields[0].ty, FieldType::Duration);
                    assert!(action.fields[0].required && entry.wait_v2_insert());
                    &[Input("duration")]
                }
                SYSTEM_SESSION_ID => &[Output("state")],
                lensweft_catalog::DATE_NOW_ID => &[Output("date")],
                SYSTEM_CHOOSE_FOLDER_ID => &[Output("folder")],
                SYSTEM_CHOOSE_FILE_ID => &[Input("filter"), Output("file")],
                // Other Wait, Log and Text have separate field tests.
                _ => &[],
            };
            if !expected.is_empty() {
                assert_eq!(keys(entry), expected, "{}", entry.id);
            }
            assert_eq!(
                entry.can_insert(),
                matches!(
                    entry.id,
                    "system.log"
                        | lensweft_catalog::SCRIPT_JAVASCRIPT_ID
                        | lensweft_catalog::SCRIPT_PYTHON_ID
                        | lensweft_catalog::HTTP_REQUEST_ID
                        | "text.case"
                        | "text.length"
                        | "text.compare"
                        | "text.join"
                        | "text.substring"
                        | "text.index_of"
                        | "text.repeat"
                        | "text.pad"
                        | "text.count"
                        | "date.difference"
                        | lensweft_catalog::DATE_NOW_ID
                        | "date.compare"
                        | "date.weekday"
                        | "date.components"
                        | "boolean.and"
                        | "boolean.not"
                        | "boolean.or"
                        | "number.add"
                        | "number.compare"
                        | "number.divide"
                        | "number.multiply"
                        | "number.subtract"
                        | "number.remainder"
                        | "number.abs"
                        | "number.min"
                        | "number.max"
                        | "number.negate"
                        | "number.clamp"
                        | "list.length"
                        | "list.get"
                        | "list.contains"
                        | "list.slice"
                        | "list.reverse"
                        | "file.exists"
                        | FILE_INFO_ID
                        | "file.checksum"
                        | "file.read_text"
                        | "csv.read"
                        | CSV_WRITE_ID
                        | EXCEL_CREATE_FILE_ID
                        | EXCEL_READ_FILE_ID
                        | EXCEL_SESSION_CREATE_ID
                        | EXCEL_SESSION_READ_RANGE_ID
                        | EXCEL_SESSION_CLOSE_ID
                        | FILE_COPY_ID
                        | FILE_MOVE_ID
                        | FILE_MKDIR_ID
                        | FILE_LIST_ID
                        | FILE_UNZIP_ID
                        | "text.replace"
                        | "text.sanitize_filename"
                        | "text.split"
                        | "text.trim"
                        | DATE_ADD_ID
                        | "date.boundary"
                        | "date.parse"
                        | DATE_FORMAT_ID
                        | "data.join"
                        | "data.map_columns"
                        | "data.lookup"
                        | "data.parse_json"
                        | EXTRACT_JSON_ID
                        | FILE_WRITE_TEXT_ID
                        | BUSINESS_ID
                        | SET_VARIABLE_ID
                        | CLIPBOARD_READ_ID
                        | CLIPBOARD_WRITE_ID
                        | ENVIRONMENT_ID
                        | NOTIFY_ID
                        | SYSTEM_CONFIRM_ID
                        | SYSTEM_WAIT_ID
                        | SYSTEM_SESSION_ID
                        | SYSTEM_CHOOSE_FILE_ID
                        | SYSTEM_CHOOSE_FOLDER_ID
                        | SYSTEM_REQUEST_INPUT_ID
                        | BROWSER_LAUNCH_ID
                        | BROWSER_NAVIGATE_ID
                        | BROWSER_WAIT_ID
                        | BROWSER_GET_TEXT_ID
                        | BROWSER_EXTRACT_TABLE_ID
                        | BROWSER_CLOSE_ID
                        | FILE_RENAME_ID
                        | ZIP_ID
                        | PDF_MERGE_ID
                        | PDF_EXTRACT_ID
                        | PDF_SPLIT_ID
                        | FORMAT_ID
                        | REGEX_ID
                )
            );
            if entry.id == "system.log" {
                let message = &action.fields[0];
                assert_eq!(message.role, Role::Input);
                assert_eq!(message.ty, FieldType::Text);
                assert!(message.required);
            }
        }
    }

    #[test]
    fn compare_tables_search_finds_the_native_form() {
        let entry = registered_entry("data.join", lensweft_catalog::COMPARE_VERSION).unwrap();
        assert!(entry.can_insert() && !entry.uses_binding_form());
        for (locale, words) in [
            (Locale::En, ["compare", "reconcile", "differences", "match"]),
            (
                Locale::Vi,
                ["so sánh", "đối soát", "chênh lệch", "data.join@3"],
            ),
        ] {
            let filter = Filter {
                locale,
                group: Some(Group::Data),
            };
            for query in words {
                assert!(
                    filter
                        .results(query)
                        .iter()
                        .any(|found| std::ptr::eq(*found, entry)),
                    "{query}"
                );
            }
        }
    }

    #[test]
    fn parse_json_insert_offer_never_enters_generic_existing_properties() {
        use lensweft_editor::{Bindings, Id, Input};
        let entry = Filter::default().results("data.parse_json")[0];
        assert!(entry.factory_insert_only() && entry.uses_binding_form() && entry.can_insert());
        assert!(
            !Entry {
                version: 2,
                ..*entry
            }
            .factory_insert_only()
        );
        let parsed = Action::catalog(
            "data.parse_json",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text("{ private draft".into()))].into(),
                outputs: [("value".into(), Id::new("json_target").unwrap())].into(),
            },
        )
        .unwrap();
        // This is the shared generic Properties/Debugger/Lens boundary, not just a caption.
        assert!(binding_entry(&parsed).is_none());
        for (query, locale, title, destination) in [
            ("Parse JSON", Locale::En, "Parse JSON", "JSON destination"),
            ("phan tich json", Locale::Vi, "Phân tích JSON", "Đích JSON"),
        ] {
            let found = Filter {
                locale,
                group: Some(Group::Data),
            }
            .results(query);
            assert_eq!(found.len(), 1);
            assert!(std::ptr::eq(found[0], entry));
            assert_eq!(locale.label(entry.title), title);
            let output = entry.fields().find(|row| row.role == Role::Output).unwrap();
            assert_eq!(locale.label(binding_label(output).unwrap()), destination);
        }
        let extract = Filter::default().results(EXTRACT_JSON_ID);
        assert!(matches!(extract.as_slice(), [legacy, pointer]
            if legacy.extract_json_insert() && pointer.version == 2 && pointer.typed_pure_form()));
        for version in [1, 2] {
            let exact = Filter::default().results(&format!("{EXTRACT_JSON_ID}@{version}"));
            assert!(
                matches!(exact.as_slice(), [entry] if entry.version == version && entry.can_insert())
            );
        }
        assert!(!std::ptr::eq(extract[0], entry));
    }

    // Pinned independently to the original R3 action catalog, never generated
    // from the descriptors that populate the form.
    fn text_contract<'a>(id: &str, version: u32, fields: impl Iterator<Item = &'a Field>) -> bool {
        let expected: &[Key] = match (id, version) {
            ("text.format", 1) => &[Input("template"), Input("values"), Output("text")],
            ("text.format", 2) => &[Input("pieces"), Output("text")],
            ("text.regex", 1) => &[Input("text"), Input("pattern"), Output("matches")],
            ("text.replace", 1) => &[Input("text"), Input("from"), Input("to"), Output("text")],
            ("text.sanitize_filename", 1) => &[Input("text"), Output("name")],
            ("text.split", 1) => &[Input("text"), Input("delimiter"), Output("parts")],
            ("text.trim", 1) => &[Input("text"), Output("text")],
            ("text.case", 1) => &[Input("text"), Input("mode"), Output("text")],
            ("text.length", 1) => &[Input("text"), Input("unit"), Output("length")],
            ("text.compare", 1) => &[
                Input("left"),
                Input("right"),
                Input("operator"),
                Output("result"),
            ],
            ("text.join", 1) => &[Input("parts"), Input("delimiter"), Output("text")],
            ("text.substring", 1) => &[
                Input("text"),
                Input("start"),
                Input("count"),
                Output("text"),
            ],
            ("text.index_of", 1) => &[Input("text"), Input("needle"), Output("index")],
            ("text.repeat", 1) => &[Input("text"), Input("count"), Output("text")],
            ("text.pad", 1) => &[
                Input("text"),
                Input("width"),
                Input("pad"),
                Input("side"),
                Output("text"),
            ],
            ("text.count", 1) => &[Input("text"), Input("needle"), Output("count")],
            _ => return false,
        };
        fields
            .map(|f| match f.role {
                Role::VariableInput if id == "text.join" && f.key == "parts" => {
                    (Input(f.key), &f.ty, f.required, &f.choices)
                }
                Role::Input if id != "text.join" || f.key != "parts" => {
                    (Input(f.key), &f.ty, f.required, &f.choices)
                }
                Role::Output => (Output(f.key), &f.ty, f.required, &f.choices),
                _ => panic!("unexpected role"),
            })
            .eq(expected.iter().map(|&key| {
                let ty = match (id, key) {
                    ("text.format", Input("values")) => &FieldType::Record,
                    ("text.format", Input("pieces")) => &FieldType::JSON,
                    ("text.join", Input("parts")) => &FieldType::List,
                    ("text.compare", Output("result")) => &FieldType::Boolean,
                    (
                        _,
                        Input("start" | "count" | "width") | Output("index" | "length" | "count"),
                    ) => &FieldType::Integer,
                    ("text.regex", Output("matches")) | ("text.split", Output("parts")) => {
                        &FieldType::List
                    }
                    _ => &FieldType::Text,
                };
                let choices = match key {
                    Input("mode") => &Choices::Known(&["upper", "lower"]),
                    Input("unit") => &Choices::Known(&["unicode_scalar"]),
                    Input("operator") => {
                        &Choices::Known(&["eq", "ne", "contains", "starts_with", "ends_with"])
                    }
                    Input("side") => &Choices::Known(&["left", "right"]),
                    _ => &Choices::Unspecified,
                };
                (key, ty, true, choices)
            }))
    }

    #[test]
    fn directed_text_contract_rejects_same_type_rename() {
        for entry in ENTRIES.iter().filter(|e| e.id.starts_with("text.")) {
            assert!(
                text_contract(entry.id, entry.version, entry.fields()),
                "directed Text contract drift: {} v{}",
                entry.id,
                entry.version
            );
            assert!(!text_contract(entry.id, entry.version + 1, entry.fields()));
        }
        let replace = Filter::default().results("text.replace")[0];
        let needle = Field {
            key: "needle",
            role: Role::Input,
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        };
        let mut fields: Vec<_> = replace.fields().collect();
        fields[1] = &needle;
        assert!(fields.iter().all(|field| field.ty == FieldType::Text));
        assert!(!text_contract(
            replace.id,
            replace.version,
            fields.into_iter()
        ));
    }

    #[test]
    fn log_rejects_drift_before_dispatch() {
        for (role, key) in [(Role::Output, "message"), (Role::Input, "other")] {
            let field = Field {
                role,
                key,
                ty: FieldType::Text,
                required: true,
                choices: Choices::Unspecified,
            };
            assert!(!Entry::log_fields(std::iter::once(&field)));
        }
        for entry in [
            Entry { version: 2, ..LOG },
            Entry {
                id: "browser.wait",
                ..LOG
            },
        ] {
            assert!(entry.bind("value").is_err());
        }
    }
}
