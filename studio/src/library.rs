// The panel and the contextual picker share the same bounded catalog projection.
use super::{ActivateChoice, DragLog, DragPreview, Studio, button};
use crate::{
    catalog::{Entry, Filter},
    model::Draft,
    style::{Icon, Theme, metrics},
};
use gpui::{App, Context, Window, div, prelude::*, px, rgb};

impl Studio {
    pub(super) fn library_results(&self, cx: &App) -> Vec<&'static Entry> {
        Filter {
            locale: self.locale,
            group: None,
        }
        .results(self.library_search.value(cx))
    }

    pub(super) fn add_library_result(
        &mut self,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .library_results(cx)
            .into_iter()
            .find(|e| e.can_insert())
        else {
            return;
        };
        self.add_library_entry(entry, revision, window, cx);
    }

    fn add_library_entry(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.outline
            || !self.show_panel(super::Panel::Actions, window)
            || !self
                .library_results(cx)
                .iter()
                .any(|e| e.id == entry.id && e.can_insert())
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let target = draft.target_after_selection();
        let position = self.insertion_position(&target);
        if entry.uses_file_form() {
            if self.picker.is_some() {
                return;
            }
            if let Ok(target) = draft.drop_target(target, revision) {
                self.open_picker(target, position, window.focused(cx), true, window, cx);
                self.configure_file(entry, None, window, cx);
            }
        } else {
            self.configure_log(target, revision, position, window, cx);
        }
    }

    pub(super) fn library(
        &self,
        draft: Option<&Draft>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let revision = draft.map(|d| d.document().revision());
        let blocked = self.property.is_some() || self.file_busy;
        let entries = self.library_results(cx);
        let insertable = draft.is_some() && !blocked && !self.library_search.is_composing(cx);
        let mut list = div()
            .id("library-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.library_scroll)
            .px_2();
        let mut group = None;
        for &entry in &entries {
            if group != Some(entry.group) {
                group = Some(entry.group);
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(self.row_height()))
                        .px_1()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(locale.label(entry.group.labels())),
                );
            }
            let title = locale.label(entry.title);
            let id = (entry.id, entry.version);
            if let Some(revision) = revision
                && insertable
                && entry.can_insert()
            {
                let log = entry.id == super::LOG.id;
                let icon = if log { Icon::Log } else { Icon::File };
                list = list.child(
                    button(theme, id)
                        .key_context("ActivateChoice")
                        .debug_selector(|| entry.id.to_owned())
                        .h(px(self.row_height().max(metrics::BUTTON)))
                        .w_full()
                        .px_1()
                        .aria_label(format!(
                            "{title} · {}",
                            locale.label(["Add after selection", "Thêm sau mục đã chọn"])
                        ))
                        .child(icon.glyph(theme.accent))
                        .child(div().flex_1().truncate().child(title))
                        .child(Icon::Plus.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .when(log, |row| {
                            row.bg(rgb(theme.selection))
                                .on_drag(DragLog { revision }, move |_, _, _, cx| {
                                    cx.new(|_| DragPreview(theme, locale))
                                })
                        }),
                );
            } else {
                list = list.child(
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .h(px(self.row_height()))
                        .text_color(rgb(theme.muted))
                        .child(div().flex_1().truncate().child(title))
                        .child(Icon::Lock.glyph(theme.muted).size(px(12.)))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(metrics::CAPTION))
                                .child(locale.label(["View only", "Chỉ xem"])),
                        ),
                );
            }
        }
        if entries.is_empty() {
            list = list.child(
                div()
                    .p_2()
                    .text_color(rgb(theme.muted))
                    .child(locale.label(["No matching actions", "Không tìm thấy hành động"])),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!blocked, |panel| {
                panel.child(
                    div()
                        .key_context("LibraryQuery")
                        .flex_none()
                        .px_2()
                        .pb_1()
                        .child(
                            self.library_search
                                .field(locale, "lensweft.action-library.search"),
                        ),
                )
            })
            .child(list)
            .when(
                insertable && entries.iter().any(|e| e.id == super::LOG.id),
                |panel| {
                    panel.child(
                        div()
                            .flex_none()
                            .px_2()
                            .py_1()
                            .border_t_1()
                            .border_color(rgb(theme.border))
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .child(locale.label([
                                "Drag Log to + or press Enter.",
                                "Kéo Nhật ký vào + hoặc nhấn Enter.",
                            ])),
                    )
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::{Filter, Group, LOG, Locale};

    #[test]
    fn library_groups_are_contiguous_and_identities_survive_translation() {
        let mut keys = Vec::new();
        for locale in [Locale::En, Locale::Vi] {
            let filter = Filter {
                locale,
                group: None,
            };
            let entries = filter.results("");
            let groups: Vec<_> = entries
                .chunk_by(|a, b| a.group == b.group)
                .map(|rows| (rows[0].group, rows.len()))
                .collect();
            assert_eq!(
                groups,
                [
                    (Group::System, 1),
                    (Group::Desktop, 1),
                    (Group::Browser, 5),
                    (Group::File, 2),
                    (Group::Excel, 1)
                ]
            );
            let ids: Vec<_> = entries.iter().map(|e| (e.id, e.version)).collect();
            assert_eq!(
                ids.iter().collect::<std::collections::HashSet<_>>().len(),
                10
            );
            if !keys.is_empty() {
                assert_eq!(ids, keys);
            }
            keys = ids;
            for query in ["message log", "ghi nhat ky", "GHI NHẬT KÝ"] {
                let found = filter.results(query);
                assert_eq!(found.len(), 1);
                assert_eq!((found[0].id, found[0].version), (LOG.id, LOG.version));
            }
            assert_eq!(entries.iter().filter(|e| e.can_insert()).count(), 4);
            assert!(entries.iter().skip(1).all(|e| e.bind("sample").is_err()));
        }
    }
}
