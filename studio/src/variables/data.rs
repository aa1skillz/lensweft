//! Display only authored references for the selected stable ID. A saved
//! declaration does not grant access to a file or a previous execution.
use super::*;
use crate::{
    parts::{Cell, Parts, Tile},
    style::{Family, Icon},
};

pub(in crate::studio) fn tile(ty: Scalar) -> Tile {
    match ty {
        Scalar::DataTable => Tile::new(Icon::Table, Family::Table),
        Scalar::Boolean => Tile::new(Icon::Branch, Family::Logic),
        Scalar::Integer => Tile::new(Icon::Hash, Family::Number),
        Scalar::Date => Tile::new(Icon::Calendar, Family::Number),
        Scalar::FilePath | Scalar::FolderPath => Tile::new(Icon::File, Family::File),
        Scalar::Text => Tile::new(Icon::FormatText, Family::Text),
        Scalar::List => Tile::new(Icon::List, Family::Logic),
        Scalar::Json | Scalar::Record => Tile::new(Icon::Json, Family::Text),
        Scalar::BrowserSession => Tile::new(Icon::Globe, Family::File),
        Scalar::ExcelSession => Tile::new(Icon::Spreadsheet, Family::Table),
        Scalar::WordSession => Tile::new(Icon::Workflow, Family::Neutral),
    }
}

impl Studio {
    pub(super) fn declaration_summary(
        &self,
        form: &Variables,
        variable: &Variable,
        p: Parts,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let tile = tile(variable.ty);
        let title = locale.label(Msg::Source(
            "References in this workflow",
            "Tham chiếu trong quy trình",
        ));
        let kind = type_label(variable.ty);
        let kind = match variable.ty {
            Scalar::Boolean | Scalar::Integer | Scalar::DataTable => {
                format!(
                    "{kind} ({})",
                    crate::studio::data_page::type_words(variable.ty, locale)
                )
            }
            _ => kind.to_owned(),
        };
        let details = div().flex().flex_col().gap_3().min_h_0().child(
            div()
                .flex()
                .gap_3()
                .items_center()
                .flex_none()
                .child(p.tile(tile.icon, tile.family).size(px(42.)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(p.heading(variable.name.clone()).truncate())
                        .child(p.caption(format!("{}  ·  {}", kind, variable.id.as_str()))),
                ),
        );
        let Some(draft) = self.document.editable().filter(|draft| {
            Rc::ptr_eq(&form.session, &self.document_session)
                && draft.document().id() == &form.workflow
                && draft.document().revision() == form.revision
        }) else {
            return details;
        };
        let Some(lens) = inspect_declaration(draft, &variable.id) else {
            return details;
        };
        let details = details.child(
            p.section("usage", title)
                .child(p.badge("total", lens.total.to_string())),
        );
        if lens.total == 0 {
            return details.child(
                p.caption(locale.label(Msg::Source(
                    "No matching references.",
                    "Không có tham chiếu nào khớp.",
                )))
                .p_3()
                .bg(rgb(p.theme.panel))
                .rounded(px(metrics::CONTROL_RADIUS)),
            );
        }
        let row = |index: usize, values: [&str; 4]| {
            let cells = values.map(|label| Cell {
                label,
                numeric: false,
                sorted: false,
            });
            p.table_row(("usage", index), &cells, index == 0, false)
        };
        let header = row(
            0,
            [
                locale.label(Msg::Source("Step", "Bước")),
                locale.label(Msg::Source("Action", "Hành động")),
                locale.label(Msg::Source("Field", "Trường")),
                locale.label(Msg::Source("Role", "Vai trò")),
            ],
        );
        let mut references = lens
            .uses
            .iter()
            .filter_map(|usage| {
                let field = usage.entry.fields().nth(usage.field_index)?;
                let role = if field.role == lensweft_catalog::Role::Input {
                    Msg::Source("Reads", "Đọc")
                } else {
                    Msg::Source("Writes", "Ghi")
                };
                Some((
                    usage.ordinal,
                    locale.label(usage.entry.title),
                    locale.label(crate::catalog::binding_label(usage.entry.id, field)?),
                    locale.label(role),
                ))
            })
            .collect::<Vec<_>>();
        references.extend(lens.steps.iter().filter_map(|step| {
            let node = draft.node(&step.node)?;
            let field = match node {
                lensweft_editor::Node::IfV2 { .. } => Msg::Source("Condition", "Điều kiện"),
                lensweft_editor::Node::ForEach { .. } => Msg::Source("Items", "Danh sách"),
                _ => Msg::Source("—", "—"),
            };
            let role = match (step.reads, step.writes) {
                (true, true) => Msg::Source("Reads and writes", "Đọc và ghi"),
                (true, false) => Msg::Source("Reads", "Đọc"),
                _ => Msg::Source("Writes", "Ghi"),
            };
            Some((
                step.ordinal,
                draft.localized_title(node, locale),
                locale.label(field),
                locale.label(role),
            ))
        }));
        references.sort_by_key(|reference| reference.0);
        let rows = references
            .into_iter()
            .enumerate()
            .map(|(i, (ordinal, action, field, role))| {
                row(i + 1, [&ordinal.to_string(), action, field, role])
            });
        details.child(
            p.table(
                format!("data-uses-{}", variable.id.as_str()),
                title,
                header,
                div().children(rows),
            )
            .max_h(px(185.)),
        )
    }
}
