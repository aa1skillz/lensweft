use super::*;
use crate::style::DIALOG_SCRIM;
use crate::ui::parts::{Button, Density, Parts, Surface};
use lensweft_editor::workflow::column_identity::authoring_provider::MAX_SESSION_SCHEMA_COLUMNS;
use lensweft_runtime::{csv::Delimiter, table_intake::Format};
use table_form::matching::{self, rule_words};

pub(super) struct Page {
    title: String,
    detail: String,
    buttons: Vec<(String, Pick, FocusHandle)>,
    scroll: ScrollHandle,
}

impl Page {
    fn new(
        title: impl Into<String>,
        detail: impl Into<String>,
        options: impl IntoIterator<Item = (String, Pick)>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let buttons = options
            .into_iter()
            .chain([(locale.label(Msg::Cancel).into(), Pick::Cancel)])
            .map(|(label, pick)| (label, pick, cx.focus_handle().tab_stop(true)))
            .collect();
        Self {
            title: title.into(),
            detail: detail.into(),
            buttons,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn reading(locale: Locale, cx: &mut Context<Studio>) -> Self {
        Self::new(
            locale.label(Msg::Source("Inspecting files…", "Đang xem tệp…")),
            "",
            [],
            locale,
            cx,
        )
    }

    pub(super) fn checking_values(line: String, locale: Locale, cx: &mut Context<Studio>) -> Self {
        Self::new(
            locale.label(Msg::Source(
                "Checking comparison columns…",
                "Đang kiểm tra các cột so sánh…",
            )),
            line,
            [],
            locale,
            cx,
        )
    }

    pub(super) fn question(
        question: Question,
        sources: &[Source],
        locale: Locale,
        error: Option<Msg>,
        cx: &mut Context<Studio>,
    ) -> Self {
        let detail = |at: usize| match error {
            Some(error) => format!("{}\n\n{}", sources[at].name, locale.label(error)),
            None => sources[at].name.clone(),
        };
        match question {
            Question::Separator(at) => {
                let choices = Delimiter::ALL
                    .map(|d| (separator(d, locale).to_owned(), Pick::Separator(at, d)));
                Self::new(
                    locale.label(Msg::Source("Choose the separator", "Chọn dấu phân cách")),
                    detail(at),
                    choices,
                    locale,
                    cx,
                )
            }
            Question::Sheet(at, sheets) => {
                let choices = sheets
                    .into_iter()
                    .map(|name| (run_results::readable(&name), Pick::Sheet(at, name)));
                Self::new(
                    locale.label(Msg::Source("Choose the sheet", "Chọn trang tính")),
                    detail(at),
                    choices,
                    locale,
                    cx,
                )
            }
        }
    }

    pub(super) fn review(visit: &Visit, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let mut summary = visit
            .sources
            .iter()
            .zip(&visit.tables)
            .map(|(source, table)| {
                let format = match &table.format {
                    Format::Csv {
                        delimiter,
                        encoding,
                    } => format!("{} · {}", encoding.id(), separator(*delimiter, locale)),
                    Format::Excel { sheet } => run_results::readable(sheet),
                };
                let mut names = table
                    .columns
                    .iter()
                    .take(4)
                    .map(|name| run_results::readable(&name[..name.floor_char_boundary(40)]))
                    .collect::<Vec<_>>()
                    .join(", ");
                if table.columns.len() > 4 {
                    names.push_str(", …");
                }
                format!("{} · {}\n{}", source.name, format, names)
            })
            .collect::<Vec<_>>();
        if visit.tables.iter().any(Table::above_schema_limit) {
            let limit = locale.quantity(MAX_SESSION_SCHEMA_COLUMNS);
            for (source, table) in visit.sources.iter().zip(&visit.tables) {
                if table.above_schema_limit() {
                    let name = &source.name;
                    let count = locale.quantity(table.columns.len());
                    summary.push(match locale {
                        Locale::En => format!("{name} has {count} columns. Compare supports up to {limit} columns per file."),
                        Locale::Vi => format!("{name} có {count} cột. Có thể so sánh tối đa {limit} cột mỗi tệp."),
                    });
                }
            }
            return Self::new(locale.label(COMPARE), summary.join("\n\n"), [], locale, cx);
        }
        let mut options = Vec::new();
        if let Some(advice) = &visit.advice {
            let mut line = advice.line.clone();
            if let Some(percent) = advice.percentage {
                line.push_str(&format!(" · {percent}%"));
            }
            summary.push(line);
            if !advice.keys.is_empty() {
                options.push((
                    say("Create comparison", "Tạo bước so sánh").to_owned(),
                    Pick::Apply(advice.keys.clone()),
                ));
            }
            if let Some((name, keys)) = &advice.rule {
                options.push((name.clone(), Pick::Apply(keys.clone())));
                if !advice.keys.is_empty() {
                    summary.push(key_words(keys, locale));
                }
                if let Some(line) = &advice.after {
                    summary.push(line.clone());
                }
            }
            if let Some(info) = &advice.info {
                summary.push(info.clone());
            }
        }
        if options.is_empty()
            && let [a, b] = visit.tables.as_slice()
            && let Some(key) = inspect::guess([a, b])
        {
            let name = &key.0[0];
            let label = say("Unverified key", "Cột ghép chưa xác minh");
            summary.push(format!("{label} · {}", run_results::readable(name)));
            options.push((
                say("Use this key", "Dùng cột ghép này").into(),
                Pick::Apply(vec![key]),
            ));
        }
        if let Some((_, Pick::Apply(key))) = options.first() {
            summary.push(coverage(visit, key, locale));
        }
        options.push((
            say("Choose another key", "Chọn cột ghép khác").into(),
            Pick::ReviewKey,
        ));
        Self::new(
            locale.label(COMPARE),
            summary.join("\n\n"),
            options,
            locale,
            cx,
        )
    }

    pub(super) fn review_manual(
        visit: &Visit,
        key: Vec<Choice>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let coverage = coverage(visit, &key, locale);
        Self::new(
            locale.label(COMPARE),
            coverage,
            [(
                locale
                    .label(Msg::Source("Create comparison", "Tạo bước so sánh"))
                    .into(),
                Pick::Apply(key),
            )]
            .into_iter()
            .chain(suggestion_button(visit, locale)),
            locale,
            cx,
        )
    }

    #[cfg(test)]
    pub(super) fn detail(&self) -> &str {
        &self.detail
    }

    pub(super) fn key(
        visit: &Visit,
        side: usize,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let choices = visit.tables[side].columns.iter().map(|name| {
            (
                run_results::readable(name),
                Pick::KeyColumn(side, name.clone()),
            )
        });
        Self::new(
            locale.label(Msg::Source("Choose the key column", "Chọn cột ghép")),
            &visit.sources[side].name,
            choices.chain(suggestion_button(visit, locale)),
            locale,
            cx,
        )
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.buttons[0].2, cx);
    }

    pub(super) fn pick(&self, index: usize) -> Option<Pick> {
        self.buttons.get(index).map(|(_, pick, _)| pick.clone())
    }
}

fn suggestion_button(visit: &Visit, locale: Locale) -> Option<(String, Pick)> {
    visit.has_suggestion().then(|| {
        (
            locale
                .label(Msg::Source("Use the suggestion", "Dùng gợi ý"))
                .into(),
            Pick::UseSuggestion,
        )
    })
}

fn pair_words(([left, right], rule): &Choice, locale: Locale) -> String {
    let left_readable = run_results::readable(left);
    let name = if left == right {
        left_readable
    } else {
        format!("{left_readable} = {}", run_results::readable(right))
    };
    format!("{name} · {}", rule_words(*rule, locale))
}

fn key_words(key: &[Choice], locale: Locale) -> String {
    let title = locale.label(Msg::Source("Key", "Khóa"));
    let names = key
        .iter()
        .map(|choice| pair_words(choice, locale))
        .collect::<Vec<_>>();
    format!("{title} · {}", names.join(" + "))
}

fn coverage(visit: &Visit, key: &[Choice], locale: Locale) -> String {
    let [left, right] = visit.tables.as_slice() else {
        return String::new();
    };
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let (values, counts) = author::value_plan([left, right], key, visit.suggested_values());
    let mut lines = vec![key_words(key, locale)];
    if values.is_empty() {
        lines.push(
            say(
                "Only missing rows will be found.",
                "Chỉ phát hiện các hàng bị thiếu.",
            )
            .to_owned(),
        );
    } else {
        lines.push(say("Columns compared", "Các cột được so sánh").to_owned());
        lines.extend(values.iter().map(|choice| pair_words(choice, locale)));
    }
    let columns =
        [left, right].map(|table| table.columns.iter().map(String::as_str).collect::<Vec<_>>());
    lines.push(String::new());
    lines.extend(matching::omitted_words(
        columns.each_ref().map(Vec::as_slice),
        &counts,
        locale,
    ));
    lines.push(String::new());
    lines.push(say(
        "Rows are matched by key regardless of order. Rows with a blank key are shown as present in one file only.",
        "Các hàng được ghép theo khóa, không phụ thuộc thứ tự. Hàng có khóa trống được báo là chỉ có trong một tệp.",
    ).to_owned());
    if [left, right]
        .iter()
        .any(|table| matches!(table.format, Format::Excel { .. }))
    {
        lines.push(
            say(
                "Excel comparison uses cell values. Absent cells read as blank.",
                "So sánh Excel dùng giá trị ô. Ô không có dữ liệu được đọc là ô trống.",
            )
            .to_owned(),
        );
    }
    lines.join("\n")
}

fn separator(delimiter: Delimiter, locale: Locale) -> &'static str {
    locale.label(match delimiter {
        Delimiter::Comma => Msg::Source("Comma (,)", "Dấu phẩy (,)"),
        Delimiter::Semicolon => Msg::Source("Semicolon (;)", "Dấu chấm phẩy (;)"),
        Delimiter::Tab => Msg::Source("Tab", "Tab"),
        Delimiter::Pipe => Msg::Source("Pipe (|)", "Dấu gạch đứng (|)"),
    })
}

