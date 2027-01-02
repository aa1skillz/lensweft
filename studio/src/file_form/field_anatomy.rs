//! Native R4 field anatomy. Descriptor information only: no implicit default,
//! new binding mode, validator or field-specific mutation.
use super::*;

fn role_label(field: &Field, locale: Locale) -> &'static str {
    locale.label(match field.role {
        FieldRole::Input => Msg::Source("Input", "Đầu vào"),
        FieldRole::Output => Msg::Source("Output destination", "Mục dữ liệu đích"),
        FieldRole::VariableInput => Msg::Source("Data item input", "Đầu vào mục dữ liệu"),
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
    } else {
        locale
            .label(match field.ty {
                FieldType::Any => Msg::Source("Any kind of value", "Giá trị bất kỳ"),
                FieldType::FilePath => Msg::Source("File path", "Đường dẫn tệp"),
                FieldType::FolderPath => Msg::Source("Folder path", "Đường dẫn thư mục"),
                FieldType::Record => Msg::Source("Group of values", "Nhóm giá trị"),
                FieldType::DataTable => Msg::Source("Table", "Bảng"),
                _ => return format!("{:?}", field.ty),
            })
            .to_owned()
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
        surface: PROPERTY,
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

/// Fields in Properties, not in a form.
const PROPERTY: &str = "r4-property-field";

/// From the top of a field's name to the top of its control.
pub(super) const HEADING_REACH: f32 = 26.;

/// What a press on a value does: only a choice says so. Everything else is
/// typed where it stands.
pub(in crate::studio) fn value_mark(choose: bool, theme: Theme) -> gpui::Svg {
    let mark = Icon::Expanded.glyph(theme.muted).size(px(14.));
    if choose { mark } else { mark.invisible() }
}

/// The words of a field: a value as it is, a variable as a chip in the colour
/// of what it holds.
pub(in crate::studio) fn held(
    words: impl Into<SharedString>,
    variable: Option<lensweft_editor::Scalar>,
    theme: Theme,
) -> Div {
    held_lines(words.into(), variable, theme, false)
}

pub(in crate::studio) fn held_lines(
    words: SharedString,
    variable: Option<lensweft_editor::Scalar>,
    theme: Theme,
    single: bool,
) -> Div {
    let words_of = words.clone();
    let field = div()
        .debug_selector(move || format!("field-words {words_of}"))
        .flex_1()
        .min_w_0();
    let Some(kind) = variable else {
        // One line, also of a text that has more.
        let line = words.replace(['\r', '\n', '\t'], " ");
        return field.child(div().min_w_0().truncate().child(line));
    };
    let words = div().min_w_0().child(words);
    let tile = variables::type_tile(kind);
    let tone = theme.tone(tile.family);
    field.flex().child(
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .min_h(px(CHIP))
            .px(px(7.))
            .rounded(px(metrics::CHIP_RADIUS))
            .bg(rgb(tone.fill))
            .text_color(rgb(tone.ink))
            .child(tile.icon.glyph(tone.ink).size(px(14.)).flex_none())
            // A long name goes on in a second line before it is cut.
            .child(if single {
                words.truncate()
            } else {
                words.line_clamp(2).text_ellipsis()
            }),
    )
}

const CHIP: f32 = 22.;

/// The caption may already have braces for speech. A chip always shows the
/// declaration itself, including any braces authored as part of its name.
pub(super) fn binding_chip(
    fallback: String,
    declared: Option<&Variable>,
    names: &HashMap<&str, usize>,
    theme: Theme,
) -> Div {
    match declared {
        Some(variable) => held(variable_label(variable, names), Some(variable.ty), theme),
        None => held(fallback, None, theme),
    }
}

pub(super) fn property_control(theme: Theme, index: usize) -> Stateful<Div> {
    named_property_control(theme, ("file-edit", index))
}

pub(in crate::studio) fn named_property_control(
    theme: Theme,
    id: impl Into<ElementId>,
) -> Stateful<Div> {
    button_base(theme, id)
        // The name of a variable can go on in a second line.
        .h_auto()
        .min_h(px(metrics::BUTTON))
        .py_1()
        .bg(rgb(theme.workspace))
        .border_color(rgb(theme.control_outline))
        .hover(move |style| style.border_color(rgb(theme.ink)))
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
        // A field shows what it holds. Its type is in the tip and in the words
        // for a screen reader.
        let (_, required, description) = metadata(field, locale);
        let tip = format!("{field_name} · {description}");
        div()
            .id(identity)
            .debug_selector(move || format!("{surface}-heading-{index}"))
            .role(Role::Label)
            .aria_label(field_name)
            .aria_description(description)
            // Its name is on the screen, and the type of a plain input helps
            // nobody who fills it in.
            .when(show_tip && tells_more(field), |heading| {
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
            // What has to be filled in is the usual case and needs no mark.
            .when(!field.required, |heading| {
                heading.child(
                    div()
                        .debug_selector(move || format!("{surface}-optional-{index}"))
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(required),
                )
            })
    }
}

pub(super) fn row() -> Div {
    div().flex().flex_col().flex_none().min_w_0().gap_1()
}

pub(super) fn caption(field: &Field, name: &'static str, locale: Locale) -> &'static str {
    if field.role == FieldRole::Output {
        locale.label(Msg::Source("Result", "Kết quả"))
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

/// Whether the words about the type say more than the field itself.
fn tells_more(field: &Field) -> bool {
    field.role == FieldRole::Output || field.ty == FieldType::Any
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
        let typed = description;
        if field.role == FieldRole::Output {
            let details = locale.label(Msg::Source(
                "Stores the column names and rows in a workflow data item.",
                "Lưu tên cột và các dòng vào mục dữ liệu của quy trình.",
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
