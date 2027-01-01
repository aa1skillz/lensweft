//! The search of the Add popup: where the step goes, one field, one filter
//! menu and one list of actions under the names of their families. The popup
//! stands beside the place it speaks of.
use super::*;
use gpui::{Anchor, Size, canvas};

const ROW: f32 = metrics::ROW_COMFORTABLE;
const HEADING: f32 = 28.;
const LIST: f32 = 396.;
const INFO: f32 = 24.;
/// The popup while it searches, and the least it can do with.
const WIDTH: f32 = 340.;
const NARROW: f32 = 248.;
/// The form that takes the place of the search.
pub(super) const FORM: f32 = 364.;
/// The place, the search field and the insets around the list.
const HEAD: f32 = 92.;
/// Between the popup and the outline of the step to come.
const AIR: f32 = 12.;

impl Picker {
    pub(super) fn search_results(&self, cx: &App) -> Vec<&'static Entry> {
        let query = self.value(cx);
        let mut entries = self.filter.results(query);
        // This profile is shown with the two-table offers, with live scope.
        entries.retain(|entry| !entry.compares_tables());
        library::listed(
            entries,
            self.show_all,
            self.filter.group.is_none(),
            query,
            self.filter.locale,
        )
    }

    /// The place on the canvas or in Steps that keeps its outline.
    pub(super) fn place_key(&self) -> Option<String> {
        // An open form has the card of its step there.
        (self.adds() && self.searching()).then(|| self.target.key())
    }

    /// What the keyboard can reach under the field, from the top to the end.
    pub(super) fn search_stops(&self, window: &Window, cx: &App) -> Vec<FocusHandle> {
        let offers = [&self.table_choice_focus]
            .into_iter()
            .chain(&self.predicate_offer_focus)
            .chain([&self.columns_offer_focus, &self.grouping_offer_focus]);
        let results = self.search_results(cx);
        let rows = results
            .iter()
            .filter(|entry| entry.can_insert())
            .map(|entry| self.result_focus(entry));
        offers
            .chain(rows)
            .chain([&self.show_every, &self.widen_search])
            .filter(|focus| focus.is_rendered(window))
            .cloned()
            .collect()
    }
}

/// Where a result stands in the list, which also holds the family names.
pub(super) fn result_slot(results: &[&Entry], index: usize) -> usize {
    let names = results[..=index]
        .windows(2)
        .filter(|pair| pair[0].group != pair[1].group)
        .count();
    index + 1 + names
}

/// Where the popup stands, how wide it may be, and which corner stays put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) at: Point<Pixels>,
    pub(super) corner: Anchor,
    pub(super) room: Size<Pixels>,
}

/// Beside the place, so that it stays in view: at the right of its outline, at
/// the left, or under or over it. A small window has room for that beside the
/// ring alone. Without a place, or without any room, the middle. `width` is
/// that of the search or of the form that follows it; a form may be as high as
/// the window lets it.
pub(super) fn spot(
    window: Size<Pixels>,
    top: Pixels,
    place: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    wide_first: bool,
    width: f32,
) -> Spot {
    let margin = px(metrics::SPACE_12);
    let form = width > WIDTH;
    let full = if form {
        px(f32::INFINITY)
    } else {
        px(HEAD + LIST)
    };
    let (right, bottom) = (window.width - margin, window.height - margin);
    let tall = (bottom - top).max(px(0.)).min(full);
    let least = tall.min(px(HEAD + LIST));
    let middle = || Spot {
        at: point(
            ((window.width - px(width)) / 2.).max(margin),
            ((window.height - least) / 2.).max(top),
        ),
        corner: Anchor::TopLeft,
        room: size((right - margin).min(px(width)), tall),
    };
    let Some((outline, ring)) = place else {
        return middle();
    };
    let sides = |around: Bounds<Pixels>, narrow: f32| {
        // High enough that the first rows stand at the height of the place,
        // and fixed, so that fewer results never move the popup. A form that
        // is higher than what is left moves up by itself.
        let y = (around.center().y - px(HEAD)).min(bottom - least).max(top);
        let after = right - (around.right() + px(AIR));
        let before = around.left() - px(AIR) - margin;
        if after >= px(narrow) {
            Some(Spot {
                at: point(around.right() + px(AIR), y),
                corner: Anchor::TopLeft,
                room: size(after.min(px(width)), tall),
            })
        } else if before >= px(narrow) {
            Some(Spot {
                at: point(around.left() - px(AIR), y),
                corner: Anchor::TopRight,
                room: size(before.min(px(width)), tall),
            })
        } else {
            None
        }
    };
    let ends = || {
        let x = ring.left().min(right - px(width)).max(margin);
        let under = bottom - (outline.bottom() + px(AIR));
        let over = outline.top() - px(AIR) - top;
        let least = least.min(px(HEAD + 6. * ROW));
        // A form shows whole. Where it is higher than the room beside the
        // place, it moves over it rather than lose a field.
        let room = |height: Pixels| {
            let height = if form { tall } else { height.min(full) };
            size((right - margin).min(px(width)), height)
        };
        if under >= least && (under >= px(HEAD + LIST) || under >= over) {
            Some(Spot {
                at: point(x, outline.bottom() + px(AIR)),
                corner: Anchor::TopLeft,
                room: room(under),
            })
        } else if over >= least {
            Some(Spot {
                at: point(x, outline.top() - px(AIR)),
                corner: Anchor::BottomLeft,
                room: room(over),
            })
        } else {
            None
        }
    };
    let beside = || sides(outline, width);
    if wide_first {
        ends().or_else(beside)
    } else {
        beside().or_else(ends)
    }
    .or_else(|| sides(ring, NARROW))
    .unwrap_or_else(middle)
}

