//! Studio presentation only: stable keys, offline resources, no workflow data.
//! Language selection belongs to the current window, not process-global state.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Vi,
}

impl Locale {
    pub const ALL: [Self; 2] = [Self::En, Self::Vi];

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Vi => "vi",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Vi => "Tiếng Việt",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|locale| locale.code() == code)
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|&locale| locale == self)
            .expect("registered language")
    }

    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    fn select(self, en: &'static str, vi: &'static str) -> &'static str {
        match self {
            Self::Vi if !vi.is_empty() => vi,
            _ => en,
        }
    }

    // Display counts only. Do not group revision identifiers, line/column
    // coordinates, serialized values, decimal text or user-supplied content.
    pub fn quantity(self, count: usize) -> String {
        self.grouped(&count.to_string())
    }

    /// A whole number with its thousands apart. Anything else, and a code such
    /// as 0001, stays as it is.
    pub fn grouped(self, text: &str) -> String {
        let (sign, digits) = match text.strip_prefix('-') {
            Some(digits) => ("-", digits),
            None => ("", text),
        };
        if digits.len() <= 3
            || digits.starts_with('0')
            || !digits.bytes().all(|digit| digit.is_ascii_digit())
        {
            return text.to_owned();
        }
        let separator = match self {
            Self::En => ',',
            Self::Vi => '.',
        };
        let mut output = String::with_capacity(text.len() + digits.len() / 3);
        output.push_str(sign);
        for (index, digit) in digits.char_indices() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                output.push(separator);
            }
            output.push(digit);
        }
        output
    }

    pub fn path_summary(self, revision: u64, count: usize) -> String {
        // The VI rows deliberately share a form. Keep count=1 aligned with
        // English singular even when a translation explicitly requests fallback.
        let one = count == 1;
        let count = self.quantity(count);
        self.format(if one {
            Pattern::DraftPathOne { revision, count }
        } else {
            Pattern::DraftPathOther { revision, count }
        })
    }
}

// Named fields are compiler-checked against both catalogs; translators can
// reorder fields but cannot change the types or the execution contract.
pub enum Pattern {
    PortableSplitComplete {
        count: usize,
    },
    AboutVersion {
        version: &'static str,
    },
    Saved {
        title: String,
    },
    Opened {
        title: String,
    },
    OpenedReadOnly {
        title: String,
    },
    OpenFailed {
        error: String,
    },
    SaveFailed {
        error: String,
    },
    OpenDialogFailed {
        error: String,
    },
    SaveDialogFailed {
        error: String,
    },
    UnsavedTitle {
        title: String,
    },
    ReadOnlyTitle {
        title: String,
    },
    DocumentState {
        state: &'static str,
        revision: u64,
    },
    StepPosition {
        row: usize,
    },
    BeforeAction {
        title: String,
    },
    AfterAction {
        title: String,
    },
    ReadOnlySchema {
        version: String,
    },
    ReadOnlyUnsupported {
        reason: String,
    },
    CsvPreviewSummary {
        rows: String,
        total_rows: String,
        columns: String,
        total_columns: String,
    },
    CsvStepSummary {
        shown: String,
        rows: String,
        visible: String,
        columns: String,
    },
    DraftPathOne {
        revision: u64,
        count: String,
    },
    DraftPathOther {
        revision: u64,
        count: String,
    },
    DraftProgress {
        revision: u64,
        complete: usize,
        count: usize,
    },
    JsonError {
        line: usize,
        column: usize,
    },
}

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

impl Msg {
    pub(super) fn search_text(self) -> String {
        Locale::ALL.map(|locale| locale.label(self)).join(" ")
    }
}

#[cfg(test)]
#[path = "../locales/compiler.rs"]
mod compiler;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_identity_roundtrip_fallback_and_cycle() {
        assert_eq!(Locale::default(), Locale::En);
        assert_eq!(Locale::from_code("unknown").unwrap_or_default(), Locale::En);
        for locale in Locale::ALL {
            assert_eq!(Locale::from_code(locale.code()), Some(locale));
            assert_eq!(locale.label(Msg::Source("English", "")), "English");
        }
        assert_eq!(
            Locale::En.format(Pattern::StepPosition { row: 2 }),
            "Step 2"
        );
        assert_eq!(
            Locale::Vi.format(Pattern::StepPosition { row: 2 }),
            "Bước 2"
        );
        assert_eq!(Locale::En.next(), Locale::Vi);
        assert_eq!(Locale::Vi.next(), Locale::En);
    }

    #[test]
    fn user_text_is_never_reinterpreted_as_translation_syntax() {
        let title = "Đơn {count} {revision} 💡.lwflow";
        assert_eq!(
            Locale::Vi.format(Pattern::Saved {
                title: title.into()
            }),
            format!("Đã lưu {title}")
        );
        assert_eq!(
            Locale::En.format(Pattern::Saved {
                title: title.into()
            }),
            format!("Saved {title}")
        );
    }

    #[test]
    fn formatting_is_local_only_and_revisions_stay_stable() {
        assert_eq!(Locale::En.quantity(1_234_567), "1,234,567");
        assert_eq!(Locale::Vi.quantity(1_234_567), "1.234.567");
        assert_eq!(Locale::En.grouped("-1234567"), "-1,234,567");
        for same in ["", "-", "999", "0001234", "12.5", "12a45", "1,234"] {
            assert_eq!(Locale::En.grouped(same), same);
        }
        assert_eq!(
            Locale::En.path_summary(1234, 1),
            "Revision 1234  ·  1 step on this path"
        );
        assert_eq!(
            Locale::En.path_summary(1234, 0),
            "Revision 1234  ·  0 steps on this path"
        );
        assert_eq!(
            Locale::Vi.path_summary(1234, 1),
            "Phiên bản 1234  ·  1 bước trên nhánh sẽ chạy"
        );
        assert_eq!(
            Locale::Vi.path_summary(1234, 1234),
            "Phiên bản 1234  ·  1.234 bước trên nhánh sẽ chạy"
        );
        assert_eq!(
            Locale::Vi.format(Pattern::JsonError {
                line: 1012,
                column: 3
            }),
            "JSON không hợp lệ ở dòng 1012, cột 3."
        );
    }
}
