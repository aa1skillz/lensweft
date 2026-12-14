// Workspace command search is distinct from the slot-bound action picker.
use super::{SearchCommands, Studio, button};
use crate::{
    catalog::fold_search,
    input::TextInput,
    model::{ActionTarget, Target, View},
    style::{Theme, metrics},
};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, MouseButton, Role, Subscription, Window, div,
    prelude::*, px, rgb,
};
use lensweft_editor::Orientation;

pub(super) struct Palette {
    input: Entity<TextInput>,
    restore: FocusHandle,
    target: Option<Target>,
    action: Option<ActionTarget>,
    selected: usize,
    scroll: gpui::ScrollHandle,
    _watch: Subscription,
}

impl Palette {
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Insert,
    Earlier,
    Later,
    Delete,
    Undo,
    Open,
    Save,
    SaveAs,
    Steps,
    Vertical,
    Horizontal,
    Focus,
    Actions,
    Inspector,
    Flowchart,
    Fit,
    Appearance,
    Test,
    Variables,
}

use Command::*;

const COMMANDS: [(Command, &str, [&str; 2], &str); 19] = [
    (
        Insert,
        "edit.insert_after",
        ["Insert after", "Chèn sau"],
        "add action thêm hành động",
    ),
    (
        Earlier,
        "edit.move_up",
        ["Move earlier", "Di chuyển lên"],
        "alt+up",
    ),
    (
        Later,
        "edit.move_down",
        ["Move later", "Di chuyển xuống"],
        "alt+down",
    ),
    (Delete, "edit.delete", ["Delete", "Xóa"], "delete"),
    (Undo, "edit.undo", ["Undo", "Hoàn tác"], "ctrl+z"),
    (
        Open,
        "file.open",
        ["Open workflow", "Mở quy trình"],
        "ctrl+o",
    ),
    (
        Save,
        "file.save",
        ["Save workflow", "Lưu quy trình"],
        "ctrl+s",
    ),
    (
        SaveAs,
        "file.save_as",
        ["Save as", "Lưu thành"],
        "ctrl+shift+s",
    ),
    (
        Actions,
        "view.actions",
        ["Toggle Actions", "Bật/tắt Hành động"],
        "library",
    ),
    (
        Inspector,
        "view.inspector",
        ["Toggle Properties", "Bật/tắt Thuộc tính"],
        "inspector",
    ),
    (Flowchart, "view.flowchart", ["Flowchart", "Sơ đồ"], ""),
    (Fit, "view.fit", ["Fit workflow", "Vừa khung"], "f"),
    (Steps, "view.steps", ["Steps", "Các bước"], "alt+3"),
    (
        Variables,
        "view.variables",
        ["Variables…", "Biến…"],
        "local add variable output thêm biến đầu ra",
    ),
    (
        Test,
        "draft.test",
        ["Test draft", "Thử bản nháp"],
        "validate check simulation kiểm tra mô phỏng f5",
    ),
    (
        Vertical,
        "view.vertical",
        ["Vertical", "Dọc"],
        "flowchart sơ đồ alt+1",
    ),
    (
        Horizontal,
        "view.horizontal",
        ["Horizontal", "Ngang"],
        "flowchart sơ đồ alt+2",
    ),
    (
        Focus,
        "view.focus",
        ["Focus mode", "Chế độ tập trung"],
        "focus",
    ),
    (
        Appearance,
        "view.appearance",
        ["Appearance", "Giao diện"],
        "settings theme text size cài đặt chủ đề cỡ chữ",
    ),
];

/// Preserve broad bilingual/alias matches, but prefer an exact label, ID or
/// shortcut when the user presses Enter. Ties retain the registry order.
fn search_rank(
    query: &str,
    id: &str,
    [en, vi]: [&str; 2],
    aliases: &str,
    shortcut: &str,
) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let en = fold_search(en);
    let vi = fold_search(vi);
    let shortcut = fold_search(shortcut);
    if [id, &en, &vi, &shortcut].contains(&query) {
        return Some(0);
    }
    if [&en, &vi].into_iter().any(|label| label.starts_with(query)) {
        return Some(1);
    }
    let searchable = format!("{id} {en} {vi} {} {shortcut}", fold_search(aliases));
    let words: Vec<_> = searchable
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if query
        .split_whitespace()
        .all(|term| words.iter().any(|word| word.starts_with(term)))
    {
        return Some(2);
    }
    query
        .split_whitespace()
        .all(|term| searchable.contains(term))
        .then_some(3)
}

