//! What can be done with Results, behind two quiet icons: how to look at them,
//! and how to take them along.
use super::*;
use crate::studio::choices::Separator;
use crate::ui::parts::{Button, Density, Parts, State};
use gpui::{Anchor, anchored, deferred};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum SheetMenu {
    View,
    Export,
}

/// The most entries that one of them can have.
pub(in crate::studio) const ENTRIES: usize = 9;

type Act = Rc<dyn Fn(&mut Studio, &mut Window, &mut Context<Studio>)>;

struct Entry {
    id: String,
    icon: Option<Icon>,
    words: SharedString,
    /// Said more quietly behind the words.
    more: Option<SharedString>,
    /// One of several, or on and off.
    on: Option<bool>,
    /// A line above it.
    parts: bool,
    /// Why it cannot be chosen now.
    off: Option<SharedString>,
    act: Act,
}

impl Entry {
    fn new(
        id: impl Into<String>,
        words: impl Into<SharedString>,
        act: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon: None,
            words: words.into(),
            more: None,
            on: None,
            parts: false,
            off: None,
            act: Rc::new(act),
        }
    }

    fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    fn on(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    fn more(mut self, more: impl Into<SharedString>) -> Self {
        self.more = Some(more.into());
        self
    }

    fn parts(mut self) -> Self {
        self.parts = true;
        self
    }
}

impl Studio {
    fn sheet_entries(&self, results: &Results, menu: SheetMenu, cx: &App) -> Vec<Entry> {
        match menu {
            SheetMenu::View => self.view_entries(results, cx),
            SheetMenu::Export => self.export_entries(results, cx),
        }
    }

    fn view_entries(&self, results: &Results, cx: &App) -> Vec<Entry> {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let shows = |page: Page| results.page == page;
        let output = shows(Page::Results);
        let mut entries = Vec::new();
        if results.differences().is_some() {
            let views = [
                (
                    "result-view-differences",
                    say("Differences", "Chỗ khác nhau"),
                    Icon::Equal,
                    false,
                ),
                (
                    "result-view-table",
                    say("Whole table", "Cả bảng"),
                    Icon::Table,
                    true,
                ),
            ];
            for (id, words, icon, plain) in views {
                let on = output && self.plain_comparison == plain;
                let entry = Entry::new(id, words, move |s, w, c| {
                    s.plain_comparison = plain;
                    s.choose_results_page(Page::Results, w, c);
                });
                entries.push(entry.icon(icon).on(on));
            }
        } else {
            let entry = Entry::new(
                "results-tab-results",
                say("Output", "Đầu ra"),
                |s, w, c| {
                    let answer = { s.results.as_ref() }
                        .filter(|results| !matches!(results.item, Some(Item::Output(_))))
                        .and_then(Results::answered);
                    s.choose_results_page(Page::Results, w, c);
                    if let Some(at) = answer {
                        s.choose_result_item(Item::Output(at), w, c);
                    }
                },
            );
            let on = output && !matches!(results.item, Some(Item::Rows(_)));
            entries.push(entry.icon(Icon::ViewMenu).on(on));
        }
        let steps = Entry::new(
            "results-tab-steps",
            say("Activity", "Hoạt động"),
            |s, w, c| {
                s.choose_results_page(Page::Steps, w, c);
            },
        );
        entries.push(steps.icon(Icon::Log).on(shows(Page::Steps)));
        let earlier = Entry::new(
            "results-tab-earlier",
            say("Earlier runs", "Lượt chạy trước"),
            |s, w, c| s.choose_results_page(Page::Earlier, w, c),
        );
        entries.push(earlier.icon(Icon::Clock).on(shows(Page::Earlier)));
        if output && results.folds() {
            let list = Entry::new(
                "results-toggle-list",
                say("All results of the run", "Mọi kết quả của lượt chạy"),
                |s, w, c| {
                    if let Some(results) = &mut s.results {
                        results.show_items = !results.show_items;
                        results.show_item();
                        // The arrows go through the list at once.
                        let shown = results.item.filter(|_| results.show_items);
                        if let Some(focus) = shown.and_then(|item| results.item_focus(item)) {
                            w.focus(focus, c);
                        }
                        c.notify();
                    }
                },
            );
            let list = list.icon(Icon::List).on(results.shows_item_list()).parts();
            entries.push(list.more(results.folded_item_words(self.locale)));
        }
        if output && !self.last_run_is_old() && self.in_memory.is_none() {
            let pinned = !self.sheet.follow[lower_panel::Tab::Results as usize];
            let pin = Entry::new(
                "results-follow",
                say("Keep showing this result", "Giữ kết quả này"),
                |s, w, c| s.pin_selection(lower_panel::Tab::Results, w, c),
            );
            let pin = pin.icon(Icon::Pin).on(pinned);
            entries.push(if results.folds() { pin } else { pin.parts() });
        }
        if output
            && self.in_memory.is_none()
            && let Some(check) = results.input_check()
            && check.group != 0
        {
            let rows = row_words(check.counts()[0], self.locale);
            let label = format!(
                "{}, {}",
                say("Copy whole table", "Sao chép toàn bộ bảng"),
                rows
            );
            entries.push(
                Entry::new("copy-all-input", label, |s, _, c| {
                    if s.in_memory.is_none()
                        && let Some(r) = s.results.as_ref()
                        && let Some(check) = r.input_check()
                        && let Some(Cells::Few { names, rows }) =
                            few_cells(&r.report, &r.report.tables[check.input])
                    {
                        s.copy_visible(result_export::View::new(names, rows.into_iter()), None, c);
                    }
                })
                .icon(Icon::ClipboardWrite),
            );
        } else if output
            && self.in_memory.is_none()
            && results.projected(self.plain_comparison, cx)
            && let Some(at) = results.open_table()
            && let Value::Table(t) = &results.report.outputs[at].1
        {
            let rows = row_words(t.rows().len(), self.locale);
            let label = format!(
                "{}, {}",
                say("Copy whole table", "Sao chép toàn bộ bảng"),
                rows
            );
            entries.push(
                Entry::new("copy-all-output", label, |s, _, c| s.copy_open_result(c))
                    .icon(Icon::ClipboardWrite),
            );
        }
        entries
    }

