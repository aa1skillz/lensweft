// Bounded projections of R3 action-taxonomy and R3.1 action fields.
// Display strings never identify a command or a field.
use lensweft_catalog::{Choices, Effect, Field, FieldType, Kind, MonthBoundary, Role, resolve};
use lensweft_editor::Action;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    System,
    Desktop,
    Browser,
    File,
    Excel,
    Text,
    Data,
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
            Self::Excel => Msg::GroupExcel,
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
            Some(Group::Excel) => Some(Group::Text),
            Some(Group::Text) => Some(Group::Data),
            Some(Group::Data) => None,
        }
    }

    pub fn results(&self, query: &str) -> Vec<&'static Entry> {
        let query = fold_search(query);
        ENTRIES
            .iter()
            .filter(|entry| {
                self.group.is_none_or(|group| group == entry.group) && entry.matches(&query)
            })
            .collect()
    }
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

const WAIT_HINT: &str = "Wait for an explicit supported condition within one shared action deadline. Chờ điều kiện được hỗ trợ trong ngân sách thời gian chung của hành động.";
const NAVIGATION: Entry = Entry {
    id: "browser.navigate",
    version: 1,
    group: Group::Browser,
    title: Msg::NavigateUrl,
    path: "Applications browser Navigation",
    terms: &["Origin/redirect policy; bounded load"],
    binding_form: false,
};

pub(crate) const BUSINESS_ID: &str = "queue.raise_business";
pub(crate) const ENVIRONMENT_ID: &str = "system.environment";

// Only these explicit registrations opt into the binding form. A catalog
// descriptor alone never enables editing or execution.
fn form_entry(id: &'static str, group: Group) -> Entry {
    let canonical = resolve(id, Some(1)).expect("built-in v1 action");
    Entry {
        id: canonical.id,
        version: 1,
        binding_form: true,
        title: Msg::Source(canonical.title.en, canonical.title.vi),
        group,
        terms: canonical.aliases,
        path: match group {
            Group::System if id == BUSINESS_ID => "Logic & data Work queues Business exception",
            Group::System if id == ENVIRONMENT_ID => "Files & system system",
            Group::File => "Files & system file",
            Group::Excel => "Applications Excel CSV",
            Group::Text if matches!(id, "date.boundary" | "date.parse") => {
                "Logic & data Text & date/time Date & time"
            }
            Group::Text => "Logic & data text",
            Group::Data => "Logic & data data Data tables & JSON",
            _ => unreachable!(),
        },
    }
}

static ENTRIES: std::sync::LazyLock<[Entry; 21]> = std::sync::LazyLock::new(|| {
    [
        LOG,
        form_entry(BUSINESS_ID, Group::System),
        form_entry(ENVIRONMENT_ID, Group::System),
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
        Entry {
            id: "browser.wait",
            version: 1,
            group: Group::Browser,
            title: Msg::WaitBrowser,
            path: "Applications browser wait_extract Wait & extract",
            terms: &[
                "Wait for element",
                "wait until visible",
                "chờ trang web",
                WAIT_HINT,
            ],
            binding_form: false,
        },
        NAVIGATION,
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
        form_entry("file.checksum", Group::File),
        form_entry("file.read_text", Group::File),
        form_entry("file.exists", Group::File),
        form_entry("csv.read", Group::Excel),
        form_entry("text.replace", Group::Text),
        form_entry("text.sanitize_filename", Group::Text),
        form_entry("text.split", Group::Text),
        form_entry("text.trim", Group::Text),
        form_entry("date.boundary", Group::Text),
        form_entry("date.parse", Group::Text),
        form_entry("data.lookup", Group::Data),
        form_entry("data.parse_json", Group::Data),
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
pub fn binding_label(field: &Field) -> Option<Msg> {
    use FieldType::{Boolean, DataTable, Date, FilePath, JSON, List, Record, Text};
    use Role::{Input, Output};
    if month_boundary_field(field) {
        return Some(Msg::Source("Month boundary", "Mốc trong tháng"));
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
        (Output, "record", Record, true) => Msg::Source("Record", "Bản ghi"),
        (Output, "sha256", Text, true) => Msg::FieldSha256,
        (Output, "text", Text, true) => Msg::FieldText,
        (Output, "name", Text, true) => Msg::FieldFilename,
        (Output, "parts", List, true) => Msg::FieldParts,
        (Output, "value", JSON, true) => Msg::Source("JSON destination", "Đích JSON"),
        _ => return None,
    })
}

pub fn binding_entry(action: &Action) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| {
        (entry.id, entry.version) == (action.id(), action.version())
            && entry.uses_binding_form()
            && !entry.factory_insert_only()
    })
}