impl Command {
    pub(super) fn available_for(self, target: Option<&ActionTarget>) -> bool {
        match self {
            Earlier => target.is_some_and(|t| t.earlier.is_some()),
            Later => target.is_some_and(|t| t.later.is_some()),
            Delete => target.is_some(),
            _ => true,
        }
    }

    pub(super) fn id(self) -> &'static str {
        COMMANDS
            .iter()
            .find(|row| row.0 == self)
            .expect("registered toolbar command")
            .1
    }
    pub(super) fn label(self, locale: crate::catalog::Locale) -> &'static str {
        locale.label(match self {
            Appearance => ["Appearance…", "Giao diện…"],
            Inspector => ["Properties", "Thuộc tính"],
            Actions => ["Actions", "Hành động"],
            Focus => ["Focus", "Tập trung"],
            Insert => ["Insert", "Chèn"],
            _ => {
                COMMANDS
                    .iter()
                    .find(|row| row.0 == self)
                    .expect("registered command")
                    .2
            }
        })
    }
    pub(super) fn shortcut(self) -> &'static str {
        match self {
            Test => "F5",
            Insert => "A",
            Earlier => "Alt+Up",
            Later => "Alt+Down",
            Delete => "Delete",
            Undo => "Ctrl+Z",
            Open => "Ctrl+O",
            Save => "Ctrl+S",
            SaveAs => "Ctrl+Shift+S",
            Steps => "Alt+3",
            Vertical => "Alt+1",
            Horizontal => "Alt+2",
            Fit => "F",
            _ => "",
        }
    }
}

impl Studio {
    pub(super) fn search_button(&self, theme: Theme, shell: &super::Shell) -> impl IntoElement {
        let title = self.locale.label(["Search commands", "Tìm lệnh"]);
        button(theme, "search-commands")
            .h(px(metrics::BUTTON.max(shell.line + 4.)))
            .key_context("SearchTrigger")
            .track_focus(&self.search_trigger)
            .aria_label(title)
            .aria_keyshortcuts("Control+K")
            .tooltip(super::commands::tip(theme, &format!("{title} Ctrl+K")))
            .px_2()
            .when(!shell.shortcut_only, |d| {
                d.child(self.locale.label(["Search", "Tìm kiếm"]))
            })
            .when(!shell.compact_files || shell.shortcut_only, |button| {
                button.child(
                    div()
                        .text_size(px(shell.caption))
                        .text_color(rgb(theme.muted))
                        .child("Ctrl+K"),
                )
            })
            .on_click(|_, window, cx| window.dispatch_action(Box::new(SearchCommands), cx))
    }

