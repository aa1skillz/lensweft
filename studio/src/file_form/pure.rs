//! Typed controls for exact Factory rows. Only the Editor commits the bindings.
use super::*;
use lensweft_editor::{
    PriorTextTarget, Scope,
    numeric_draft::{
        NumericDraft, NumericEdit, prepare_numeric_draft, prepare_set_scalar_integer_draft,
    },
};

pub(super) const INTEGER_ERROR: Msg = Msg::Source(
    "Enter a signed 64-bit integer without spaces or leading zeros.",
    "Nhập số nguyên 64 bit có dấu, không dùng khoảng trắng hoặc số 0 ở đầu.",
);

pub(super) fn integer(field: &Field, raw: &str) -> Result<Input, Msg> {
    if field.ty == FieldType::Any {
        return prepare_set_scalar_integer_draft(field, raw)
            .map(|n| Input::Integer(n.value()))
            .map_err(|_| INTEGER_ERROR);
    }
    match prepare_numeric_draft(field, NumericEdit::Literal(raw)) {
        Ok(NumericDraft::Integer(n)) => Ok(Input::Integer(n.value())),
        _ => Err(INTEGER_ERROR),
    }
}

fn prior<'a>(
    draft: &'a Draft,
    target: PriorTextTarget<'_>,
    entry: &Entry,
    field: &Field,
) -> Vec<&'a Id> {
    let editor = draft.editor();
    let (id, v) = (entry.id, entry.version);
    match field.ty {
        FieldType::List | FieldType::JSON => {
            editor.prior_produced_structured_sources(target, id, v, field, None)
        }
        FieldType::Date => editor.prior_produced_date_sources(target, id, v, field, None),
        _ if id.starts_with("list.") => {
            editor.prior_produced_list_scalar_sources(target, id, v, field, None)
        }
        FieldType::Integer | FieldType::Boolean => {
            editor.prior_produced_fixed_scalar_sources(target, id, v, field, None)
        }
        FieldType::Text => editor.prior_produced_text_sources(target, id, v, field, None),
        _ => return Vec::new(),
    }
    .unwrap_or_default()
}

impl Row {
    pub(super) fn option(&self) -> Option<&'static str> {
        self.options.get(self.index.checked_sub(1)?).copied()
    }

    pub(super) fn configure_pure(
        &mut self,
        draft: &Draft,
        target: PriorTextTarget<'_>,
        entry: &Entry,
        current: Option<&Bindings>,
        ui: (Theme, Locale),
        cx: &mut Context<Studio>,
    ) {
        let (theme, locale) = ui;
        let f = self.field;
        let output = f.role == FieldRole::Output;
        let prior_input = current.and_then(|b| b.inputs.get(f.key));
        let prior_id = if output {
            current.and_then(|b| b.outputs.get(f.key))
        } else if let Some(Input::Variable(id)) = prior_input {
            Some(id)
        } else {
            None
        };
        let vars = draft.document().variables();
        if !output {
            self.options = match &f.choices {
                lensweft_catalog::Choices::Known(choices) => choices,
                _ if f.ty == FieldType::Boolean => &["true", "false"],
                _ => &[],
            };
            self.input = LiteralEditor::pure(f, prior_input, theme, locale, cx);
        }
        let earlier = if output {
            vec![]
        } else {
            prior(draft, target, entry, f)
        };
        let dynamic = f.ty == FieldType::Any;
        self.choices = vars
            .iter()
            .filter(|var| {
                if dynamic {
                    if !matches!(var.ty, Scalar::Text | Scalar::Integer | Scalar::Boolean) {
                        return false;
                    }
                    if output {
                        return var.scope != Scope::Input;
                    }
                    if var.scope == Scope::Input {
                        return true;
                    }
                    return vars
                        .iter()
                        .filter(|other| {
                            other.scope != Scope::Input && other.ty == var.ty && other.id != var.id
                        })
                        .any(|other| {
                            draft
                                .editor()
                                .prior_produced_scalar_sources(target, var.ty, &other.id)
                                .is_ok_and(|ids| ids.contains(&&var.id))
                        });
                }
                if matches!(f.choices, lensweft_catalog::Choices::Known(_))
                    || (entry.id == "data.extract_json" && f.key == "path")
                {
                    return false;
                }
                earlier.contains(&&var.id)
                    || (f.role != FieldRole::VariableInput && var.validate_reference(f).is_ok())
            })
            .map(|var| {
                let mut caption = format!("{} · {}", var.name, var.id.as_str());
                if dynamic {
                    caption.push_str(&format!(" · {:?}", var.ty));
                }
                if !output && var.scope != Scope::Input {
                    caption.push_str(" · ");
                    caption.push_str(locale.label(prior_text_picker::RESULT));
                }
                (var.id.clone(), caption)
            })
            .collect();
        self.index = if let Some(id) = prior_id {
            self.choices
                .iter()
                .position(|(candidate, _)| candidate == id)
                .map_or(0, |i| self.options.len() + i + 1)
        } else if !output {
            self.options
                .iter()
                .position(|&choice| match prior_input {
                    Some(Input::Text(text)) => text == choice,
                    Some(Input::Boolean(value)) => choice == if *value { "true" } else { "false" },
                    _ => false,
                })
                .map_or(0, |i| i + 1)
        } else {
            0
        };
    }
}