impl Studio {
    pub(in crate::studio) fn compare_files_button(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self.locale.label(COMPARE);
        Parts::new(theme, Density::Compact)
            .action("home-compare-files", Button::Secondary, label)
            .debug_selector(|| "home-compare-files".into())
            .aria_keyshortcuts("Control+Shift+O")
            .track_focus(&self.compare_files_focus)
            .child(label)
            .on_click(cx.listener(|studio, _, window, cx| studio.choose_comparison(window, cx)))
    }

    pub(in crate::studio) fn with_home_drop(
        &self,
        screen: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.file_drop_zone(
            div().id("home-file-drop").size_full().relative(),
            None,
            true,
            cx,
        )
        .on_action(
            cx.listener(|studio, _: &CompareFiles, window, cx| {
                studio.choose_comparison(window, cx)
            }),
        )
        .child(screen)
        .children(self.drop_message(true))
        .into_any_element()
    }

    pub(in crate::studio) fn file_drop_zone(
        &self,
        target: Stateful<Div>,
        gap: Option<InsertionSlot>,
        home: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme();
        let precise = gap.is_some();
        target
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                if precise {
                    style.bg(rgb(theme.selection))
                } else {
                    style
                }
            })
            .on_drag_move(cx.listener(
                move |studio, event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    if precise {
                        return;
                    }
                    let paths = event.drag(cx).paths();
                    let message = match kinds(paths, false) {
                        Ok(_) if paths.len() == 1 => {
                            Msg::Source("Drop to add a read step", "Thả để thêm bước đọc tệp")
                        }
                        Ok(_) => {
                            Msg::Source("Drop to compare both files", "Thả để so sánh hai tệp")
                        }
                        Err(message) => message,
                    };
                    let hint = (home, message);
                    if event.bounds.contains(&event.event.position)
                        && studio.drop_hint != Some(hint)
                        && studio.intake_destination(None, cx).is_some()
                    {
                        studio.drop_hint = Some(hint);
                        cx.notify();
                    } else if !event.bounds.contains(&event.event.position)
                        && studio.drop_hint.is_some()
                    {
                        studio.drop_hint = None;
                        cx.notify();
                    }
                },
            ))
            .on_drop(
                cx.listener(move |studio, paths: &ExternalPaths, window, cx| {
                    studio.drop_paths(paths, gap.clone(), window, cx);
                }),
            )
    }

    pub(in crate::studio) fn drop_message(&self, home: bool) -> Option<Stateful<Div>> {
        let (in_home, message) = self.drop_hint?;
        if in_home != home {
            return None;
        }
        let words = self.locale.label(message);
        let theme = self.theme();
        Some(
            div()
                .id("file-drop-message")
                .debug_selector(|| "file-drop-message".into())
                .absolute()
                .top(px(metrics::SPACE_16))
                .left(px(metrics::SPACE_16))
                .p_2()
                .role(Role::Label)
                .aria_label(words)
                .bg(rgb(theme.panel))
                .text_color(rgb(theme.ink))
                .border_1()
                .border_color(rgb(theme.border))
                .child(words),
        )
    }

    pub(in crate::studio) fn intake_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let visit = self.drop_visit.as_ref()?;
        let page = &visit.page;
        let parts = Parts::new(self.theme(), Density::Compact);
        let title = page.title.clone();
        let buttons =
            page.buttons
                .iter()
                .enumerate()
                .map(|(at, (label, pick, focus))| {
                    let kind = if at == 0 && !matches!(pick, Pick::Cancel) {
                        Button::Primary
                    } else {
                        Button::Secondary
                    };
                    parts
                        .action(("intake-choice", at), kind, label.clone())
                        .debug_selector(move || format!("intake-choice-{at}"))
                        .track_focus(focus)
                        .whitespace_normal()
                        .child(label.clone())
                        .on_click(cx.listener(move |studio, _, window, cx| {
                            studio.intake_pick(at, window, cx)
                        }))
                });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(DIALOG_SCRIM))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    parts
                        .surface("file-intake", Surface::Dialog, title.clone())
                        .role(Role::Dialog)
                        .aria_label(title.clone())
                        .w_full()
                        .max_w(px(480.))
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .gap(px(metrics::SPACE_12))
                        .p(px(metrics::SPACE_16))
                        .capture_key_down(cx.listener(Self::intake_key))
                        .child(parts.section("file-intake-title", title))
                        .child(
                            div()
                                .id("file-intake-scroll")
                                .overflow_y_scroll()
                                .track_scroll(&page.scroll)
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .when(!page.detail.is_empty(), |pane| {
                                    pane.child(
                                        div()
                                            .id("file-intake-detail")
                                            .role(Role::Label)
                                            .aria_label(page.detail.clone())
                                            .whitespace_normal()
                                            .child(page.detail.clone()),
                                    )
                                })
                                .children(buttons),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn intake_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = self.drop_visit.as_ref() else {
            return;
        };
        let buttons = &visit.page.buttons;
        let current = buttons
            .iter()
            .position(|(_, _, focus)| focus.is_focused(window))
            .unwrap_or(0);
        let last = buttons.len() - 1;
        let next = match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                window.prevent_default();
                self.intake_pick(last, window, cx);
                return;
            }
            "enter" | "space" => {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held {
                    self.intake_pick(current, window, cx);
                }
                return;
            }
            "tab" if event.keystroke.modifiers.shift => (current + last) % buttons.len(),
            "up" => (current + last) % buttons.len(),
            "tab" | "down" => (current + 1) % buttons.len(),
            _ => return,
        };
        cx.stop_propagation();
        window.prevent_default();
        window.focus(&buttons[next].2, cx);
        visit
            .page
            .scroll
            .scroll_to_item(next + usize::from(!visit.page.detail.is_empty()));
        cx.notify();
    }
}