impl Entry {
    pub fn fields(&self) -> impl Iterator<Item = &'static Field> {
        let fields = match resolve(self.id, Some(self.version)).map(|e| &e.kind) {
            Ok(Kind::Action(action)) => action.fields,
            _ => &[],
        };
        fields.iter().filter(|f| {
            // #79 leaves only the optional CSV JSON schema outside the form.
            !matches!(
                (self.id, self.version, &f.role, f.key, &f.ty, f.required),
                ("csv.read", 1, Role::Input, "schema", FieldType::JSON, false)
            )
        })
    }

    /// This offered form is for initial insertion only; extant steps keep their
    /// dedicated masked Properties. Do not widen modes based on a lookalike row.
    pub fn factory_insert_only(&self) -> bool {
        if !self.binding_form || self.version != 1 {
            return false;
        }
        if self.id == "date.parse" {
            return self.group == Group::Text && date_parse_v1_fields().is_some();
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

    pub fn uses_binding_form(&self) -> bool {
        if matches!(
            self.id,
            "data.parse_json" | "date.parse" | BUSINESS_ID | ENVIRONMENT_ID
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

    fn matches(&self, query: &str) -> bool {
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
        let index = fold_search(&format!(
            "{} {} {} {}",
            self.id,
            self.title.search_text(),
            path,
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

    pub fn can_insert(&self) -> bool {
        self.uses_binding_form()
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
            assert!(filter.results("wait").is_empty());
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
            assert_eq!(
                filter
                    .results("Applications / Browser automation / Wait & extract")
                    .len(),
                1
            );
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
                    false,
                ),
                ("desktop/Wait for element", "desktop.wait", false),
                ("browser/Wait for element", "browser.wait", false),
                ("Text & date/time / text.trim", "text.trim", true),
                ("Excel và CSV / Đọc CSV", "csv.read", true),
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
            "desktop.wait",
            "browser.wait",
            "browser.navigate",
            "browser.back",
            "browser.forward",
            "browser.reload",
            "file.checksum",
            "file.read_text",
            "file.exists",
            "csv.read",
            "text.replace",
            "text.sanitize_filename",
            "text.split",
            "text.trim",
            "date.boundary",
            "date.parse",
            "data.lookup",
            "data.parse_json",
        ];
        assert_eq!(ENTRIES.each_ref().map(|entry| entry.id), ids);
        for entry in ENTRIES.iter() {
            let canonical = resolve(entry.id, Some(entry.version)).unwrap();
            let Kind::Action(action) = &canonical.kind else {
                panic!("expected action {}", entry.id);
            };
            assert_eq!((canonical.id, action.version), (entry.id, 1));
            // Keep directed expectations independent of the projection.
            let expected: &[Key] = match entry.id {
                "browser.navigate" => &[Input("session"), Input("url")],
                "browser.back" | "browser.forward" | "browser.reload" => &[Input("session")],
                "file.checksum" => &[Input("path"), Output("sha256")],
                "file.exists" => &[Input("path"), Output("exists")],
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
                "data.lookup" => &[Input("table"), Input("key"), Output("record")],
                "data.parse_json" => &[Input("text"), Output("value")],
                BUSINESS_ID => &[Input("code"), Input("message")],
                ENVIRONMENT_ID => &[Input("name"), Output("value")],
                // Wait, Log and Text have separate field tests.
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
                        | "file.exists"
                        | "file.checksum"
                        | "file.read_text"
                        | "csv.read"
                        | "text.replace"
                        | "text.sanitize_filename"
                        | "text.split"
                        | "text.trim"
                        | "date.boundary"
                        | "date.parse"
                        | "data.lookup"
                        | "data.parse_json"
                        | BUSINESS_ID
                        | ENVIRONMENT_ID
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
        assert!(Filter::default().results("data.extract_json").is_empty());
    }

    // Pinned independently to the original R3 action catalog, never generated
    // from the descriptors that populate the form.
    fn text_contract<'a>(id: &str, version: u32, fields: impl Iterator<Item = &'a Field>) -> bool {
        let expected: &[Key] = match (id, version) {
            ("text.replace", 1) => &[Input("text"), Input("from"), Input("to"), Output("text")],
            ("text.sanitize_filename", 1) => &[Input("text"), Output("name")],
            ("text.split", 1) => &[Input("text"), Input("delimiter"), Output("parts")],
            ("text.trim", 1) => &[Input("text"), Output("text")],
            _ => return false,
        };
        fields
            .map(|f| match f.role {
                Role::Input => (Input(f.key), &f.ty, f.required, &f.choices),
                Role::Output => (Output(f.key), &f.ty, f.required, &f.choices),
                _ => panic!("unexpected role"),
            })
            .eq(expected.iter().map(|&key| {
                let ty = match key {
                    Output("parts") => &FieldType::List,
                    _ => &FieldType::Text,
                };
                (key, ty, true, &Choices::Unspecified)
            }))
    }

    #[test]
    fn directed_text_contract_rejects_same_type_rename() {
        for entry in ENTRIES.iter().filter(|e| e.id.starts_with("text.")) {
            assert!(text_contract(entry.id, entry.version, entry.fields()));
            assert!(!text_contract(entry.id, 2, entry.fields()));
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
