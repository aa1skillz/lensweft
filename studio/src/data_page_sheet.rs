//! A read-only view of the current document and its retained run.
use super::*;
use crate::ui::{
    parts::{Button, Density, Parts},
    rows::RowsView,
};
use gpui_component::{
    description_list::DescriptionList,
    list::ListItem,
    resizable::{h_resizable, resizable_panel},
    tree::{TreeItem, TreeState, tree},
};
use view::say;

pub(in crate::studio) struct Overview {
    tree: Entity<TreeState>,
    room: Rc<Cell<Pixels>>,
    _watch: Subscription,
    back: FocusHandle,
    toggle: FocusHandle,
    selected: Option<Id>,
    steps: Vec<(Id, String, FocusHandle)>,
    pub(super) rows: Option<RowsView>,
    facts: Option<RowsView>,
    caption: String,
    facts_caption: String,
    showing_facts: bool,
}

fn sample_rows(cells: &Cells) -> Vec<&[String]> {
    match cells {
        Cells::Few { rows, .. } => rows.iter().take(SAMPLE).map(Vec::as_slice).collect(),
        Cells::Result(report, index) => {
            let Value::Table(table) = &report.outputs[*index].1 else {
                return Vec::new();
            };
            table
                .rows()
                .iter()
                .take(SAMPLE)
                .map(|row| row.cells())
                .collect()
        }
        Cells::Table(table) => table
            .rows()
            .iter()
            .take(SAMPLE)
            .map(|row| row.cells())
            .collect(),
    }
}

fn column_facts(cells: &Cells, locale: Locale) -> Cells {
    let rows = sample_rows(cells);
    let names = ["Column", "Type", "Empty", "Distinct"];
    let names = if locale == Locale::En {
        names
    } else {
        ["Cột", "Kiểu", "Trống", "Khác nhau"]
    };
    let kinds: Vec<_> = match cells {
        Cells::Result(report, at) => match &report.outputs[*at].1 {
            Value::Table(table) => table.columns().map(|c| c.ty).collect(),
            _ => vec![],
        },
        _ => vec![],
    };
    let rows = cells
        .names()
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if sensitive(name) {
                return vec![
                    (*name).to_owned(),
                    hidden(locale),
                    hidden(locale),
                    hidden(locale),
                ];
            }
            let values = rows.iter().filter_map(|row| row.get(i));
            let empty = values.clone().filter(|value| value.is_empty()).count();
            let distinct = values
                .filter(|value| !value.is_empty())
                .collect::<HashSet<_>>()
                .len();
            let kind = kinds.get(i).copied();
            vec![
                (*name).to_owned(),
                kind.map_or("—", |ty| type_words(ty, locale)).to_owned(),
                empty.to_string(),
                distinct.to_string(),
            ]
        })
        .collect();
    Cells::Few {
        names: names.map(str::to_owned).into(),
        rows,
    }
}

// Keep ordinary tables by reference. For mixed tables build a safe projection
// before Kit measures, sorts or exposes any cell.
fn display_cells(cells: Cells, locale: Locale) -> Cells {
    let names = cells.names();
    let mask = names.iter().map(|name| sensitive(name)).collect::<Vec<_>>();
    if !mask.iter().any(|v| *v) {
        return cells;
    }
    let names = names.into_iter().map(str::to_owned).collect();
    let project = |row: &[String]| {
        row.iter()
            .zip(&mask)
            .map(|(cell, secret)| {
                if *secret {
                    hidden(locale)
                } else {
                    run_results::excerpt(cell, false)
                }
            })
            .collect()
    };
    let rows = match &cells {
        Cells::Few { rows, .. } => rows.iter().map(|row| project(row)).collect(),
        Cells::Result(report, i) => match &report.outputs[*i].1 {
            Value::Table(t) => t.rows().iter().map(|r| project(r.cells())).collect(),
            _ => vec![],
        },
        Cells::Table(t) => t.rows().iter().map(|r| project(r.cells())).collect(),
    };
    Cells::Few { names, rows }
}

