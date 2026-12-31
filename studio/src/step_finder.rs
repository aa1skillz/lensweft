//! Find a step of the workflow by its words, or by its number as `#2`.
use super::super::{flowchart_node_output, node_family, node_icon};
use super::*;
use lensweft_editor::{Id, Node};

pub(super) const TITLE: Msg = Msg::Source("Find a step", "Tìm bước");
pub(super) const PLACEHOLDER: Msg = Msg::Source("Name of a step, or #2", "Tên bước, hoặc #2");
const EMPTY: Msg = Msg::Source("No step found", "Không tìm thấy bước");
const RETRY: Msg = Msg::Source(
    "Try a word of its name, or # and its number.",
    "Thử một từ trong tên, hoặc # và số bước.",
);

/// Every step with its number, as Steps and the canvas count them.
fn numbered(draft: &Draft) -> Vec<(usize, &Node)> {
    fn walk<'a>(nodes: &'a [Node], into: &mut Vec<(usize, &'a Node)>) {
        for node in nodes {
            into.push((into.len() + 1, node));
            for (_, inside) in node.arms() {
                walk(inside, into);
            }
        }
    }
    let mut steps = Vec::new();
    walk(draft.document().body(), &mut steps);
    steps
}

/// The files and tables of a step, as on its card: they tell steps with one
/// name apart.
fn about(draft: &Draft, node: &Node, locale: crate::studio::Locale) -> String {
    let named = flowchart_node_output::named(draft, node, locale);
    named.map_or_else(String::new, |named| named.caption())
}

/// How well a step answers, the best first. A number alone is a step number,
/// but it may also stand in a name.
fn rank(query: &str, number: usize, title: &str, about: &str) -> Option<u8> {
    let (digits, only_numbers) = match query.strip_prefix('#') {
        Some(rest) => (rest.trim(), true),
        None => (query, false),
    };
    if digits.is_empty() {
        return Some(0);
    }
    let own = number.to_string();
    if own == digits {
        return Some(0);
    }
    if only_numbers {
        return own.starts_with(digits).then_some(1);
    }
    if title.starts_with(query) {
        return Some(1);
    }
    query
        .split_whitespace()
        .all(|word| title.contains(word) || about.contains(word))
        .then_some(2)
}

impl Studio {
    pub(super) fn matching_steps(&self, palette: &Palette, cx: &App) -> Vec<(usize, Id)> {
        let query = fold_search(palette.input.read(cx).value());
        let query = query.trim();
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let mut found: Vec<_> = numbered(draft)
            .into_iter()
            .filter_map(|(number, node)| {
                let title = fold_search(draft.localized_title(node, self.locale));
                let about = fold_search(&about(draft, node, self.locale));
                Some((
                    rank(query, number, &title, &about)?,
                    number,
                    node.id().clone(),
                ))
            })
            .collect();
        found.sort_by_key(|(rank, number, _)| (*rank, *number));
        let steps = found.into_iter().map(|(_, number, id)| (number, id));
        steps.collect()
    }