/// A step that the words and the place offer beside the actions of the catalog.
pub(super) fn offer_row(
    row: Stateful<Div>,
    id: &str,
    title: &'static str,
    theme: Theme,
) -> Stateful<Div> {
    offer_row_with_tile(row, id, title, None, theme)
}

pub(super) fn offer_row_with_tile(
    row: Stateful<Div>,
    id: &str,
    title: &'static str,
    entry: Option<&Entry>,
    theme: Theme,
) -> Stateful<Div> {
    row.w_full()
        .h(px(ROW))
        .px_1()
        .gap(px(8.))
        .child(entry.map_or_else(
            || library::step_tile(id, theme),
            |entry| library::action_tile(entry, false, theme),
        ))
        .child(div().flex_1().min_w_0().truncate().child(title))
}

impl Studio {
    /// The place of the popup in words: "After step 1, Log intake".
    pub(super) fn picker_place(&self, target: &Target, locale: Locale) -> String {
        let beside = |id: &Id| {
            let draft = self.document.editable()?;
            let step = Self::step_number(draft, id)?;
            let (seq, index) = draft.root().locate(id)?;
            Some((
                step,
                draft.localized_title(&seq.nodes[index], locale).to_owned(),
            ))
        };
        let slot = &target.slot;
        if let Some((step, title)) = slot.left.as_ref().and_then(beside) {
            return match locale {
                Locale::En => format!("After step {step}, {title}"),
                Locale::Vi => format!("Sau bước {step}, {title}"),
            };
        }
        if let Some((step, title)) = slot.right.as_ref().and_then(beside) {
            return match locale {
                Locale::En => format!("Before step {step}, {title}"),
                Locale::Vi => format!("Trước bước {step}, {title}"),
            };
        }
        let first = locale.label(Msg::Source("First step", "Bước đầu tiên"));
        if slot.scope.is_empty() {
            first.to_owned()
        } else {
            format!("{first}, {}", locale.label(target.scope))
        }
    }

    /// Where the popup stands now: it follows its place, which moves with the
    /// window and with the canvas.
    pub(super) fn picker_spot(&self, picker: &Picker, window: &Window) -> Spot {
        let place = picker
            .place_key()
            .and_then(|key| {
                let bounds = self.canvas_controls.borrow().get(&key)?.bounds.get();
                self.clear_view()
                    .contains(&bounds.center())
                    .then_some(bounds)
            })
            .map(|bounds| self.outline_of(bounds));
        let viewport = window.viewport_size();
        let bar = viewport.height - window_frame::dialog_size(window).height;
        let rows = self
            .document
            .editable()
            .is_some_and(|draft| draft.view != View::Flowchart);
        let across = self.document.editable().is_some_and(|draft| {
            draft.editor().orientation() == lensweft_editor::Orientation::Horizontal
        });
        let width = if picker.searching() && picker.action_preview.is_none() {
            WIDTH
        } else {
            FORM
        };
        let top = bar + px(metrics::SPACE_12);
        // The form of the chosen step stays in sight while there is room.
        let clear = self.clear_view();
        let enough = clear.size.width >= px(WIDTH + 2. * metrics::SPACE_12);
        let free = match place.is_some() && enough {
            true => size(clear.right().min(viewport.width), viewport.height),
            false => viewport,
        };
        spot(free, top, place, rows || across, width)
    }