pub(super) fn choice_title(value: &str, locale: Locale) -> &'static str {
    locale.label(match value {
        "true" => Msg::True,
        "false" => Msg::False,
        "eq" => Msg::Source("Equal (=)", "Bằng (=)"),
        "ne" => Msg::Source("Not equal (≠)", "Khác (≠)"),
        "lt" => Msg::Source("Less than (<)", "Nhỏ hơn (<)"),
        "le" => Msg::Source("At most (≤)", "Nhỏ hơn hoặc bằng (≤)"),
        "gt" => Msg::Source("Greater than (>)", "Lớn hơn (>)"),
        "ge" => Msg::Source("At least (≥)", "Lớn hơn hoặc bằng (≥)"),
        "contains" => Msg::Source("Contains", "Chứa"),
        "starts_with" => Msg::Source("Starts with", "Bắt đầu bằng"),
        "ends_with" => Msg::Source("Ends with", "Kết thúc bằng"),
        "upper" => Msg::Source("Uppercase", "Chữ hoa"),
        "lower" => Msg::Source("Lowercase", "Chữ thường"),
        "unicode_scalar" => Msg::Source("Unicode scalar", "Giá trị vô hướng Unicode"),
        "left" => Msg::Source("Left", "Trái"),
        "right" => Msg::Source("Right", "Phải"),
        _ => Msg::NotSet,
    })
}

impl BindingForm {
    pub(super) fn pure_change(
        &self,
        row: &Row,
        draft: &Draft,
        locale: Locale,
        cx: &App,
    ) -> Result<Change, &'static str> {
        let change = row.change(locale, cx)?;
        let Change::Input {
            key,
            value: Some(value),
        } = &change
        else {
            return Ok(change);
        };
        let field = row.field;
        if self.entry.id == "var.set"
            && let Input::Text(raw) = value
        {
            let output = self
                .rows
                .iter()
                .find(|r| r.field.role == FieldRole::Output)
                .and_then(Row::selected)
                .map(|(id, _)| id)
                .or_else(|| match draft.selected_node()? {
                    Node::Action {
                        action: Action::Catalog(a),
                        ..
                    } if self.editing() => a.bindings().outputs.get("value"),
                    _ => None,
                });
            let dest = draft
                .document()
                .variables()
                .iter()
                .find(|v| Some(&v.id) == output);
            let value = match dest.map(|v| v.ty) {
                Some(Scalar::Boolean) => Input::Boolean(raw.parse().map_err(|_| {
                    locale.label(Msg::Source("Enter true or false.", "Nhập true hoặc false."))
                })?),
                Some(Scalar::Integer) => integer(field, raw).map_err(|m| locale.label(m))?,
                _ => return Ok(change),
            };
            return Ok(Change::Input {
                key: key.clone(),
                value: Some(value),
            });
        }
        if self.entry.id == "data.extract_json"
            && key == "path"
            && let Input::Text(raw) = value
            && lensweft_editor::workflow::json_pointer::JsonPointer::parse(raw).is_err()
        {
            return Err(locale.label(Msg::Source(
                "Enter a valid JSON Pointer, e.g. /name.",
                "Nhập con trỏ JSON hợp lệ, ví dụ /name.",
            )));
        }
        if let Some(op) =
            lensweft_editor::text_index::Operation::resolve(self.entry.id, self.entry.version)
        {
            use lensweft_editor::text_index::Argument;
            let argument = match value {
                Input::Text(raw) => Argument::Text(raw),
                Input::Integer(n) => Argument::Integer(*n),
                _ => return Ok(change),
            };
            op.validate_literal(key, argument).map_err(|_| {
                locale.label(Msg::Source(
                    "Check this value and its allowed range.",
                    "Kiểm tra giá trị và phạm vi cho phép.",
                ))
            })?;
        }
        if self.entry.id.starts_with("list.") && matches!(value,Input::Integer(n) if *n < 0) {
            return Err(locale.label(Msg::Source(
                "Enter zero or a positive integer.",
                "Nhập số 0 hoặc số nguyên dương.",
            )));
        }
        Ok(change)
    }
}

impl BindingForm {
    pub(super) fn pure_refusal(
        &self,
        row: &Row,
        draft: &Draft,
        locale: Locale,
        cx: &App,
    ) -> Option<&'static str> {
        use lensweft_editor::scalar_ops::{ScalarLiteralRefusal, ScalarOperation};
        if row.field.ty == FieldType::Integer
            && let Some(input) = row.literal()
            && integer(row.field, input.read(cx).value()).is_err()
        {
            return Some(locale.label(INTEGER_ERROR));
        }
        if let Err(reason) = self.pure_change(row, draft, locale, cx) {
            return Some(reason);
        }
        let op = ScalarOperation::from_identity(self.entry.id, self.entry.version)?;
        let inputs: HashMap<_, _> = self
            .rows
            .iter()
            .filter_map(|item| {
                if let Ok(Change::Input {
                    key,
                    value: Some(value),
                }) = item.change(locale, cx)
                {
                    Some((key, value))
                } else {
                    None
                }
            })
            .collect();
        let (key, reason) = match op.literal_refusal_for(|key| inputs.get(key))? {
            ScalarLiteralRefusal::ZeroDivisor => (
                "right",
                Msg::Source("The divisor cannot be zero.", "Số chia phải khác 0."),
            ),
            ScalarLiteralRefusal::InvertedBounds => (
                "max",
                Msg::Source(
                    "Maximum must be at least the minimum.",
                    "Giá trị tối đa phải lớn hơn hoặc bằng giá trị tối thiểu.",
                ),
            ),
            ScalarLiteralRefusal::ResultOverflow => (
                op.input_keys().last().copied()?,
                Msg::Source(
                    "Result exceeds the signed 64-bit range.",
                    "Kết quả vượt phạm vi số nguyên 64 bit có dấu.",
                ),
            ),
        };
        (row.field.key == key).then(|| locale.label(reason))
    }
}