    /// Search is open on commands or on steps, and either key goes to its own.
    pub(in crate::studio) fn find_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An open list with its own Find keeps the key.
        if self.binding_lens.is_some() || self.debugger.is_some() || self.home.is_some() {
            cx.propagate();
            return;
        }
        if self.document.editable().is_none() {
            return;
        }
        self.open_search(None, true, window, cx);
    }

    pub(super) fn go_to_match(
        &mut self,
        clicked: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(palette) = &self.palette else { return };
        let found = self.matching_steps(palette, cx);
        let Some(step) = clicked
            .filter(|step| found.iter().any(|(_, id)| id == step))
            .or_else(|| found.get(palette.selected).map(|(_, id)| id.clone()))
        else {
            return;
        };
        self.close_palette(window, cx);
        self.go_to_step(step, window, cx);
    }

    /// Choose this step, bring it into sight and give it the keyboard.
    pub(in crate::studio) fn go_to_step(
        &mut self,
        step: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        draft.additional_steps.clear();
        draft.selected = Some(step.clone());
        self.retire_branch_caller();
        self.follow_step(&step, window, cx);
        self.show_chosen_step(window, cx);
        // It may have to be drawn before it can take the keyboard.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |s, window, cx| s.focus_selection(window, cx));
            cx.notify();
        });
        cx.notify();
    }

    /// The two things that the same search looks for.
    pub(super) fn search_tabs(
        &self,
        steps: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tab = |id: &'static str, words: Msg, key: &'static str, chosen: bool| {
            let words = self.locale.label(words);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Tab)
                .aria_label(words)
                .aria_selected(chosen)
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px_2()
                .rounded(px(metrics::CONTROL_RADIUS))
                .cursor_pointer()
                .when(chosen, |tab| tab.bg(rgb(theme.selection)))
                .when(!chosen, |tab| {
                    tab.text_color(rgb(theme.muted))
                        .hover(move |style| style.bg(rgb(theme.hover)))
                })
                .child(words)
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(key),
                )
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !chosen {
                        this.open_search(None, !steps, window, cx);
                    }
                }))
        };
        div()
            .id("search-tabs")
            .role(Role::TabList)
            .flex()
            .flex_none()
            .gap_1()
            .child(tab("search-tab-commands", Msg::Commands, "Ctrl+K", !steps))
            .child(tab("search-tab-steps", TITLE, "Ctrl+F", steps))
    }

    pub(super) fn step_matches(
        &self,
        palette: &Palette,
        theme: Theme,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let label = |words: Msg| self.locale.label(words);
        let found = self.matching_steps(palette, cx);
        let Some(draft) = self.document.editable().filter(|_| !found.is_empty()) else {
            return div()
                .id("step-search-empty")
                .debug_selector(|| "step-search-empty".into())
                .role(Role::Status)
                .aria_label(label(EMPTY))
                .p_2()
                .child(label(EMPTY))
                .child(div().text_color(rgb(theme.muted)).child(label(RETRY)))
                .into_any_element();
        };
        let nodes = numbered(draft);
        let count = found.len();
        let rows = found
            .into_iter()
            .enumerate()
            .filter_map(|(at, (number, id))| {
                let node = nodes.get(number - 1)?.1;
                let title = draft.localized_title(node, self.locale).to_owned();
                let about = about(draft, node, self.locale);
                let selected = at == palette.selected;
                let tone = theme.tone(node_family(node));
                let selector = format!("step-search-{}", id.as_str());
                let row = div()
                    .id(selector.clone())
                    .debug_selector(move || selector)
                    .role(Role::ListBoxOption)
                    .aria_label(format!("{number}. {title}. {about}"))
                    .aria_position_in_set(at)
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.aria_active_descendant().bg(rgb(theme.selection))
                    })
                    .when(!selected, |row| {
                        row.hover(move |style| style.bg(rgb(theme.hover)))
                    })
                    .cursor_pointer()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(self.row_height()))
                    .px_2()
                    .gap_2()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .child(node_icon(node).glyph(tone.ink).size(px(16.)))
                    .child(
                        div()
                            .flex_none()
                            .max_w(gpui::relative(0.5))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(about),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(format!("#{number}")),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_match(Some(id.clone()), window, cx)
                    }));
                Some(row)
            });
        div()
            .id("step-search-results")
            .debug_selector(|| "step-search-results".into())
            .role(Role::ListBox)
            .aria_size_of_set(count)
            .aria_label(label(TITLE))
            .flex()
            .flex_col()
            .track_scroll(&palette.scroll)
            .min_h_0()
            .max_h(px(300.))
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn a_number_goes_to_its_step_and_words_to_names() {
        assert_eq!(rank("#2", 2, "read csv", "orders.csv → orders"), Some(0));
        assert_eq!(rank("#2", 21, "read csv", "orders.csv → orders"), Some(1));
        assert_eq!(rank("#2", 3, "keep 2 rows", "orders.csv → orders"), None);
        assert_eq!(rank("2", 3, "keep 2 rows", "orders.csv → orders"), Some(2));
        assert_eq!(rank("#", 7, "anything", "orders.csv → orders"), Some(0));
        assert_eq!(rank("", 7, "anything", "orders.csv → orders"), Some(0));
        assert_eq!(rank("read", 1, "read csv", "orders.csv → orders"), Some(1));
        assert_eq!(
            rank("csv read", 1, "read csv", "orders.csv → orders"),
            Some(2)
        );
        assert_eq!(rank("join", 1, "read csv", "orders.csv → orders"), None);
        // Two steps with one name differ by their files.
        assert_eq!(
            rank("orders", 1, "read csv", "orders.csv → orders"),
            Some(2)
        );
    }
}