    fn export_entries(&self, results: &Results, cx: &App) -> Vec<Entry> {
        if self.result_export.active.is_some() {
            return vec![
                Entry::new(
                    "run-export-cancel",
                    self.locale.label(self.result_export.cancel_label()),
                    |s, _, c| s.cancel_result_save(c),
                )
                .icon(Icon::Close),
            ];
        }
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let table = results.open_table().is_some() || results.input_check().is_some();
        // How its values are set apart belongs to the CSV file alone.
        let mut csv = Vec::new();
        if table {
            let both =
                results.open_table().is_some() && results.projected(self.plain_comparison, cx);
            if both
                && let Some(at) = results.open_table()
                && let Value::Table(table) = &results.report.outputs[at].1
            {
                csv.push(
                    Entry::new(
                        "run-export-save",
                        say("Save whole table as CSV…", "Lưu toàn bộ bảng thành CSV…"),
                        |s, w, c| s.save_whole_table(w, c),
                    )
                    .icon(Icon::Table)
                    .more(row_words(table.rows().len(), self.locale)),
                );
            }
            let save = Entry::new(
                if both {
                    "run-export-visible"
                } else {
                    "run-export-save"
                },
                if both {
                    say("Save this view as CSV…", "Lưu phần đang xem thành CSV…")
                } else {
                    say("Save as CSV…", "Lưu thành CSV…")
                },
                |s, w, c| s.save_open_result(w, c),
            );
            let rows = results
                .visible_count(self.plain_comparison, cx)
                .unwrap_or_default();
            csv.push(save.icon(Icon::Table).more(row_words(rows, self.locale)));
            for one in Separator::ALL {
                let (_, name) = one.words();
                let id = format!("run-export-{}", one.code());
                let entry = Entry::new(id, self.locale.label(name), move |s, _, c| {
                    s.choose(|choices| choices.separator = one);
                    c.notify();
                });
                csv.push(entry.on(self.choices.separator == one));
            }
        }
        let mut whole = Vec::new();
        if results.export_source().is_some() {
            let workbook = Entry::new(
                "run-export-workbook",
                say("Save as Excel…", "Lưu thành Excel…"),
                |s, w, c| s.save_open_workbook(w, c),
            );
            let count = results
                .held()
                .and_then(|(report, at)| match &report.outputs[at].1 {
                    Value::Table(t) => Some(t.rows().len()),
                    _ => None,
                });
            let workbook = if let Some(n) = count {
                workbook.more(row_words(n, self.locale))
            } else {
                workbook
            };
            whole.push(workbook.icon(Icon::Spreadsheet));
        }
        if matches!(results.item, Some(Item::Output(_))) {
            let copy = match table {
                true => say("Copy table", "Sao chép bảng"),
                false => say("Copy", "Sao chép"),
            };
            let copy = if results.projected(self.plain_comparison, cx)
                && let Some(at) = results.open_table()
                && let Value::Table(t) = &results.report.outputs[at].1
            {
                format!(
                    "{}, {}",
                    say("Copy whole table", "Sao chép toàn bộ bảng"),
                    row_words(t.rows().len(), self.locale)
                )
            } else {
                copy.to_owned()
            };
            let mut copy = Entry::new("run-export-copy", copy, |s, _, c| s.copy_open_result(c));
            copy.off = results.too_large_to_copy.then(|| {
                say(
                    "Too large to copy. Save it as CSV.",
                    "Bảng quá lớn để sao chép. Hãy lưu thành CSV.",
                )
                .into()
            });
            whole.push(copy.icon(Icon::ClipboardWrite));
        }
        // A comparison is more than one table, and only a workbook has it all.
        let (mut entries, after) = match results.differences().is_some() {
            true => (whole, csv),
            false => (csv, whole),
        };
        let parted = !entries.is_empty();
        let mut after = after.into_iter();
        entries.extend(
            after
                .next()
                .map(|one| if parted { one.parts() } else { one }),
        );
        entries.extend(after);
        entries
    }

