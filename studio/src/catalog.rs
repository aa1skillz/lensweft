// Bounded projections of R3 action-taxonomy and R3.1 action fields.
// Display strings never identify a command or a field.
use lensweft_editor::Action;

include!(concat!(env!("OUT_DIR"), "/log_metadata.rs"));

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Vi,
}

impl Locale {
    pub fn label(self, [en, vi]: Labels) -> &'static str {
        match self {
            Self::En => en,
            Self::Vi => vi,
        }
    }
}

type Labels = [&'static str; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    System,
    Desktop,
    Browser,
    File,
    Excel,
}

impl Group {
    pub fn labels(self) -> Labels {
        match self {
            Self::System => ["System & interaction", "Hệ thống và tương tác"],
            Self::Desktop => ["Desktop automation", "Tự động hóa desktop"],
            Self::Excel => ["Excel & CSV", "Excel và CSV"],
            Self::File => ["Files & folders", "Tệp và thư mục"],
            Self::Browser => ["Browser automation", "Tự động hóa trình duyệt"],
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
        self.locale.label(
            self.group
                .map(Group::labels)
                .unwrap_or(["All groups", "Tất cả nhóm"]),
        )
    }

    pub fn next_group(&mut self) {
        self.group = match self.group {
            None => Some(Group::System),
            Some(Group::System) => Some(Group::Desktop),
            Some(Group::Desktop) => Some(Group::Browser),
            Some(Group::Browser) => Some(Group::File),
            Some(Group::File) => Some(Group::Excel),
            Some(Group::Excel) => None,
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

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Field {
    Input(&'static str),
    Output(&'static str),
}

pub struct Entry {
    pub id: &'static str,
    pub version: u32,
    pub fields: &'static [Field],
    pub title: Labels,
    pub group: Group,
    terms: &'static [&'static str],
    path: &'static str,
}

use Field::{Input, Output};

pub const LOG: Entry = Entry {
    id: LOG_ID,
    version: LOG_VERSION,
    fields: &[Input("message")],
    title: [LOG_NAME, LOG_VI],
    group: Group::System,
    terms: LOG_SEARCH_TERMS,
    path: "Files & system system",
};

const WAIT_HINT: &str = "Wait for an explicit supported condition within one shared action deadline. Chờ điều kiện được hỗ trợ trong ngân sách thời gian chung của hành động.";
const NAVIGATION: Entry = Entry {
    id: "browser.navigate",
    version: 1,
    group: Group::Browser,
    title: ["Navigate to URL", "Đi đến URL"],
    path: "Applications browser Navigation",
    terms: &["Origin/redirect policy; bounded load"],
    fields: &[Input("session"), Input("url")],
};

fn file_entry(id: &'static str, fields: &'static [Field]) -> Entry {
    let canonical = lensweft_catalog::resolve(id, Some(1)).expect("built-in file action");
    Entry {
        id: canonical.id,
        version: 1,
        fields,
        title: [canonical.title.en, canonical.title.vi],
        group: Group::File,
        terms: canonical.aliases,
        path: "Files & system file",
    }
}

static ENTRIES: std::sync::LazyLock<[Entry; 11]> = std::sync::LazyLock::new(|| {
    [
        LOG,
        Entry {
            id: "desktop.wait",
            version: 1,
            group: Group::Desktop,
            title: ["Wait for UI element", "Chờ đối tượng UI"],
            path: "Applications desktop UI elements & applications",
            terms: &[
                "Wait for element",
                "wait for window element",
                "chờ giao diện",
                WAIT_HINT,
            ],
            fields: &[
                Input("target"),
                Input("timeout"),
                Output("exists"),
                Input("condition"),
                Input("expected"),
                Input("stable_ms"),
            ],
        },
        Entry {
            id: "browser.wait",
            version: 1,
            group: Group::Browser,
            title: ["Wait for web element", "Chờ đối tượng web"],
            path: "Applications browser wait_extract Wait & extract",
            terms: &[
                "Wait for element",
                "wait until visible",
                "chờ trang web",
                WAIT_HINT,
            ],
            fields: &[
                Input("session"),
                Input("target"),
                Input("timeout"),
                Input("condition"),
                Input("expected"),
                Input("stable_ms"),
            ],
        },
        NAVIGATION,
        Entry {
            id: "browser.back",
            title: ["Go back", "Quay lại trang"],
            terms: &["Verify navigation"],
            fields: &[Input("session")],
            ..NAVIGATION
        },
        Entry {
            id: "browser.forward",
            title: ["Go forward", "Tiến tới trang"],
            terms: &["Verify navigation"],
            fields: &[Input("session")],
            ..NAVIGATION
        },
        Entry {
            id: "browser.reload",
            title: ["Reload page", "Tải lại trang"],
            terms: &["Warn if form resubmission"],
            fields: &[Input("session")],
            ..NAVIGATION
        },
        file_entry("file.checksum", &[Input("path"), Output("sha256")]),
        file_entry(
            "file.read_text",
            &[Input("path"), Input("encoding"), Output("text")],
        ),
        file_entry("file.exists", &[Input("path"), Output("exists")]),
        Entry {
            group: Group::Excel,
            path: "Applications Excel CSV",
            ..file_entry(
                "csv.read",
                &[
                    Input("path"),
                    Input("delimiter"),
                    Input("encoding"),
                    Output("table"),
                ],
            )
        },
    ]
});

pub fn file_action(action: &Action) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| {
        entry.uses_file_form() && (entry.id, entry.version) == (action.id(), action.version())
    })
}

impl Entry {
    pub fn uses_file_form(&self) -> bool {
        matches!(self.group, Group::File | Group::Excel) && self.can_insert()
    }

    fn matches(&self, query: &str) -> bool {
        let path = fold_search(&format!("{} {}", self.path, self.group.labels().join(" ")));
        if query.contains('/') {
            let parts = query.replace('/', " ");
            if parts.trim().is_empty() {
                return false;
            }
            if parts.split_whitespace().all(|term| path.contains(term)) {
                return true;
            }
            // A literal slash can also be part of a hint (e.g. Origin/redirect).
        }
        let index = fold_search(&format!(
            "{} {} {} {}",
            self.id,
            self.title.join(" "),
            path,
            self.terms.join(" ")
        ));
        query.split_whitespace().all(|term| index.contains(term))
    }

    pub fn can_insert(&self) -> bool {
        matches!(
            (self.id, self.version, self.fields),
            (LOG_ID, LOG_VERSION, [Input("message")])
                | (
                    "csv.read",
                    1,
                    [
                        Input("path"),
                        Input("delimiter"),
                        Input("encoding"),
                        Output("table")
                    ]
                )
                | ("file.exists", 1, [Input("path"), Output("exists")])
                | ("file.checksum", 1, [Input("path"), Output("sha256")])
                | (
                    "file.read_text",
                    1,
                    [Input("path"), Input("encoding"), Output("text")]
                )
        )
    }

    pub fn bind(&self, value: &str) -> Result<Action, &'static str> {
        if self.group != Group::System || !self.can_insert() {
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
            assert_eq!(log.fields, &[Input("message")]);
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
                desktop.fields,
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
                web.fields,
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
                    locale.label(["Read CSV", "Đọc CSV"])
                );
            }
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
                    assert_eq!(locale.label(entry.title), locale.label(title));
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
    fn studio_projections_match_catalog_contracts() {
        use lensweft_catalog::{FieldType, Kind, Role, resolve};

        let ids = [
            "system.log",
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
        ];
        assert_eq!(ENTRIES.each_ref().map(|entry| entry.id), ids);
        for entry in ENTRIES.iter() {
            let canonical = resolve(entry.id, Some(entry.version)).unwrap();
            let Kind::Action(action) = &canonical.kind else {
                panic!("expected action {}", entry.id);
            };
            assert_eq!((canonical.id, action.version), (entry.id, 1));
            let fields: Vec<_> = action
                .fields
                .iter()
                .map(|field| match field.role {
                    Role::Output => Output(field.key),
                    Role::Input | Role::VariableInput | Role::CredentialInput => Input(field.key),
                })
                .collect();
            if entry.id == "csv.read" {
                // #79 leaves the optional JSON schema outside editable bindings.
                assert_eq!(
                    fields,
                    [
                        Input("path"),
                        Input("delimiter"),
                        Input("encoding"),
                        Input("schema"),
                        Output("table")
                    ]
                );
                assert_eq!(action.fields[3].ty, FieldType::JSON);
                assert!(!action.fields[3].required);
                assert_eq!(action.fields[4].ty, FieldType::DataTable);
                assert_eq!(entry.fields, [fields[0], fields[1], fields[2], fields[4]]);
            } else {
                assert_eq!(entry.fields, fields, "{}", entry.id);
            }
            assert_eq!(
                entry.can_insert(),
                matches!(
                    entry.id,
                    "system.log" | "file.exists" | "file.checksum" | "file.read_text" | "csv.read"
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
    fn log_rejects_drift_before_dispatch() {
        for entry in [
            Entry { version: 2, ..LOG },
            Entry {
                fields: &[Output("message")],
                ..LOG
            },
            Entry {
                fields: &[Input("other")],
                ..LOG
            },
            Entry {
                id: "browser.wait",
                ..LOG
            },
        ] {
            assert!(entry.bind("value").is_err());
        }
    }
}
