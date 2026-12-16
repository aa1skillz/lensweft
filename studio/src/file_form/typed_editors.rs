//! Native literal presentation for the existing BindingForm. Does not admit actions
//! or binding modes; the Catalog and Editor still check every transaction.

use super::*;
use lensweft_editor::Date;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiteralKind {
    Text {
        required: bool,
        split_separator: bool,
    },
    Date,
    FilePath,
}

impl LiteralKind {
    fn for_field(field: &Field) -> Option<Self> {
        use lensweft_catalog::Choices;
        if field.role != FieldRole::Input || field.choices != Choices::Unspecified {
            return None;
        }
        match field.ty {
            FieldType::Text => Some(Self::Text {
                required: field.required,
                split_separator: field.key == "delimiter" && field.required,
            }),
            FieldType::Date => Some(Self::Date),
            FieldType::FilePath => Some(Self::FilePath),
            _ => None,
        }
    }

    fn seed(self, prior: Option<&Input>) -> String {
        match (self, prior) {
            (Self::Text { .. }, Some(Input::Text(text)))
            | (Self::FilePath, Some(Input::FilePath(text))) => text.clone(),
            (Self::Date, Some(Input::Date(date))) => date.to_string(),
            // Variable drafts are managed separately by the parent row. Never
            // prefill a literal from a reference or a different stored type.
            _ => String::new(),
        }
    }

    fn parse(self, value: &str) -> Result<Option<Input>, Msg> {
        match self {
            Self::Text {
                split_separator: true,
                ..
            } if value.is_empty() => Err(Msg::SplitDelimiterRequired),
            Self::Text {
                required: false, ..
            } if value.is_empty() => Ok(None),
            Self::Text { .. } => Ok(Some(Input::Text(value.into()))),
            Self::Date => Date::from_wire(value)
                .map(|date| Some(Input::Date(date)))
                .ok_or(Msg::Source(
                    "Enter a valid date in YYYY-MM-DD",
                    "Nhập ngày hợp lệ theo dạng YYYY-MM-DD",
                )),
            // FilePath is already authorable inert data. Keep its existing
            // blank-path guard, and do not normalize accepted paths.
            Self::FilePath if value.trim().is_empty() => Err(Msg::PathRequired),
            Self::FilePath => Ok(Some(Input::FilePath(value.into()))),
        }
    }
}

pub(super) struct LiteralEditor {
    kind: LiteralKind,
    input: Entity<TextInput>,
}

impl LiteralEditor {
    pub(super) fn new(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let kind = LiteralKind::for_field(field)?;
        let value = kind.seed(prior);
        let name = label(field, locale);
        let input = cx.new(|cx| match kind {
            LiteralKind::Text { required: true, .. } => {
                TextInput::multiline(theme, &value, name, name, cx)
            }
            _ => TextInput::single_line(theme, &value, name, cx),
        });
        Some(Self { kind, input })
    }

    pub(super) fn entity(&self) -> &Entity<TextInput> {
        &self.input
    }

    pub(super) fn parse(&self, cx: &App) -> Result<Option<Input>, Msg> {
        self.kind.parse(self.input.read(cx).value())
    }
}

pub(super) fn month_boundary_input(choice: Option<MonthBoundary>) -> Result<Input, Msg> {
    choice
        .map(|boundary| Input::Text(boundary.wire().into()))
        .ok_or(Msg::Source(
            "Choose start or end of month",
            "Chọn đầu hoặc cuối tháng",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_catalog::Choices;

    fn kind(key: &'static str, ty: FieldType, required: bool) -> LiteralKind {
        LiteralKind::for_field(&Field {
            key,
            role: FieldRole::Input,
            ty,
            required,
            choices: Choices::Unspecified,
        })
        .expect("supported native literal")
    }

    #[test]
    fn literal_text_retains_exact_values_and_existing_empty_rules() {
        let text = kind("text", FieldType::Text, true);
        let raw = " 0017 \n";
        assert_eq!(text.seed(Some(&Input::Text(raw.into()))), raw);
        assert_eq!(text.parse(raw).ok(), Some(Some(Input::Text(raw.into()))));
        let replace = kind("to", FieldType::Text, true);
        assert_eq!(replace.parse("").ok(), Some(Some(Input::Text("".into()))));
        let split = kind("delimiter", FieldType::Text, true);
        assert!(matches!(split.parse(""), Err(Msg::SplitDelimiterRequired)));
        assert_eq!(split.parse(" ").ok(), Some(Some(Input::Text(" ".into()))));
        assert_eq!(
            kind("delimiter", FieldType::Text, false).parse("").ok(),
            Some(None)
        );
        let path = kind("path", FieldType::FilePath, true);
        assert!(matches!(path.parse("  "), Err(Msg::PathRequired)));
        assert_eq!(
            path.parse(" a ").ok(),
            Some(Some(Input::FilePath(" a ".into())))
        );
    }

    #[test]
    fn literal_date_and_month_choice_are_exact_and_independent() {
        let date = kind("value", FieldType::Date, true);
        for valid in ["0001-01-01", "2024-02-29", "2400-02-29", "9999-12-31"] {
            let value = Date::from_wire(valid).unwrap();
            assert_eq!(date.parse(valid).ok(), Some(Some(Input::Date(value))));
            assert_eq!(date.seed(Some(&Input::Date(value))), valid);
        }
        assert_eq!(date.seed(Some(&Input::Text("2024-02-29".into()))), "");
        for invalid in [
            "",
            "2024-2-29",
            " 2024-02-29 ",
            "2100-02-29",
            "2024-02-29T00:00:00Z",
        ] {
            assert!(
                matches!(date.parse(invalid), Err(Msg::Source(..))),
                "{invalid:?}"
            );
        }
        assert!(matches!(month_boundary_input(None), Err(Msg::Source(..))));
        assert_eq!(
            month_boundary_input(Some(MonthBoundary::Start)).ok(),
            Some(Input::Text("start_of_month".into()))
        );
        assert_eq!(
            month_boundary_input(Some(MonthBoundary::End)).ok(),
            Some(Input::Text("end_of_month".into()))
        );
    }

    #[test]
    fn unsupported_directed_fields_do_not_get_fallback_literal_editors() {
        for ty in [
            FieldType::Boolean,
            FieldType::Integer,
            FieldType::Decimal,
            FieldType::JSON,
            FieldType::DataTable,
            FieldType::Record,
        ] {
            assert_eq!(
                LiteralKind::for_field(&Field {
                    key: "value",
                    role: FieldRole::Input,
                    ty,
                    required: true,
                    choices: Choices::Unspecified,
                }),
                None
            );
        }
        for (role, choices) in [
            (FieldRole::Output, Choices::Unspecified),
            (FieldRole::VariableInput, Choices::Unspecified),
            (
                FieldRole::Input,
                Choices::Known(&["start_of_month", "end_of_month"]),
            ),
            (FieldRole::Input, Choices::Unconfirmed),
        ] {
            assert_eq!(
                LiteralKind::for_field(&Field {
                    key: "value",
                    role,
                    ty: FieldType::Text,
                    required: true,
                    choices,
                }),
                None
            );
        }
    }
}