    /// The canvas may have moved the place in the very frame that drew the popup
    /// beside where it was. Then the popup follows at once, not at the next move
    /// of the pointer.
    pub(super) fn follow_place(&self, drawn: Spot, cx: &Context<Self>) -> impl IntoElement {
        let studio = cx.entity().downgrade();
        canvas(
            move |_, window, cx| {
                let moved = studio.upgrade().is_some_and(|studio| {
                    let studio = studio.read(cx);
                    let picker = studio.picker.as_ref();
                    picker.is_some_and(|picker| studio.picker_spot(picker, window) != drawn)
                });
                if moved {
                    let studio = studio.clone();
                    cx.defer(move |cx| drop(studio.update(cx, |_, cx| cx.notify())));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    /// What the place shows of the step to come, and its middle.
    fn outline_of(&self, bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let around = |middle: Point<Pixels>, room: Size<Pixels>| {
            Bounds::new(middle - point(room.width / 2., room.height / 2.), room)
        };
        let ring = size(px(28.), px(28.));
        let Some(draft) = self.document.editable() else {
            return (bounds, bounds);
        };
        if draft.view != View::Flowchart {
            // A thin line across the list, with its plus on the rail.
            let middle = point(bounds.left() + px(14.), bounds.center().y);
            let line = size(bounds.size.width, px(28.).max(bounds.size.height));
            return (around(bounds.center(), line), around(middle, ring));
        }
        let ring = around(bounds.center(), ring);
        let outline = flowchart_paint::outline(self.flow_zoom(), draft.editor().orientation())
            .map_or(ring, |room| around(bounds.center(), room));
        (outline.union(&bounds), ring)
    }

    /// Down goes from the field into the list and along it, Up goes back.
    pub(super) fn step_picker_result(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let down = match event.keystroke.key.as_str() {
            "down" => true,
            "up" => false,
            _ => return,
        };
        if event.keystroke.modifiers.modified() || self.file_busy || !window.is_window_active() {
            return;
        }
        let Some(picker) = self.picker.as_ref().filter(|p| {
            p.searching()
                && p.action_preview.is_none()
                && !p.family_menu_open
                && !p.is_composing(cx)
        }) else {
            return;
        };
        let search = picker.phase.focus_handle(cx);
        let stops = picker.search_stops(window, cx);
        let at = stops.iter().position(|stop| stop.is_focused(window));
        let next = match (at, down) {
            (None, true) if search.is_focused(window) => stops.first(),
            (Some(at), true) => stops.get(at + 1),
            (Some(0), false) => None,
            (Some(at), false) => stops.get(at - 1),
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        match next {
            Some(stop) => {
                window.focus(stop, cx);
                let results = picker.search_results(cx);
                let row = results.iter().position(|e| picker.result_focus(e) == stop);
                if let Some(index) = row {
                    self.reveal_picker_result(picker, &results, index);
                } else if at.is_some() && down {
                    // What the list leaves out stands at its end.
                    picker.results_scroll.scroll_to_bottom();
                }
            }
            None if at == Some(0) && !down => window.focus(&search, cx),
            None => {}
        }
        cx.notify();
    }

    /// The name of a family comes into view with its first action.
    pub(super) fn reveal_picker_result(&self, picker: &Picker, results: &[&Entry], index: usize) {
        let slot = result_slot(results, index);
        let first = index == 0 || results[index - 1].group != results[index].group;
        picker
            .results_scroll
            .scroll_to_item(if first { slot - 1 } else { slot });
        if first {
            picker.results_scroll.scroll_to_item(slot);
        }
    }

    pub(super) fn picker_results(
        &self,
        picker: &Picker,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = picker.filter.locale;
        let results = picker.search_results(cx);
        let mut list = div()
            .id("picker-results")
            .debug_selector(|| "picker-search-aperture".into())
            .track_scroll(&picker.results_scroll)
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(px(LIST))
            .overflow_y_scroll()
            .px(px(metrics::SPACE_12 - 5.))
            .pb_2();
        // Enter in the field takes the first one that can be added.
        let next = picker
            .phase
            .focus_handle(cx)
            .is_focused(window)
            .then(|| picker.available(cx))
            .flatten();
        let paged = results
            .iter()
            .filter(|row| row.can_insert())
            .nth(1)
            .is_some();
        let mut group = None;
        for entry in &results {
            if group != Some(entry.group) {
                group = Some(entry.group);
                let heading = locale.label(entry.group.labels());
                list = list.child(
                    div()
                        .id(("picker-family", entry.group as usize))
                        .role(Role::Heading)
                        .aria_level(3)
                        .aria_label(heading)
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(HEADING))
                        .px(px(5.))
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().truncate().child(heading)),
                );
            }
            list = list.child(if entry.can_insert() {
                let chosen = next.is_some_and(|next| std::ptr::eq(next, *entry));
                self.picker_row(picker, entry, (paged, chosen), theme, cx)
            } else {
                Self::picker_locked_row(entry, locale, theme)
            });
        }
        list.children(self.picker_hidden_results(picker, theme, cx))
            .children(self.picker_search_recovery(picker, theme, cx))
    }

    fn picker_row(
        &self,
        picker: &Picker,
        entry: &'static Entry,
        (paged, chosen): (bool, bool),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = picker.filter.locale;
        let title = locale.label(entry.title);
        let group = locale.label(entry.group.labels());
        let outside = entry.needs_loop() && !picker.target.in_loop();
        let limit = if outside {
            Some(locale.label(library::LOOP_ONLY))
        } else {
            (!library::runs(entry)).then(|| locale.label(library::EDIT_ONLY))
        };
        let hover = SharedString::from(library::row_selector("picker-row", entry));
        let focus = picker.result_focus(entry);
        let mut choice = button(theme, (entry.id, entry.version * 2))
            .debug_selector(move || library::row_selector("picker", entry))
            .key_context("ActivateChoice")
            .track_focus(focus)
            .flex_1()
            .min_w_0()
            .h(px(ROW))
            .px_1()
            .gap(px(8.))
            .aria_label(format!("{title}, {group}"))
            .when(paged, |choice| choice.aria_keyshortcuts("PageUp PageDown"))
            .when(chosen, |choice| choice.bg(rgb(theme.selection)))
            .child(library::action_tile(entry, false, theme))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .children(limit.map(|limit| Self::row_limit(limit, theme)))
            .on_action(
                cx.listener(move |this, _: &ActivateChoice, w, cx| this.choose_entry(entry, w, cx)),
            )
            .on_click(cx.listener(move |this, _, w, cx| this.choose_entry(entry, w, cx)));
        if let Some(kind) = entry.control_leaf() {
            let meaning = locale.label(library::control_description(kind));
            let help = if outside {
                format!("{meaning} {}", locale.label(library::CHOOSE_LOOP))
            } else {
                meaning.to_owned()
            };
            choice = choice
                .tooltip(commands::tip(theme, &help))
                .aria_description(help);
        }
        let mut row = div()
            .id(hover.clone())
            .group(hover.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .min_w_0()
            .h(px(ROW));
        let offer = picker_action_preview::ActionPreview::offer(self, picker, entry, cx);
        if let Some(offer) = offer {
            let inspect =
                locale.label(Msg::Source("Inspect action fields", "Xem trường hành động"));
            let key_offer = offer.clone();
            choice = choice
                .pr(px(INFO + 8.))
                .aria_keyshortcuts(if paged { "F1 PageUp PageDown" } else { "F1" })
                .aria_description(match limit {
                    Some(limit) => format!("{limit}. {inspect}"),
                    None => inspect.to_owned(),
                })
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, c| {
                    if !event.is_held
                        && event.keystroke.key == "f1"
                        && !event.keystroke.modifiers.modified()
                        && this.open_picker_action_preview(&key_offer, w, c)
                    {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }));
            // The button is always there for a press and a screen reader.
            // Its drawing comes with the pointer.
            row = row.child(choice).child(
                button(theme, (entry.id, entry.version * 2 + 1))
                    .debug_selector(move || library::row_selector("picker-fields", entry))
                    .tab_stop(false)
                    .absolute()
                    .right(px(6.))
                    .top(px((ROW - INFO) / 2.))
                    .justify_center()
                    .size(px(INFO))
                    .p_0()
                    .aria_label(format!("{inspect}: {title}"))
                    .tooltip(commands::tip(theme, inspect))
                    .child(
                        div()
                            .invisible()
                            .group_hover(hover, |style| style.visible())
                            .child(Icon::Info.glyph(theme.muted).size(px(14.))),
                    )
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.open_picker_action_preview(&offer, w, c);
                    })),
            );
        } else {
            row =
                row.child(choice.when_some(limit, |choice, limit| choice.aria_description(limit)));
        }
        row
    }