    pub(in crate::studio) fn close_sheet_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.sheet.menu.take() else {
            return false;
        };
        window.focus(&self.sheet.menus[menu as usize], cx);
        cx.notify();
        true
    }

    fn choose_in_sheet_menu(&mut self, at: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.sheet.menu else {
            return;
        };
        let entries = { self.results.as_ref() }.map(|r| self.sheet_entries(r, menu, cx));
        let Some(entry) = entries.and_then(|mut all| (at < all.len()).then(|| all.remove(at)))
        else {
            return;
        };
        if entry.off.is_some() {
            return;
        }
        // A choice of how, not a thing to do: the menu stays to see it.
        let stays = menu == SheetMenu::Export && entry.on.is_some();
        if !stays {
            self.close_sheet_menu(w, cx);
        }
        (entry.act)(self, w, cx);
        cx.notify();
    }

    /// The icon with its menu. It opens over the workflow, from the lower edge
    /// of the window there is always more room above.
    pub(in crate::studio) fn sheet_menu(
        &self,
        results: &Results,
        menu: SheetMenu,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let locale = self.locale;
        let copy = results.input_check().is_none()
            && menu == SheetMenu::Export
            && results.export_source().is_none()
            && self.result_export.active.is_none();
        let (id, icon, words) = match menu {
            SheetMenu::View => (
                "results-view-menu",
                Icon::More,
                Msg::Source("What to show", "Phần hiển thị"),
            ),
            SheetMenu::Export => (
                "results-export-menu",
                if copy {
                    Icon::ClipboardWrite
                } else {
                    Icon::Save
                },
                Msg::Source("Save or copy", "Lưu hoặc sao chép"),
            ),
        };
        let words = locale.label(words);
        let running = self.in_memory.is_some();
        let entries = self.sheet_entries(results, menu, cx);
        if entries.is_empty() {
            return None;
        }
        let open = self.sheet.menu == Some(menu);
        let parts = Parts::new(theme, Density::Compact);
        let parts = match running && menu == SheetMenu::Export {
            true => parts.state(State::Disabled(
                locale.label(Msg::Source("Wait for the new results", "Chờ kết quả mới")),
            )),
            false => parts,
        };
        let label = if copy {
            locale.label(Msg::Source("Copy", "Sao chép"))
        } else {
            locale.label(Msg::Source("Save", "Lưu"))
        };
        let named = menu == SheetMenu::Export && width >= super::view::NAMED_ACTIONS;
        let button = parts
            .action(id, if named { Button::Quiet } else { Button::Icon }, words)
            .debug_selector(move || id.into())
            .track_focus(&self.sheet.menus[menu as usize])
            .aria_expanded(open)
            .when(open, |button| button.bg(rgb(theme.hover)))
            // One that waits says why in its own tooltip.
            .when(!open && parts.state.available(), |button| {
                button.tooltip(commands::tip(theme, words))
            })
            .when(named, |button| button.px_1().child(label))
            .when(!named, |button| button.child(icon.glyph(theme.muted)));
        let button = button.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &gpui::MouseDownEvent, _, c| {
                // The same press just closed it. The click has it to close.
                if s.sheet.menu_let_go.take() == Some((menu, e.position)) {
                    s.sheet.menu = Some(menu);
                    c.notify();
                }
            }),
        );
        let button = match parts.state.available() {
            true => in_memory_run::pressed(button, cx, move |s, w, c| {
                if s.sheet.menu == Some(menu) {
                    s.close_sheet_menu(w, c);
                } else {
                    s.sheet.menu = Some(menu);
                    w.focus(&s.sheet.entries[0], c);
                    c.notify();
                }
            }),
            false => button,
        };
        let list = open.then(|| {
            let count = entries.len();
            let rows =
                entries.into_iter().enumerate().map(|(at, entry)| {
                    let Entry {
                        id,
                        icon,
                        words,
                        more,
                        on,
                        parts,
                        off,
                        ..
                    } = entry;
                    let more = off.clone().or(more);
                    let quiet = off.is_some();
                    let selector = id.clone();
                    let row =
                        button_base(theme, SharedString::from(id))
                            .debug_selector(move || selector.clone())
                            .role(Role::MenuItem)
                            .aria_label(words.clone())
                            .when_some(on, |row, on| row.aria_toggled(toggled(on)))
                            .when_some(more.clone(), |row, more| row.aria_description(more))
                            .track_focus(&self.sheet.entries[at])
                            .min_h(px(30.))
                            .py(px(4.))
                            .px_2()
                            .gap_2()
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .hover(move |row| row.bg(rgb(theme.hover)))
                            .when(quiet, |row| row.text_color(rgb(theme.muted)))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(16.))
                                    .children(icon.map(|icon| icon.glyph(theme.muted))),
                            )
                            .child(div().flex_1().min_w_0().child(words).children(more.map(
                                |more| {
                                    div()
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.muted))
                                        .whitespace_normal()
                                        .child(more)
                                },
                            )))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(16.))
                                    .when(on == Some(true), |mark| {
                                        mark.child(Icon::Check.glyph(theme.ink))
                                    }),
                            );
                    let row = in_memory_run::pressed(row, cx, move |s, w, c| {
                        s.choose_in_sheet_menu(at, w, c)
                    });
                    div()
                        .when(parts, |row| {
                            row.mt_1()
                                .pt_1()
                                .border_t_1()
                                .border_color(rgb(theme.border))
                        })
                        .child(row)
                });
            let panel = div()
                .id("sheet-menu")
                .debug_selector(|| "sheet-menu".into())
                .role(Role::Menu)
                .aria_label(words)
                .key_context("SheetMenu")
                .w(px(272.))
                .p_1()
                .flex()
                .flex_col()
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.workspace))
                .text_color(rgb(theme.ink))
                .text_size(px(metrics::BODY))
                .shadow(theme.lifted())
                .occlude()
                .on_mouse_down_out(cx.listener(move |s, e: &gpui::MouseDownEvent, w, c| {
                    s.close_sheet_menu(w, c);
                    s.sheet.menu_let_go = Some((menu, e.position));
                }))
                .on_action(cx.listener(|s, _: &Dismiss, w, c| {
                    s.close_sheet_menu(w, c);
                    c.stop_propagation();
                }))
                .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                    let at = { s.sheet.entries.iter() }.position(|entry| entry.is_focused(w));
                    let at = at.unwrap_or(0);
                    let next = match e.keystroke.key.as_str() {
                        "down" => (at + 1) % count,
                        "up" => (at + count - 1) % count,
                        "home" => 0,
                        "end" => count - 1,
                        "tab" => {
                            s.close_sheet_menu(w, c);
                            return;
                        }
                        _ => return,
                    };
                    w.focus(&s.sheet.entries[next], c);
                    w.prevent_default();
                    c.stop_propagation();
                    c.notify();
                }))
                .children(rows);
            div().absolute().top(px(-6.)).right_0().size_0().child(
                deferred(
                    anchored()
                        .anchor(Anchor::BottomRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                )
                .with_priority(1),
            )
        });
        Some(div().relative().flex_none().child(button).children(list))
    }
}
