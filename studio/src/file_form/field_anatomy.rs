//! Native R4 field anatomy. Descriptor information only: no implicit default,
//! new binding mode, validator or field-specific mutation.
use super::*;

fn role_label(field: &Field, locale: Locale) -> &'static str {
    locale.label(match field.role {
        FieldRole::Input => Msg::Source("Input", "Đầu vào"),
        FieldRole::Output => Msg::Source("Output destination", "Biến đích"),
        FieldRole::VariableInput => Msg::Source("Variable input", "Biến đầu vào"),
        FieldRole::CredentialInput => Msg::Source("Credential input", "Thông tin xác thực đầu vào"),
    })
}

pub(super) fn csv_type_label(field: &Field, locale: Locale) -> Option<&'static str> {
    let (identity, label) = match (&field.role, &field.ty, field.key) {
        (FieldRole::Output, FieldType::DataTable, "table") => {
            (CSV_READ_TABLE_FIELD, Msg::Source("Table", "Bảng"))
        }
        (FieldRole::Input, FieldType::FilePath, "path") => (
            crate::catalog::action_factory::FieldIdentity {
                action: CSV_READ_TABLE_FIELD.action,
                role: &FieldRole::Input,
                key: "path",
            },
            Msg::Source("File", "Tệp"),
        ),
        _ => return None,
    };
    let factory = present(identity.action).ok()?;
    std::ptr::eq(factory.field(identity)?.descriptor, field).then(|| locale.label(label))
}

fn type_label(field: &Field, locale: Locale) -> String {
    if let Some(label) = csv_type_label(field, locale) {
        label.to_owned()
    } else if field.ty == FieldType::Any {
        locale
            .label(Msg::Source("Any constraint", "Ràng buộc Any"))
            .to_owned()
    } else {
        // Descriptor spelling is the type identity, not a value or localization.
        format!("{:?}", field.ty)
    }
}

pub(super) fn heading(
    index: usize,
    field: &Field,
    field_name: &'static str,
    display_name: &'static str,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    FieldHeading {
        surface: "r4-field",
        identity: ("r4-field-heading", index).into(),
        show_tip: true,
        index,
        field,
        field_name,
        display_name,
        locale,
        theme,
    }
    .render()
}

/// Reuse the same exact descriptor anatomy in the committed Properties view.
/// The separate namespace preserves identity when the edit dialog paints above it.
#[allow(clippy::too_many_arguments)]
pub(super) fn property_heading(
    index: usize,
    field: &Field,
    name: &'static str,
    single_output: bool,
    locale: Locale,
    theme: Theme,
    identity: ElementId,
    show_tip: bool,
) -> Stateful<Div> {
    FieldHeading {
        surface: "r4-property-field",
        identity,
        show_tip,
        index,
        field,
        field_name: name,
        display_name: if single_output {
            caption(field, name, locale)
        } else {
            name
        },
        locale,
        theme,
    }
    .render()
}

/// From the top of a field's name to the top of its control.
pub(super) const HEADING_REACH: f32 = 26.;

/// What a press on a value does: type here, or choose something else. An arrow
/// would promise another screen.
pub(in crate::studio) fn value_mark(choose: bool, theme: Theme) -> gpui::Svg {
    if choose { Icon::Expanded } else { Icon::Edit }
        .glyph(theme.muted)
        .size(px(14.))
}

pub(super) fn property_control(theme: Theme, index: usize) -> Stateful<Div> {
    named_property_control(theme, ("file-edit", index))
}

pub(in crate::studio) fn named_property_control(
    theme: Theme,
    id: impl Into<ElementId>,
) -> Stateful<Div> {
    button_base(theme, id)
        .bg(rgb(theme.canvas))
        .border_color(rgb(theme.control_outline))
        .hover(move |style| style.bg(rgb(theme.hover)).border_color(rgb(theme.ink)))
}

struct FieldHeading<'a> {
    surface: &'static str,
    identity: ElementId,
    show_tip: bool,
    index: usize,
    field: &'a Field,
    field_name: &'static str,
    display_name: &'static str,
    locale: Locale,
    theme: Theme,
}

impl FieldHeading<'_> {
    fn render(self) -> Stateful<Div> {
        let Self {
            surface,
            identity,
            show_tip,
            index,
            field,
            field_name,
            display_name,
            locale,
            theme,
        } = self;
        let (kind, required, description) = metadata(field, locale);
        let tip = format!("{field_name} · {description}");
        div()
            .id(identity)
            .debug_selector(move || format!("{surface}-heading-{index}"))
            .role(Role::Label)
            .aria_label(field_name)
            .aria_description(description)
            .when(show_tip, |heading| {
                heading.tooltip(super::super::commands::tip(theme, &tip))
            })
            .flex()
            .items_center()
            .flex_none()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(display_name),
            )
            .child(
                div()
                    .debug_selector(move || format!("{surface}-required-{index}"))
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(if field.required {
                        theme.danger
                    } else {
                        theme.muted
                    }))
                    .child(if field.required { "*" } else { required }),
            )
            .child(
                div()
                    .debug_selector(move || format!("{surface}-type-{index}"))
                    .ml_auto()
                    .min_w_0()
                    .flex_none()
                    .max_w(px(112.))
                    .child(
                        run_rows::badge(theme, kind, theme.muted)
                            .max_w(px(112.))
                            .truncate(),
                    ),
            )
    }
}

pub(super) fn row() -> Div {
    div().flex().flex_col().flex_none().min_w_0().gap_1()
}

pub(super) fn caption(field: &Field, name: &'static str, locale: Locale) -> &'static str {
    if field.role == FieldRole::Output {
        locale.label(Msg::Source("Save result to", "Lưu kết quả vào"))
    } else {
        name
    }
}

pub(super) fn scope_label(scope: Scope, locale: Locale) -> Option<&'static str> {
    Some(locale.label(match scope {
        Scope::Local => Msg::Source("Local", "Cục bộ"),
        Scope::Output => Msg::Source("Output", "Đầu ra"),
        Scope::Input => return None,
    }))
}

pub(super) fn metadata(field: &Field, locale: Locale) -> (String, &'static str, String) {
    let kind = type_label(field, locale);
    let required = locale.label(if field.required {
        Msg::Source("Required", "Bắt buộc")
    } else {
        Msg::Source("Optional", "Tùy chọn")
    });
    let description = format!("{} · {kind} · {required}", role_label(field, locale));
    let description = if field.ty == FieldType::Any {
        format!(
            "{description}. {}",
            locale.label(Msg::Source(
                "Catalog constraint, not a stored value type.",
                "Ràng buộc Catalog, không phải kiểu giá trị được lưu.",
            ))
        )
    } else if csv_type_label(field, locale).is_some() {
        let typed = format!("{description} · {:?}", field.ty);
        if field.role == FieldRole::Output {
            let details = locale.label(Msg::Source(
                "Stores the column names and rows in a workflow variable.",
                "Lưu tên cột và các dòng vào một biến của quy trình.",
            ));
            format!("{typed}. {details}")
        } else {
            typed
        }
    } else {
        description
    };
    (kind, required, description)
}