    fn row_limit(words: &'static str, theme: Theme) -> Div {
        div()
            .flex_none()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .child(words)
    }

    fn picker_locked_row(entry: &'static Entry, locale: Locale, theme: Theme) -> Stateful<Div> {
        let title = locale.label(entry.title);
        let group = locale.label(entry.group.labels());
        let view_only = locale.label(Msg::ViewOnly);
        let reason = locale.label(Msg::Source(
            "Catalog reference only. You cannot add or configure this action in Studio.",
            "Chỉ để tham khảo. Không thể thêm hoặc cấu hình hành động này trong Studio.",
        ));
        div()
            .id(gpui::SharedString::from(format!(
                "picker-passive-row-{}@{}",
                entry.id, entry.version
            )))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .h(px(ROW))
            .px(px(5.))
            .text_color(rgb(theme.muted))
            // Passive rows remain non-interactive even in mixed results;
            // the same reason shows to the pointer and to a screen reader.
            .role(Role::Label)
            .aria_label(format!("{title} · {group} · {view_only}"))
            .aria_description(reason)
            .tooltip(commands::tip(theme, reason))
            .child(library::action_tile(entry, true, theme))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(Self::row_limit(locale.label(library::LOCKED), theme))
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
#[path = "picker_list_test.rs"]
mod tests;