impl Studio {
    pub(super) fn open_data_overview(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.variables.is_some() || self.saved_value_holds(w, c) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let rows = listed(draft);
        let selected = self
            .data
            .0
            .as_ref()
            .and_then(|p| p.chosen.clone())
            .or_else(|| rows.first().map(|(_, v)| v.id.clone()));
        let structure = self.data.0.as_ref().map(|p| &p.structure);
        let vars = draft.document().variables();
        let mut items = Vec::new();
        for part in Part::ORDER {
            let group = match part {
                Part::Asked => say(self.locale, "Asks for", "Cần cung cấp"),
                Part::Config => say(self.locale, "Saved values", "Giá trị lưu sẵn"),
                Part::Variables => say(self.locale, "In this workflow", "Trong quy trình này"),
                Part::Outputs => say(self.locale, "Gives back", "Trả về"),
                Part::Unused => say(self.locale, "Not used", "Không dùng đến"),
            };
            let children: Vec<_> = rows
                .iter()
                .filter(|(p, v)| {
                    *p == part && !structure.is_some_and(|shape| shape.parents.contains_key(&v.id))
                })
                .map(|(_, v)| {
                    let item = TreeItem::new(v.id.as_str().to_owned(), v.name.clone());
                    if let Some(row) = structure.and_then(|shape| shape.loops.get(&v.id)) {
                        let fields = row
                            .fields
                            .iter()
                            .filter_map(|id| vars.iter().find(|v| v.id == *id))
                            .map(|field| {
                                TreeItem::new(field.id.as_str().to_owned(), field.name.clone())
                            })
                            .collect::<Vec<_>>();
                        item.children(fields).expanded(
                            self.data
                                .0
                                .as_ref()
                                .is_some_and(|page| page.loop_open(&v.id, draft)),
                        )
                    } else {
                        item
                    }
                })
                .collect();
            if !children.is_empty() {
                items.push(
                    TreeItem::new(format!("section/{part:?}"), group)
                        .children(children)
                        .expanded(true),
                );
            }
        }
        self.open_variables(w, c);
        let Some(form) = &mut self.variables else {
            return;
        };
        let tree = c.new(|c| TreeState::new(c).items(items));
        let watch = c.observe_in(&tree, w, |s, tree, w, c| {
            let Some(item) = tree.read(c).selected_item().filter(|i| !i.is_folder()) else {
                return;
            };
            if let Ok(id) = Id::new(&item.id) {
                s.inspect_data(id, w, c);
            }
        });
        form.overview = Some(Overview {
            tree: tree.clone(),
            room: Rc::new(Cell::new(px(0.))),
            _watch: watch,
            back: c.focus_handle().tab_stop(true),
            toggle: c.focus_handle().tab_stop(true),
            selected: None,
            steps: vec![],
            rows: None,
            facts: None,
            caption: String::new(),
            facts_caption: String::new(),
            showing_facts: false,
        });
        tree.update(c, |state, c| {
            if let Some(id) = &selected {
                let key: SharedString = id.as_str().to_owned().into();
                state.reveal_item(&key, gpui::ScrollStrategy::Center, c);
                state.set_selected_index(state.index_of(&key), c);
            }
            state.focus(w, c);
        });
        if let Some(id) = selected {
            self.inspect_data(id, w, c);
        }
        c.notify();
    }

    fn inspect_data(&mut self, id: Id, w: &mut Window, c: &mut Context<Self>) {
        if self
            .variables
            .as_ref()
            .and_then(|f| f.overview.as_ref())
            .is_none_or(|page| page.selected.as_ref() == Some(&id))
        {
            return;
        }
        let total = self.data_rows(&id);
        let cells = self
            .kept_table(&id)
            .filter(|_| !self.hidden_data(&id))
            .and_then(|(report, at)| match at {
                Some(at) => Some(Cells::Result(report, at)),
                None => results::first_cells(&report, &id),
            });
        let locale = self.locale;
        let note = self.about_the_last_run(&id);
        let mut steps = vec![];
        if let Some(draft) = self.document.editable()
            && let Some(around) = uses(draft.document()).get(&id)
        {
            for (relation, nodes) in [
                (say(locale, "Made by", "Tạo bởi"), &around.writers),
                (say(locale, "Used by", "Dùng bởi"), &around.readers),
            ] {
                for node in nodes {
                    let title = draft.localized_title(node, locale);
                    let number = Self::step_number(draft, node.id()).unwrap_or_default();
                    steps.push((
                        node.id().clone(),
                        format!("{relation}  {title}  #{number}"),
                        c.focus_handle().tab_stop(true),
                    ));
                }
            }
        }
        let Some(page) = self.variables.as_mut().and_then(|f| f.overview.as_mut()) else {
            return;
        };
        page.steps = steps;
        page.selected = Some(id);
        page.showing_facts = false;
        page.facts = None;
        page.caption.clear();
        page.rows = cells.map(|cells| {
            let count = cells.count();
            let cols = cells.names().len();
            let total = total.unwrap_or(count);
            let rows = results::first_rows_words(count, total, locale);
            let sample = results::first_rows_words(count.min(SAMPLE), total, locale);
            let columns = match (locale, cols) {
                (Locale::En, 1) => "1 column".to_owned(),
                (Locale::En, _) => format!("{} columns", locale.quantity(cols)),
                (Locale::Vi, _) => format!("{} cột", locale.quantity(cols)),
            };
            page.caption = format!("{rows} · {columns}{note}");
            page.facts_caption = format!("{sample} · {columns}{note}");
            page.facts = Some(RowsView::of(
                column_facts(&cells, locale),
                None,
                locale,
                w,
                c,
            ));
            RowsView::of(display_cells(cells, locale), None, locale, w, c)
        });
        c.notify();
    }

