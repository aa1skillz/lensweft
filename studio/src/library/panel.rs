//! The Actions panel: one search field, one filter menu and one list.
use super::*;
use crate::ui::parts::{Density, Parts};

/// One row of the list. A pinned family name lies over the first of them.
const ROW: f32 = metrics::ROW_COMFORTABLE;
/// A row with a second line, and every row of the comfortable density.
const TALL: f32 = 44.;
const HEADING: f32 = 32.;
const PLUS: f32 = 24.;
/// Where the search field, the names of the families and the rows begin.
const EDGE: f32 = 12.;

type ActionId = (&'static str, u32);

impl Studio {
    /// The number of a step, as Steps, the canvas and run reports show it.
    pub(in crate::studio) fn step_number(draft: &Draft, id: &Id) -> Option<usize> {
        fn find(nodes: &[Node], id: &Id, count: &mut usize) -> bool {
            nodes.iter().any(|node| {
                *count += 1;
                node.id() == id || node.arms().any(|(_, nodes)| find(nodes, id, count))
            })
        }
        let mut count = 0;
        find(draft.document().body(), id, &mut count).then_some(count)
    }

    /// Where the panel adds a step, in words.
    pub(in crate::studio) fn library_place(&self, draft: &Draft) -> String {
        let after = draft.selected.as_ref();
        match (
            after.and_then(|id| Self::step_number(draft, id)),
            self.locale,
        ) {
            (Some(step), Locale::En) => format!("Add after step {step}"),
            (Some(step), Locale::Vi) => format!("Thêm sau bước {step}"),
            (None, Locale::En) => "Add at the end".into(),
            (None, Locale::Vi) => "Thêm vào cuối".into(),
        }
    }

    /// Settled once for each draw: which row holds the keyboard, and where the
    /// action under the pointer or the keyboard would go. The canvas shows
    /// that place. Nothing changes until the action is added.
    pub(in crate::studio) fn settle_library(&mut self, window: &Window, cx: &App) {
        // Where an add would be refused, or another screen lies in front, the
        // rows do not show their plus and a place on the canvas would be a lie.
        let shown =
            !self.blocked(cx) && !self.is_covered() && self.show_panel(Panel::Actions, window);
        let focused = self
            .library_rows
            .iter()
            .find(|(_, row)| shown && row.is_focused(window))
            .map(|(id, _)| *id);
        if focused.is_some() {
            self.library_selected = focused;
        }
        let keyboard = window.last_input_was_keyboard();
        self.library_held = focused.filter(|_| keyboard);
        // The plus reports when the pointer leaves it. It cannot once its row
        // is gone, so a row that is not painted aims at nothing.
        if let Some(id) = self.library_aim {
            let listed = shown
                && self.library_results(cx).iter().any(|entry| {
                    (entry.id, entry.version) == id && !self.library_folded(entry.group, cx)
                });
            if !listed {
                self.library_aim = None;
            }
        }
        let aim = if keyboard {
            self.library_held
        } else {
            self.library_aim
        };
        self.library_goes = match &self.picker {
            // The popup stands beside its place, which keeps its outline.
            Some(picker) => picker.place_key(),
            None => self
                .document
                .editable()
                .filter(|_| shown)
                .and_then(|draft| {
                    let (id, version) = aim?;
                    let entry = crate::catalog::registered_entry(id, version)?;
                    let target = draft.target_after_selection();
                    (!entry.needs_loop() || target.in_loop()).then(|| target.key())
                }),
        };
    }

    /// Which way the outline of a step to come lies.
    pub(in crate::studio) fn library_preview(
        &self,
        aimed: bool,
    ) -> Option<lensweft_editor::Orientation> {
        let draft = self.document.editable().filter(|_| aimed)?;
        Some(draft.editor().orientation())
    }

    fn aim_library(&mut self, id: ActionId, on: bool, cx: &mut Context<Self>) {
        if on {
            self.library_aim = Some(id);
        } else if self.library_aim == Some(id) {
            self.library_aim = None;
        } else {
            return;
        }
        cx.notify();
    }

    fn choose_library_row(&mut self, id: ActionId, window: &mut Window, cx: &mut Context<Self>) {
        self.library_selected = Some(id);
        window.focus(&self.library_rows[&id], cx);
        cx.notify();
    }

    /// Keep a row clear of the pinned family name when it comes in from above.
    pub(in crate::studio) fn reveal_library_slot(&self, slot: usize) {
        let view = self.library_scroll.bounds();
        let hidden = self
            .library_scroll
            .bounds_for_item(slot)
            .is_some_and(|row| {
                row.top() + self.library_scroll.offset().y < view.top() + px(HEADING)
            });
        self.library_scroll
            .scroll_to_item(if hidden { slot.saturating_sub(1) } else { slot });
    }

    fn library_row(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        place: &str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let title = locale.label(entry.title);
        let id = (entry.id, entry.version);
        let revision = draft.document().revision();
        let fields = picker_action_preview::ActionPreview::supports(entry);
        let outside = entry.needs_loop() && !draft.target_after_selection().in_loop();
        let place = if outside {
            locale.label(CHOOSE_LOOP)
        } else {
            place
        };
        let help = locale.label(if outside {
            Msg::Source(
                "Open a + inside a loop or drag this step there. Ctrl+Up returns to Search.",
                "Mở dấu + trong vòng lặp hoặc kéo bước này đến đó. Ctrl+Mũi tên lên để quay lại ô tìm kiếm.",
            )
        } else if fields {
            Msg::Source(
                "Enter adds it. F1 or Ctrl+Enter: inspect fields; Ctrl+Up: return to Search",
                "Enter để thêm. F1 hoặc Ctrl+Enter: xem các trường; Ctrl+Mũi tên lên: quay lại ô tìm kiếm",
            )
        } else {
            Msg::Source(
                "Enter adds it. Ctrl+Up: return to Search",
                "Enter để thêm. Ctrl+Mũi tên lên: quay lại ô tìm kiếm",
            )
        });
        let support = RunSupport::of(entry);
        // What an action does on a run is worth a word only when it does not run.
        let limit = (!support.runs()).then(|| locale.label(support.sentence()));
        let detail = if outside {
            Some(LOOP_ONLY)
        } else {
            limit.map(|_| EDIT_ONLY)
        };
        let meaning = match entry.id {
            "text.format" if entry.version == lensweft_catalog::TEXT_FORMAT_PIECES_VERSION => {
                Some(locale.label(Msg::Source(
                    "Combine words and individual values into one text.",
                    "Ghép từ và từng giá trị thành một văn bản.",
                )))
            }
            "text.format" => Some(locale.label(Msg::Source(
                "Combine values using a text template.",
                "Ghép các giá trị theo mẫu văn bản.",
            ))),
            "text.join" => Some(locale.label(Msg::Source(
                "Join the items of a list with a separator.",
                "Nối các phần tử trong danh sách bằng dấu phân cách.",
            ))),
            _ => entry
                .control_leaf()
                .map(|kind| locale.label(control_description(kind))),
        };
        let description = match meaning.or(limit) {
            Some(sentence) => format!("{sentence} {help}"),
            None => help.to_owned(),
        };
        let focus = &self.library_rows[&id];
        let present = self.library_held.or(self.library_selected) == Some(id);
        let studio = cx.entity();
        let drag = LibraryDrag {
            entry,
            revision,
            workflow: draft.document().id().clone(),
        };
        let hover = SharedString::from(row_selector("library-row", entry));
        let add = move |this: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            this.library_aim = None;
            this.library_selected = None;
            this.add_library_entry(entry, revision, w, cx);
        };
        // The visible plus adds directly. The row remains the single keyboard
        // and accessibility control, with the destination in its name.
        let plus = div()
            .id(("library-add", entry.version as usize))
            .debug_selector(move || row_selector("library-add", entry))
            .relative()
            .flex_none()
            .size(px(PLUS))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(if present {
                theme.accent
            } else {
                theme.control_outline
            }))
            .bg(rgb(theme.workspace))
            // Keep the hit target and the row width steady while the pointer moves.
            .when(self.library_held != Some(id), |plus| plus.opacity(0.))
            .group_hover(hover.clone(), move |style| {
                style.opacity(1.).border_color(rgb(theme.accent))
            })
            .hover(move |style| style.bg(rgb(theme.hover)))
            .child(Icon::Plus.glyph(theme.ink).size(px(14.)))
            .tooltip(super::super::commands::tip(theme, place))
            // A press here is not the start of a drag of the row.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |this, on: &bool, _, cx| this.aim_library(id, *on, cx)))
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                add(this, w, cx);
            }));
        let pressed = cx.entity().downgrade();
        button(theme, id)
            .debug_selector(move || row_selector("library", entry))
            .group(hover)
            .key_context("ActivateChoice LibraryRow")
            .track_focus(focus)
            .aria_keyshortcuts(if fields {
                "F1 Home End Control+Up Control+Enter"
            } else {
                "Home End Control+Up"
            })
            .aria_label(format!("{title}. {place}"))
            .aria_description(description)
            .aria_selected(present)
            .when(fields, |row| {
                row.capture_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                    s.open_library_row_fields(entry, event, w, c);
                }))
            })
            .h(px(if detail.is_some() || self.comfortable {
                TALL
            } else {
                ROW
            }))
            .w_full()
            .px_1()
            .gap(px(8.))
            .when(present, |row| row.bg(rgb(theme.selection)))
            .child(action_tile(entry, false, theme))
            .child(
                row_text(theme, title, detail.map(|msg| locale.label(msg)))
                    // A narrow panel cuts long names.
                    .id(("library-name", entry.version as usize))
                    .tooltip(super::super::commands::tip(theme, meaning.unwrap_or(title))),
            )
            .when(!outside, |row| row.child(plus))
            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| add(this, w, cx)))
            // Without this GPUI turns the press of a screen reader into one
            // click of the pointer, which only chooses the row. A press of the
            // pointer saves an open field first, so this one does too.
            .on_a11y_action(gpui::accesskit::Action::Click, move |_, w, c| {
                let _ = pressed.update(c, |s, cx| s.add_with_open_field(entry, revision, w, cx));
            })
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, w, cx| {
                // One press or tap chooses, two add.
                // Both presses have to meet the same row.
                if !event.is_keyboard()
                    && (event.click_count() < 2 || this.library_selected != Some(id))
                {
                    this.choose_library_row(id, w, cx);
                } else {
                    add(this, w, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.library_pressed = true),
            )
            .on_drag(drag, move |drag, _, window, cx| {
                if !studio.read(cx).library_pressed {
                    window.defer(cx, |window, cx| {
                        cx.stop_active_drag(window);
                    });
                }
                cx.new(|_| DragPreview(theme, title, drag.entry))
            })
    }

    /// Save the field that is open and add the action. `revision` is the one the
    /// list was painted for: saving the field here makes a new one, which does
    /// not put the list out of date.
    pub(in crate::studio) fn add_with_open_field(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = |s: &Self| Some(s.document.editable()?.document().revision());
        let current = now(self) == Some(revision);
        if self.leave_inline(window, cx) {
            let saved = now(self).filter(|_| current).unwrap_or(revision);
            self.library_aim = None;
            self.library_selected = None;
            self.add_library_entry(entry, saved, window, cx);
        }
    }

    /// An action that can only be looked at, and why.
    fn library_locked_row(
        &self,
        entry: &'static Entry,
        editable: bool,
        theme: Theme,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let title = locale.label(entry.title);
        let view_only = locale.label(Msg::ViewOnly);
        let reason = locale.label(if !entry.can_insert() {
            Msg::Source(
                "Authoring is unavailable for this action.",
                "Chưa hỗ trợ soạn thảo hành động này.",
            )
        } else if !editable {
            Msg::Source(
                "Requires an editable workflow.",
                "Cần quy trình có thể chỉnh sửa.",
            )
        } else if self.in_memory.is_none() {
            Msg::Source(
                "Editing is temporarily unavailable.",
                "Tạm thời không thể chỉnh sửa.",
            )
        } else {
            Msg::Source(
                "Editing is temporarily unavailable. It returns when the run ends.",
                "Tạm thời không thể chỉnh sửa. Có thể sửa lại khi lượt chạy kết thúc.",
            )
        });
        div()
            .id((entry.id, entry.version))
            .role(Role::Label)
            .aria_label(format!("{title} · {view_only}"))
            .aria_description(reason)
            .tooltip(super::super::commands::tip(
                theme,
                &format!("{title} · {reason}"),
            ))
            .flex()
            .items_center()
            .gap(px(8.))
            .px_1()
            // Same leading edge as the bordered, insertable rows.
            .border_1()
            .border_color(gpui::transparent_black())
            // For the moment of a question or a run the list stays as it was: the
            // row loses its press, not its line or its height.
            .h(px(if entry.can_insert() && editable && !self.comfortable {
                ROW
            } else {
                TALL
            }))
            .text_color(rgb(theme.muted))
            .child(action_tile(entry, !entry.can_insert(), theme))
            .child(row_text(
                theme,
                title,
                (!entry.can_insert() || !editable).then(|| {
                    if entry.can_insert() {
                        reason
                    } else {
                        locale.label(LOCKED)
                    }
                }),
            ))
    }

    fn library_family_heading(
        &self,
        group: crate::catalog::Group,
        rows: &[&'static Entry],
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let heading = self.locale.label(group.labels());
        let folded = self.library_folded(group, cx);
        // A closed group shows what is in it.
        let inside = rows
            .iter()
            .filter(|_| folded)
            .take(4)
            .map(|entry| library_icon(entry).glyph(theme.muted).size(px(14.)));
        let inside: Vec<_> = inside.collect();
        div()
            .id(("library-family", group as usize))
            .role(Role::Heading)
            .aria_level(3)
            .aria_label(heading)
            .aria_description(self.locale.quantity(rows.len()))
            .flex()
            .items_center()
            .h(px(HEADING))
            .px_1()
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(rgb(theme.muted))
            .text_size(px(metrics::CAPTION))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .map(|row| {
                if !self.library_can_fold(cx) {
                    return row.child(div().flex_1().min_w_0().truncate().child(heading));
                }
                let toggle = cx.listener(move |studio, _: &gpui::ClickEvent, w, c| {
                    studio.fold_library_family(group, !folded, w, c);
                });
                row.child(
                    button(theme, ("library-family-fold", group as usize))
                        .debug_selector(move || format!("library-family-fold-{group:?}"))
                        .key_context("LibraryFamily")
                        .track_focus(
                            &self
                                .library_families
                                .heading(group)
                                .clone()
                                .tab_stop(folded),
                        )
                        .aria_label(heading)
                        .aria_expanded(!folded)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_0()
                        .gap_1()
                        .child(
                            if folded {
                                Icon::Collapsed
                            } else {
                                Icon::Expanded
                            }
                            .glyph(theme.muted)
                            .size(px(12.)),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(heading))
                        .children(inside)
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(18.))
                                .text_right()
                                .font_weight(FontWeight::NORMAL)
                                .child(rows.len().to_string()),
                        )
                        .on_click(toggle),
                )
            })
    }

    /// What a search or a filter leaves, and what helps when that is little.
    /// Nothing is counted while the whole list is there to browse.
    fn library_status(
        &self,
        entries: &[&'static Entry],
        fields: Option<Rc<LibraryQueryFields>>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.library_can_fold(cx) {
            return None;
        }
        let none = entries.is_empty();
        let words = if none {
            self.library_nothing_words(cx).into()
        } else {
            live_status::library_matches(self.locale, entries.len())
        };
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                // With no match the list itself says why. This line then
                // only speaks.
                .h(px(if none { 0. } else { HEADING }))
                .overflow_hidden()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(live_status::library_inventory(theme, words)),
                )
                .when_some(fields, |row, fields| {
                    row.child(self.library_query_fields_control(fields, false, theme, cx))
                })
                .into_any_element(),
        )
    }

    /// The one step that shows more for these words.
    fn library_recovery(&self, cx: &App) -> Option<LibraryRecovery> {
        let reachable =
            self.property.is_none() && !self.file_busy && !self.library_search.is_composing(cx);
        reachable.then(|| LibraryRecovery::new(self, cx))?
    }

    /// Why the list is empty. It says the same thing as the step that helps.
    fn library_nothing_words(&self, cx: &App) -> SharedString {
        let locale = self.locale;
        let waiting = locale.label(Msg::Source("can't run yet", "chưa chạy được"));
        match self.library_catalog_results(cx).as_slice() {
            [entry] => format!("{} {waiting}", locale.label(entry.title)).into(),
            hidden @ [_, ..] => {
                let matches = live_status::library_matches(locale, hidden.len());
                format!("{matches} {waiting}").into()
            }
            [] if self.library_family().is_some() => locale
                .label(Msg::Source(
                    "No matches in this family",
                    "Không có kết quả trong nhóm này",
                ))
                .into(),
            [] => locale.label(Msg::NoMatchingActions).into(),
        }
    }

    /// No match, why, and the one step that helps.
    fn library_nothing(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let words = self.library_nothing_words(cx);
        let recovery = self.library_recovery(cx);
        div()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .min_w_0()
            .gap_2()
            .px_2()
            .py_6()
            .child(
                div()
                    .debug_selector(|| "library-nothing".into())
                    // The status above the list says it to a screen reader.
                    .w_full()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words.clone()),
            )
            .when_some(recovery, |row, recovery| {
                row.child(self.library_recovery_control(recovery, words, theme, cx))
            })
    }

    /// The name of the family at the top of the list, once its own heading
    /// has gone out of view. Paint only: the headings stay in the list.
    fn library_pinned_family(
        &self,
        headings: Vec<(usize, crate::catalog::Group)>,
        theme: Theme,
    ) -> impl IntoElement + use<> {
        let scroll = self.library_scroll.clone();
        let locale = self.locale;
        canvas(
            // After the list, so this frame's bounds and offset are known.
            move |bounds, window, cx| {
                let (slot, group) = headings
                    .iter()
                    .rev()
                    .find(|(slot, _)| *slot <= scroll.top_item())
                    .copied()?;
                let viewport = scroll.bounds();
                let visible = scroll.bounds_for_item(slot).is_some_and(|mut row| {
                    row.origin += scroll.offset();
                    row.size.height > px(0.)
                        && row.top() >= viewport.top() - px(0.5)
                        && row.bottom() <= viewport.bottom()
                });
                if visible {
                    return None;
                }
                let mut marker = div()
                    .debug_selector(move || format!("library-pinned-family-{group:?}"))
                    .size_full()
                    .into_any_element();
                marker.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(gpui::AvailableSpace::Definite),
                    window,
                    cx,
                );
                let label = locale.label(group.labels());
                let run = gpui::TextRun {
                    len: label.len(),
                    font: gpui::Font {
                        weight: FontWeight::SEMIBOLD,
                        ..gpui::font(adaptive::FAMILY)
                    },
                    color: rgb(theme.muted).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let size = px(metrics::CAPTION);
                // The row below the name is not under the pointer.
                window.insert_hitbox(bounds, gpui::HitboxBehavior::BlockMouseExceptScroll);
                let text = window.text_system();
                Some((text.shape_line(label.into(), size, &[run], None), marker))
            },
            move |bounds, pinned, window, cx| {
                let Some((line, mut marker)) = pinned else {
                    return;
                };
                window.paint_quad(fill(bounds, rgb(theme.workspace)));
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    let _ = line.paint(
                        point(bounds.left() + px(EDGE), bounds.top()),
                        px(HEADING),
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                });
                marker.paint(window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(HEADING))
    }

    pub(in crate::studio) fn library(
        &self,
        draft: Option<&Draft>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let blocked = self.property.is_some() || self.file_busy;
        let single = crate::workbench::Band::of(self.last_width) == crate::workbench::Band::Single;
        let entries = self.library_results(cx);
        // While text is being composed the rows stay as they are. Adding waits
        // by itself until the composition is done.
        let insertable = draft.is_some() && !blocked && self.in_memory.is_none();
        let fields = draft
            .filter(|_| insertable && !self.library_search.is_composing(cx))
            .and_then(|draft| self.library_query_fields_offer(draft, &entries, cx));
        let status = self.library_status(&entries, fields, theme, cx);
        let place = draft.map(|draft| self.library_place(draft));
        let mut list = div()
            .id("library-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.library_scroll)
            // With the border and the inset of a row this makes EDGE.
            .px(px(EDGE - 5.));
        let mut group = None;
        let mut headings = Vec::new();
        let mut folded = false;
        let mut slot = 0;
        for (index, &entry) in entries.iter().enumerate() {
            if group != Some(entry.group) {
                group = Some(entry.group);
                folded = self.library_folded(entry.group, cx);
                headings.push((slot, entry.group));
                slot += 1;
                let count = entries[index..]
                    .iter()
                    .take_while(|item| item.group == entry.group)
                    .count();
                let rows = &entries[index..index + count];
                list = list.child(self.library_family_heading(entry.group, rows, theme, cx));
            }
            if folded {
                continue;
            }
            slot += 1;
            list = list.child(match draft.zip(place.as_deref()) {
                Some((draft, place)) if insertable && entry.can_insert() => {
                    self.library_row(draft, entry, place, theme, cx)
                }
                _ => self.library_locked_row(entry, draft.is_some(), theme),
            });
        }
        if entries.is_empty() {
            list = list.child(self.library_nothing(theme, cx));
        } else if let Some(more) = self.library_recovery(cx) {
            let hidden = self.library_catalog_results(cx).len() - entries.len();
            let words: SharedString = match locale {
                Locale::En => format!("{hidden} more can't run yet"),
                Locale::Vi => format!("Còn {hidden} hành động chưa chạy được"),
            }
            .into();
            list = list.child(
                div()
                    .id("library-more")
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .px_1()
                    .py_2()
                    .text_color(rgb(theme.muted))
                    .child(div().flex_1().min_w_0().child(words.clone()))
                    .child(self.library_recovery_control(more, words, theme, cx)),
            );
        }
        let pinned = headings.len() > 1;
        let hint = insertable && !single && entries.iter().any(|entry| entry.can_insert());
        div()
            // No key of the canvas works in here: Delete would take a step away.
            .key_context("PanelHeader")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!blocked, |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .px_3()
                        .map(|header| if single { header.pt_1() } else { header.pt_2() })
                        .pb_1()
                        // Only the field takes the keys of a query. On the filter
                        // button the shortcuts of Studio work.
                        .child(div().key_context("LibraryQuery").flex_1().min_w_0().child(
                            self.library_search.field(
                                locale,
                                theme,
                                "lensweft.action-library.search",
                            ),
                        ))
                        .when_some(self.library_clear_control(theme, cx), |row, clear| {
                            row.child(clear)
                        })
                        .children(self.library_fold_all(theme, cx))
                        .child(self.library_filter(theme, cx)),
                )
            })
            .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, c| {
                if event.keystroke.key == "up"
                    && event.keystroke.modifiers == gpui::Modifiers::control()
                    && !event.is_held
                    && studio.return_to_library_query(w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if studio.move_library_edge(event, w, c)
                    || studio.page_library(event, w, c)
                    || studio.fold_library_from_key(event, w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                studio.move_library_family(event, w, c);
            }))
            .children(status)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .when(pinned, |view| {
                        view.child(self.library_pinned_family(headings, theme))
                    }),
            )
            .when(!blocked, |panel| {
                let all = Parts::new(theme, Density::Compact)
                    .check(
                        "library-show-all",
                        locale.label(SHOW_ALL),
                        self.library_show_all,
                    )
                    .debug_selector(|| "library-show-all".into())
                    .justify_start()
                    .key_context("ActivateChoice")
                    .on_click(cx.listener(|s, _, _, c| s.turn_every_action(c)))
                    .on_action(cx.listener(|s, _: &ActivateChoice, _, c| s.turn_every_action(c)));
                panel.child(
                    div()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .child(all),
                )
            })
            .when(self.in_memory.is_some() && !single, |panel| {
                let reason = locale.label(Msg::Source(
                    "Edit when the run ends.",
                    "Có thể sửa khi chạy xong.",
                ));
                panel.child(
                    div()
                        .id("library-run-lock")
                        .role(Role::Label)
                        .aria_label(reason)
                        .px_3()
                        .py_2()
                        .text_size(px(metrics::CAPTION))
                        .child(reason),
                )
            })
            .when(hint, |panel| {
                panel.child(
                    div()
                        .id("library-hint")
                        .debug_selector(|| "library-hint".into())
                        .role(Role::Label)
                        .aria_label(locale.label(Msg::ChooseActionShortcut))
                        .aria_description(locale.label(Msg::Source(
                            "Ctrl+PageDown / Ctrl+PageUp: move between action families",
                            "Ctrl+PageDown / Ctrl+PageUp: chuyển giữa các nhóm hành động",
                        )))
                        .flex_none()
                        .px_3()
                        .py_2()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(locale.label(Msg::ChooseActionShortcut)),
                )
            })
    }
}