    pub(super) fn open_palette(
        &mut self,
        slot: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library_search.is_composing(cx)
            || self.file_busy
            || self.picker.is_some()
            || self.palette.is_some()
        {
            return;
        }
        if let Some(edit) = &self.property {
            let focus = edit.input.focus_handle(cx);
            self.set_status(
                self.locale.label([
                    "Apply or cancel the property edit before searching commands",
                    "Áp dụng hoặc hủy chỉnh sửa trước khi tìm lệnh",
                ]),
                false,
            );
            window.focus(&focus, cx);
            cx.notify();
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let action = self.document.editable().and_then(|d| d.action_target());
        let target = slot.or_else(|| {
            self.document
                .editable()
                .map(|draft| draft.target_after_selection())
        });
        let title = self.locale.label(["Search commands", "Tìm lệnh"]);
        let input = cx.new(|cx| TextInput::new(self.theme(), title, title, cx));
        let watch = cx.observe(&input, |this, _, cx| {
            if let Some(palette) = &mut this.palette {
                palette.selected = 0;
                palette.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        window.focus(&input.focus_handle(cx), cx);
        self.palette = Some(Palette {
            input,
            restore,
            target,
            action,
            selected: 0,
            scroll: gpui::ScrollHandle::new(),
            _watch: watch,
        });
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take() {
            window.focus(
                if palette.restore.is_rendered(window) {
                    &palette.restore
                } else {
                    &self.focus
                },
                cx,
            );
            cx.notify();
        }
    }

    fn matching_commands(
        &self,
        palette: &Palette,
        cx: &App,
    ) -> Vec<(Command, &'static str, &'static str)> {
        let query = fold_search(palette.input.read(cx).value());
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        let draft = self.document.editable();
        let mut results: Vec<_> = COMMANDS
            .iter()
            .filter(|(command, _, _, _)| match command {
                Open | Focus | Actions | Inspector | Appearance => true,
                Fit => draft.is_some_and(|d| d.view == View::Flowchart),
                Earlier | Later | Delete => command.available_for(palette.action.as_ref()),
                Undo => draft.is_some_and(|d| d.editor().can_undo()),
                _ => draft.is_some(),
            })
            .filter_map(|&(command, id, labels, aliases)| {
                let rank = search_rank(&query, id, labels, aliases, command.shortcut())?;
                Some((rank, (command, id, self.locale.label(labels))))
            })
            .collect();
        results.sort_by_key(|(rank, _)| *rank);
        results.into_iter().map(|(_, row)| row).collect()
    }

    pub(super) fn move_command(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(palette) = &self.palette else { return };
        let count = self.matching_commands(palette, cx).len();
        if count == 0 || palette.composing(cx) {
            return;
        }
        let index = (palette.selected + if back { count - 1 } else { 1 }) % count;
        palette.scroll.scroll_to_item(index);
        self.palette.as_mut().unwrap().selected = index;
        cx.notify();
    }

    pub(super) fn run_command(
        &mut self,
        clicked: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(palette) = &self.palette else { return };
        if palette.composing(cx) || self.property.is_some() || self.file_busy {
            return;
        }
        let results = self.matching_commands(palette, cx);
        let Some(&(command, _, _)) = clicked.map_or_else(
            || results.get(palette.selected),
            |command| results.iter().find(|row| row.0 == command),
        ) else {
            return;
        };
        if matches!(command, Earlier | Later | Delete | Undo)
            && (palette.action != self.document.editable().and_then(|d| d.action_target())
                || !self
                    .document
                    .editable()
                    .zip(palette.target.as_ref())
                    .is_some_and(|(d, t)| {
                        *d.document().id() == t.slot.workflow
                            && d.document().revision() == t.slot.revision
                    }))
        {
            self.close_palette(window, cx);
            return;
        }
        let target = palette.target.clone();
        let restore = palette.restore.clone();
        self.close_palette(window, cx);
        match command {
            Insert => {
                let Some((draft, target)) = self.document.editable().zip(target) else {
                    return;
                };
                if target.slot.workflow != *draft.document().id()
                    || target.slot.revision != draft.document().revision()
                {
                    self.set_status(
                        self.locale.label([
                            "Insertion point changed. Search again.",
                            "Vị trí chèn đã thay đổi. Hãy tìm lại.",
                        ]),
                        true,
                    );
                    return;
                }
                self.insert_at(target, Some(restore), window, cx)
            }
            _ => self.execute(command, window, cx),
        }
    }

    pub(super) fn execute(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        match command {
            Variables => self.open_variables(window, cx),
            Test => self.check_draft(window, cx),
            Appearance => self.open_settings(window, cx),
            Insert => self.insert_after(window, cx),
            Actions => self.toggle_panel(super::Panel::Actions, window, cx),
            Inspector => self.toggle_panel(super::Panel::Properties, window, cx),
            Flowchart => {
                if let Some(draft) = self.document.editable() {
                    self.set_view(View::Flowchart, draft.editor().orientation(), window, cx)
                }
            }
            Fit => self.change_zoom(None, window, cx),
            Earlier | Later | Delete => self.edit_action(command, window, cx),
            Undo => self.undo(window, cx),
            Focus => self.toggle_focus(window, cx),
            Open => self.open_file(window, cx),
            Save | SaveAs => self.save_file(command == SaveAs, window, cx),
            Steps => self.set_view(View::Steps, Orientation::Vertical, window, cx),
            Vertical => self.set_view(View::Flowchart, Orientation::Vertical, window, cx),
            Horizontal => self.set_view(View::Flowchart, Orientation::Horizontal, window, cx),
        }
    }

    pub(super) fn command_palette(
        &self,
        palette: &Palette,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let results = self.matching_commands(palette, cx);
        let title = self.locale.label(["Search commands", "Tìm lệnh"]);
        let body = div()
            .id("command-palette")
            .role(Role::Dialog)
            .aria_label(title)
            .key_context("CommandPalette")
            .occlude()
            .flex()
            .flex_col()
            .w(px(380.))
            .p_3()
            .gap_1()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .child(palette.input.clone())
            .when(results.is_empty(), |body| {
                body.child(
                    self.locale
                        .label(["No matching commands", "Không tìm thấy lệnh"]),
                )
            });
        let has_results = !results.is_empty();
        let commands = div()
            .id("command-results")
            .role(Role::ListBox)
            .aria_label(self.locale.label(["Commands", "Lệnh"]))
            .flex()
            .flex_col()
            .track_scroll(&palette.scroll)
            .max_h(px(300.))
            .overflow_y_scroll()
            .children(
                results
                    .into_iter()
                    .enumerate()
                    .map(|(index, (command, id, label))| {
                        let selected = index == palette.selected;
                        div()
                            .id(id)
                            .role(Role::ListBoxOption)
                            .aria_label(label)
                            .aria_selected(selected)
                            .when(selected, |row| {
                                row.aria_active_descendant().bg(rgb(theme.selection))
                            })
                            .hover(move |style| style.bg(rgb(theme.hover)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .flex_none()
                            .h(px(metrics::BUTTON))
                            .px_2()
                            .child(label)
                            .child(
                                div()
                                    .ml_auto()
                                    .text_color(rgb(theme.muted))
                                    .child(command.shortcut()),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run_command(Some(command), window, cx)
                            }))
                    }),
            );
        let body = body.when(has_results, |body| body.child(commands));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("command-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_palette(window, cx);
                        }),
                    ),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(command: Command, query: &str) -> Option<u8> {
        let &(command, id, labels, aliases) = COMMANDS.iter().find(|row| row.0 == command).unwrap();
        search_rank(&fold_search(query), id, labels, aliases, command.shortcut())
    }

    #[test]
    fn command_search_ranks_bilingual_labels_shortcuts_and_matches() {
        assert!(rank(SaveAs, "Lưu thành") < rank(Save, "lưu"));
        assert_eq!(rank(SaveAs, "Ctrl+Shift+S"), Some(0));
        assert_eq!(rank(Save, "Ctrl+Shift+S"), None);
        assert_eq!(rank(Appearance, "giao dien"), Some(0));
        assert_eq!(rank(Appearance, "view.appearance"), Some(0));
        assert_eq!(rank(Appearance, "co chu"), Some(2));
        assert_eq!(rank(Appearance, "theme"), Some(2));
        assert_eq!(rank(Appearance, "pearance"), Some(3));
        assert_eq!(rank(Appearance, "unknown"), None);
        assert_eq!(rank(Insert, ""), Some(0));
        assert_eq!(Appearance.id(), "view.appearance");
    }

    #[gpui::test]
    fn command_palette_opens_appearance_from_a_vietnamese_query(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("giao dien");
        studio.read_with(cx, |studio, cx| {
            let results = studio.matching_commands(studio.palette.as_ref().unwrap(), cx);
            assert!(results.first().is_some_and(|row| row.0 == Appearance));
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |studio, _| {
            assert!(studio.palette.is_none());
            assert!(studio.settings.is_some());
        });
    }
}