    pub(in crate::studio) fn overview_view(
        &self,
        page: &Overview,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let back = parts
            .button(
                "data-back",
                Button::Quiet,
                say(locale, "Back to canvas", "Về sơ đồ"),
                Some(Icon::Back),
            )
            .track_focus(&page.back)
            .debug_selector(|| "data-back".into());
        let vars = self
            .document
            .editable()
            .map(|d| d.document().variables())
            .unwrap_or_default();
        let icons: HashMap<_, _> = vars
            .iter()
            .map(|v| (v.id.as_str().to_owned(), view::type_tile(self.data_kind(v))))
            .collect();
        let tree = tree(&page.tree, move |i, entry, on, _, _| {
            let item = entry.item();
            let label = div()
                .id(("data-node", i))
                .role(Role::TreeItem)
                .aria_label(item.label.clone())
                .aria_selected(on)
                .text_size(px(metrics::BODY))
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .pl(px(entry.depth() as f32 * 14.))
                .when(entry.is_folder(), |row| {
                    row.child(
                        if entry.is_expanded() {
                            Icon::Expanded
                        } else {
                            Icon::Collapsed
                        }
                        .glyph(theme.muted),
                    )
                })
                .when_some(icons.get(item.id.as_ref()), |row, (icon, family)| {
                    row.child(icon.glyph(theme.tone(*family).ink))
                })
                .child(div().truncate().child(item.label.clone()));
            ListItem::new(("data-tree", i))
                .selected(on)
                .rounded(px(metrics::CARD_RADIUS))
                .child(label)
        });
        let side = div()
            .size_full()
            .flex()
            .flex_col()
            .p_2()
            .bg(rgb(theme.panel))
            .child(div().flex().items_center().child(in_memory_run::pressed(
                back,
                cx,
                Self::close_variables,
            )))
            .child(div().flex_1().min_h_0().child(tree));
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(theme.panel));
        if let Some(v) = vars.iter().find(|v| Some(&v.id) == page.selected.as_ref()) {
            if let Some(draft) = self.document.editable() {
                let path = format!("{}  ›  {}", draft.authored_name(), locale.label(TITLE));
                body = body.child(parts.caption(path).truncate());
            }
            let mut head = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(parts.heading(v.name.clone()));
            if page.rows.is_some() {
                let label = say(locale, "Column facts", "Thông tin cột");
                let toggle = parts
                    .button("data-facts", Button::Quiet, label, Some(Icon::Table))
                    .track_focus(&page.toggle)
                    .debug_selector(|| "data-facts".into())
                    .aria_toggled(toggled(page.showing_facts))
                    .when(page.showing_facts, |b| b.bg(rgb(theme.hover)));
                head = head.child(in_memory_run::pressed(toggle, cx, |s, _, c| {
                    if let Some(p) = s.variables.as_mut().and_then(|f| f.overview.as_mut()) {
                        p.showing_facts = !p.showing_facts;
                        c.notify();
                    }
                }));
            }
            body = body.child(head);
            let grid = if page.showing_facts {
                &page.facts
            } else {
                &page.rows
            };
            if let Some(grid) = grid {
                let caption = if page.showing_facts {
                    &page.facts_caption
                } else {
                    &page.caption
                };
                let room = page.room.clone();
                let width = f32::from(room.get());
                let measure = gpui::canvas(
                    move |bounds, w, _| {
                        if room.replace(bounds.size.width) != bounds.size.width {
                            w.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full();
                body = body
                    .child(
                        parts
                            .caption(caption.clone())
                            .id("data-size")
                            .role(Role::Label)
                            .aria_label(caption.clone()),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(measure)
                            .child(grid.result_view(&v.name, width, cx)),
                    );
            } else {
                let mut details = DescriptionList::new().columns(1).item(
                    say(locale, "Type", "Kiểu"),
                    type_words(self.data_kind(v), locale),
                    1,
                );
                let report = self.last_run().map(|(r, _)| r);
                let status = self.about_the_last_run(&v.id);
                if !status.is_empty() {
                    let text =
                        format!("{}{}", say(locale, "Last run", "Lượt chạy vừa rồi"), status);
                    body = body.child(
                        parts
                            .caption(text.clone())
                            .id("data-origin")
                            .role(Role::Label)
                            .aria_label(text),
                    );
                }
                if let Some(saved) = self.data_saved(v) {
                    details = details.item(say(locale, "Saved value", "Giá trị lưu sẵn"), saved, 1);
                }
                if self.hidden_data(&v.id) {
                    details = details.item(say(locale, "Value", "Giá trị"), hidden(locale), 1);
                } else if let Some((_, Value::Record(fields))) = report
                    .as_ref()
                    .and_then(|r| r.outputs.iter().find(|(id, _)| id == &v.id))
                {
                    for (name, value) in fields {
                        let label = match *name {
                            "size_bytes" => say(locale, "Size", "Kích thước"),
                            "modified_utc" => say(locale, "Changed", "Đã sửa"),
                            "name" => say(locale, "Name", "Tên"),
                            "path" => say(locale, "Path", "Đường dẫn"),
                            other => other,
                        };
                        let mut text = preview_value(name, value, locale);
                        if *name == "size_bytes" {
                            text.push_str(" bytes");
                        }
                        if *name == "modified_utc"
                            && let Ok(stamp) = text.parse::<jiff::Timestamp>()
                            && let Ok(zone) = jiff::tz::TimeZone::try_system()
                        {
                            text = stamp
                                .to_zoned(zone)
                                .strftime(if locale == Locale::Vi {
                                    "%d/%m/%Y %H:%M"
                                } else {
                                    "%-d %b %Y %H:%M"
                                })
                                .to_string();
                        }
                        details = details.item(
                            label,
                            div()
                                .id(*name)
                                .role(Role::Label)
                                .aria_label(format!("{label} ({name}) {text}"))
                                .tooltip(commands::tip(theme, *name))
                                .child(text),
                            1,
                        );
                    }
                } else if let Some(value) = self.data_last_value(&v.id) {
                    details = details.item(say(locale, "Last value", "Giá trị gần nhất"), value, 1);
                }
                body = body.child(
                    div()
                        .id("data-fields")
                        .max_w(px(480.))
                        .overflow_y_scroll()
                        .child(details),
                );
            }
            if !page.steps.is_empty() {
                let mut links = div()
                    .id("data-steps")
                    .flex()
                    .items_center()
                    .gap_2()
                    .overflow_x_scroll()
                    .flex_none();
                for (i, (step, label, focus)) in page.steps.iter().enumerate() {
                    let step = step.clone();
                    let link = parts
                        .button(("data-go", i), Button::Quiet, label.clone(), None)
                        .track_focus(focus)
                        .px_0()
                        .text_size(px(metrics::BODY))
                        .flex_none()
                        .debug_selector(move || format!("data-go-{i}"));
                    links = links.child(in_memory_run::pressed(link, cx, move |s, w, c| {
                        s.close_variables(w, c);
                        s.show_run_step(&step, w, c);
                    }));
                }
                body = body.child(links);
            }
        } else {
            body = body.child(parts.heading(say(locale, "No data yet", "Chưa có dữ liệu")));
        }
        div()
            .id("data-overview")
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .debug_selector(|| "data-overview".into())
            .size_full()
            .occlude()
            .role(Role::Dialog)
            .aria_label(locale.label(TITLE))
            .key_context(ui::studio_kit_local_table_escape_context())
            .bg(rgb(theme.ground))
            .text_color(rgb(theme.ink))
            .p_2()
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, c| {
                if e.keystroke.key == "escape" {
                    c.stop_propagation();
                    s.close_variables(w, c);
                    return;
                }
                let Some(page) = s.variables.as_ref().and_then(|form| form.overview.as_ref())
                else {
                    return;
                };
                let tree = page.tree.focus_handle(c);
                if e.keystroke.key == "tab" {
                    let mut stops = vec![tree];
                    if let Some(grid) = if page.showing_facts {
                        &page.facts
                    } else {
                        &page.rows
                    } {
                        stops.extend([page.toggle.clone(), grid.focus_handle(c)]);
                    }
                    stops.extend(page.steps.iter().map(|(_, _, focus)| focus.clone()));
                    stops.push(page.back.clone());
                    let at = stops
                        .iter()
                        .position(|f| f.contains_focused(w, c))
                        .unwrap_or(0);
                    let step = if e.keystroke.modifiers.shift {
                        stops.len() - 1
                    } else {
                        1
                    };
                    w.focus(&stops[(at + step) % stops.len()], c);
                    w.prevent_default();
                    c.stop_propagation();
                } else if tree.is_focused(w) && e.keystroke.modifiers == gpui::Modifiers::default()
                {
                    let action = match e.keystroke.key.as_str() {
                        "up" => "ui::SelectUp",
                        "down" => "ui::SelectDown",
                        "left" => "ui::SelectLeft",
                        "right" => "ui::SelectRight",
                        _ => return,
                    };
                    if let Ok(action) = c.build_action(action, None) {
                        tree.dispatch_action(action.as_ref(), w, c);
                        c.stop_propagation();
                    }
                }
            }))
            .child(
                h_resizable("data-split")
                    .child(
                        resizable_panel()
                            .size(px(282.))
                            .size_range(px(164.)..px(480.))
                            .child(side),
                    )
                    .child(resizable_panel().child(body)),
            )
    }
}
