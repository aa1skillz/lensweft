//! What a run has to know before it starts: one dialog, with one question for
//! each value and each file. Nothing is opened or run before Run is pressed.
use super::*;
use crate::ui::parts::{Button, Density, Parts, Surface};
use jiff::{ToSpan, civil::Date as Day};
use lensweft_editor::Date;

const WIDTH: f32 = 640.;
/// Around the dialog. A low window has no room to spare for it.
const MARGIN: f32 = 32.;
const LOW: f32 = 520.;
const CELL: f32 = 32.;

/// A value that the run asks for.
pub(super) struct RunInput {
    pub(super) id: Id,
    pub(super) name: String,
    pub(super) ty: Scalar,
    pub(super) field: Entity<TextInput>,
    /// What the user answered before the last run of this workflow.
    pub(super) before: Option<String>,
    /// Yes and no.
    pub(super) choice: [FocusHandle; 2],
    /// Today, and the calendar.
    pub(super) day: [FocusHandle; 2],
    pub(super) _watch: gpui::Subscription,
}

/// The month that is open under a question for a date.
pub(super) struct Calendar {
    input: usize,
    /// The day that the keyboard is on.
    day: Day,
    /// Earlier, the days, later.
    focus: [FocusHandle; 3],
}

fn as_day(date: Date) -> Option<Day> {
    date.to_string().parse().ok()
}

/// A button for the mouse and for one press of Enter or Space. A key that is
/// held from the control before it must not answer, allow a file or run.
/// The key is taken on its way in: later the button would count it as a click
/// of its own, which it gives when the key goes up.
pub(in crate::studio) fn pressed(
    button: Stateful<Div>,
    c: &Context<Studio>,
    act: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + Clone + 'static,
) -> Stateful<Div> {
    let click = act.clone();
    button
        .capture_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
            let key = &e.keystroke;
            if key.modifiers == Modifiers::default() && matches!(&*key.key, "enter" | "space") {
                w.prevent_default();
                c.stop_propagation();
                if !e.is_held {
                    act(s, w, c);
                }
            }
        }))
        .on_click(c.listener(move |s, _, w, c| click(s, w, c)))
}

impl RunInput {
    pub(super) fn stops(&self, c: &App) -> Vec<FocusHandle> {
        let field = self.field.focus_handle(c);
        match self.ty {
            Scalar::Boolean => self.choice.to_vec(),
            Scalar::Date => [field].into_iter().chain(self.day.clone()).collect(),
            _ => vec![field],
        }
    }

    pub(super) fn first_focus(&self, c: &App) -> FocusHandle {
        self.stops(c).swap_remove(0)
    }

    /// The day in the field, in the one form that a run takes.
    fn typed_day(&self, c: &App) -> Option<Day> {
        as_day(Date::from_wire(self.field.read(c).value())?)
    }

    /// Where the month opens: at the day in the field, or about now.
    fn first_day(&self, c: &App) -> Day {
        let now = || jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC);
        self.typed_day(c)
            .or_else(|| as_day(crate::today::today()?))
            .unwrap_or_else(|| now().date())
    }
}

impl Calendar {
    fn stops(&self) -> impl Iterator<Item = FocusHandle> + '_ {
        self.focus.iter().cloned()
    }

    /// The first day of the first week that has a day of this month.
    fn first(&self) -> Option<Day> {
        let first = self.day.first_of_month();
        let back = i64::from(first.weekday().to_monday_zero_offset());
        first.checked_sub(back.days()).ok()
    }
}

/// The years that a date of a workflow can have.
fn in_years(day: &Day) -> bool {
    (1..=9999).contains(&day.year())
}

/// "December 2026"
fn month_words(day: Day, locale: Locale) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (month, year) = (day.month(), day.year());
    match locale {
        Locale::En => format!("{} {year}", MONTHS[month as usize - 1]),
        Locale::Vi => format!("Tháng {month} năm {year}"),
    }
}

impl Panel {
    /// Everything that Tab reaches, with the question it belongs to.
    fn stops(&self, c: &App) -> Vec<(FocusHandle, Option<usize>)> {
        let mut stops = Vec::new();
        for (at, input) in self.inputs.iter().enumerate() {
            stops.extend(input.stops(c).into_iter().map(|stop| (stop, Some(at))));
            if let Some(calendar) = self.calendar.as_ref().filter(|open| open.input == at) {
                stops.extend(calendar.stops().map(|stop| (stop, Some(at))));
            }
        }
        let first = self.inputs.len();
        let files = self.files.controls();
        stops.extend(files.map(|(row, stop)| (stop, Some(first + row))));
        if !self.unsupported_inputs {
            stops.push((self.launch.clone(), None));
        }
        stops.push((self.back.clone(), None));
        stops.push((self.close.clone(), None));
        stops
    }
}

impl Studio {
    /// The answers of the last run, for the next one of the same workflow. They
    /// are only in memory.
    pub(super) fn keep_answers(&mut self, panel: &Panel, c: &App) {
        self.last_answers = panel
            .inputs
            .iter()
            .map(|input| {
                let answer = input.field.read(c).value().to_owned();
                (input.id.clone(), (input.ty, answer))
            })
            .collect();
    }

    fn answer(&mut self, at: usize, value: &str, w: &mut Window, c: &mut Context<Self>) {
        let input = self.in_memory.as_ref().and_then(|p| p.inputs.get(at));
        if let Some(field) = input.map(|input| input.field.clone()) {
            field.update(c, |field, c| field.restore_value(value, w, c));
            c.notify();
        }
    }

    fn answer_today(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        if let Some(today) = crate::today::today() {
            self.answer(at, &today.to_string(), w, c);
        }
    }

    /// The open month goes to the day that its field now has.
    pub(super) fn follow_typed_day(&mut self, c: &App) {
        let Some(panel) = self.in_memory.as_mut() else {
            return;
        };
        if let Some(calendar) = &mut panel.calendar
            && let Some(day) = panel.inputs[calendar.input].typed_day(c)
        {
            calendar.day = day;
        }
    }

    /// The month can be taller than what is left of a low dialog. Its room is
    /// known only after it has been drawn once.
    fn show_month(&self, w: &mut Window, c: &mut Context<Self>) {
        let panel = self.in_memory.as_ref();
        let Some((scroll, at)) = panel.and_then(|panel| {
            let at = panel.calendar.as_ref()?.input;
            Some((panel.setup_scroll.clone(), at))
        }) else {
            return;
        };
        c.on_next_frame(w, move |_, w, c| {
            c.on_next_frame(w, move |_, _, c| {
                let view = scroll.bounds();
                match scroll.bounds_for_item(at) {
                    Some(item) if item.size.height > view.size.height => {
                        scroll.set_offset(point(px(0.), view.bottom() - item.bottom()))
                    }
                    _ => scroll.scroll_to_item(at),
                }
                c.notify();
            });
            c.notify();
        });
    }

    fn toggle_calendar(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = self.in_memory.as_mut() else {
            return;
        };
        let Some(input) = panel.inputs.get(at) else {
            return;
        };
        if panel.calendar.take_if(|open| open.input == at).is_some() {
            w.focus(&input.day[1].clone(), c);
        } else {
            let day = input.first_day(c);
            let focus = std::array::from_fn(|_| c.focus_handle().tab_stop(true));
            w.focus(&focus[1], c);
            panel.calendar = Some(Calendar {
                input: at,
                day,
                focus,
            });
            self.show_month(w, c);
        }
        c.notify();
    }

    fn move_calendar(&mut self, day: Option<Day>, w: &mut Window, c: &mut Context<Self>) {
        let calendar = self.in_memory.as_mut().and_then(|p| p.calendar.as_mut());
        if let Some((calendar, day)) = calendar.zip(day) {
            calendar.day = day;
            self.show_month(w, c);
            c.notify();
        }
    }

    /// The day goes into the field, and the month closes.
    fn take_day(&mut self, at: usize, day: Day, w: &mut Window, c: &mut Context<Self>) {
        self.answer(at, &day.to_string(), w, c);
        self.toggle_calendar(at, w, c);
    }

    fn calendar_key(&mut self, key: &str, w: &mut Window, c: &mut Context<Self>) -> bool {
        let calendar = self.in_memory.as_ref().and_then(|p| p.calendar.as_ref());
        let Some((at, day)) = calendar.map(|open| (open.input, open.day)) else {
            return false;
        };
        let to = match key {
            "left" => day.checked_sub(1.day()),
            "right" => day.checked_add(1.day()),
            "up" => day.checked_sub(7.days()),
            "down" => day.checked_add(7.days()),
            "pageup" => day.checked_sub(1.month()),
            "pagedown" => day.checked_add(1.month()),
            "home" => Ok(day.first_of_month()),
            "end" => Ok(day.last_of_month()),
            "enter" | "space" => {
                self.take_day(at, day, w, c);
                return true;
            }
            _ => return false,
        };
        self.move_calendar(to.ok().filter(in_years), w, c);
        true
    }

    pub(super) fn questions_view(
        &self,
        panel: &Panel,
        window: &Window,
        c: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Comfortable);
        let mut shell = self.measure_shell(window, c.text_scale_factor());
        shell.layout.drawer = None;
        self.canvas_controls
            .borrow_mut()
            .values_mut()
            .for_each(|control| control.drawn = false);
        let extent = window_frame::screen_size(window);
        let (wide, high) = (f32::from(extent.width), f32::from(extent.height));
        let low = high < LOW;
        let margin = if low || wide < WIDTH { 8. } else { MARGIN };
        let room = (high - shell.layout.chrome.tabs as f32 - 2. * margin).max(0.);
        let name = self.document.title();
        let name = name.strip_suffix(".lwflow").unwrap_or(&name);
        let step = match &panel.reach {
            Reach::UpTo(step) => self.document.editable().and_then(|draft| {
                let node = draft.node(step)?;
                Some(draft.localized_title(node, locale).to_owned())
            }),
            Reach::All | Reach::StepByStep => None,
        };
        let title = match (locale, &panel.reach, step) {
            (Locale::En, _, Some(step)) => format!("Run up to {step}"),
            (Locale::Vi, _, Some(step)) => format!("Chạy đến {step}"),
            (Locale::En, Reach::StepByStep, _) => format!("Run {name} step by step"),
            (Locale::Vi, Reach::StepByStep, _) => format!("Chạy {name} từng bước"),
            (Locale::En, ..) => format!("Run {name}"),
            (Locale::Vi, ..) => format!("Chạy {name}"),
        };
        let (body, stops) = (self.questions(panel, theme, c), panel.stops(c));
        let close = say("Close", "Đóng");
        let button = |id: &'static str, kind, words: &'static str, icon, focus: &FocusHandle| {
            parts
                .button(id, kind, words, icon)
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(focus)
        };
        let shut = button(
            "run-questions-close",
            Button::Icon,
            close,
            Some(Icon::Close),
            &panel.close,
        );
        let shut = pressed(shut, c, |s, w, c| s.leave_run(w, c));
        let launch = panel.launch.clone();
        let run = button(
            "runtime-v1-submit",
            Button::Run,
            say("Run", "Chạy"),
            Some(Icon::Start),
            &panel.launch,
        );
        let run = pressed(run, c, move |s, w, c| s.invoke_in_memory_run(&launch, w, c));
        let back = panel.back.clone();
        let cancel = button(
            "runtime-v1-back",
            Button::Quiet,
            say("Cancel", "Hủy"),
            None,
            &panel.back,
        );
        let cancel = pressed(cancel, c, move |s, w, c| {
            s.invoke_in_memory_back(&back, w, c)
        });
        let dialog = parts
            .surface("runtime-v1-dialog", Surface::Dialog, title.clone())
            .debug_selector(|| "runtime-v1-dialog".into())
            .occlude()
            .w(px((wide - 2. * margin).clamp(0., WIDTH)))
            .max_h(px(room))
            .overflow_hidden()
            .on_key_down(c.listener(|s, e: &KeyDownEvent, w, c| {
                if e.keystroke.modifiers == Modifiers::default() && e.keystroke.key == "escape" {
                    if !e.is_held {
                        s.leave_question(w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex_none()
                    .px_6()
                    .when(low, |head| head.py_2())
                    .when(!low, |head| head.pt_5().pb_3())
                    .child(parts.dialog_header(title, shut)),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_6()
                    .py(px(if low { 8. } else { 14. }))
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(div().flex_1().when(panel.loading_connections, |status| {
                        let label = locale.label(web_connections::LOADING);
                        status.child(
                            parts
                                .caption(label)
                                .id("connection-check")
                                .role(Role::Status)
                                .aria_label(label),
                        )
                    }))
                    .child(cancel)
                    .when(!panel.unsupported_inputs, |foot| foot.child(run)),
            );
        let still = |_: &gpui::MouseDownEvent, w: &mut Window, c: &mut App| {
            w.prevent_default();
            c.stop_propagation();
        };
        div()
            .id("runtime-v1-run-designer")
            .debug_selector(|| "runtime-v1-run-designer".into())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(rgb(theme.ground))
            .text_color(rgb(theme.ink))
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .capture_key_up(c.listener(Self::run_key_up))
            .capture_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                s.question_key(&stops, event, w, c);
            }))
            .child(self.shell_bar(&shell, theme, c))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.run_body(&shell, theme, window, c))
                    .child(
                        div()
                            .id("runtime-v1-readonly-designer-scrim")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .flex()
                            .flex_col()
                            .items_center()
                            .p(px(margin))
                            // No veil: laid over the whole window and taken
                            // away again it would be a flash.
                            .on_mouse_down(MouseButton::Left, still)
                            .on_mouse_down(MouseButton::Right, still)
                            // Files that were dropped a moment ago ask nothing.
                            .when(!self.asks_nothing(panel), |place| {
                                place.child(TabPlace::Below.wrap(dialog))
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Escape closes the month first, then the dialog. While letters are being
    /// composed it belongs to them.
    fn leave_question(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let panel = self.in_memory.as_ref();
        let composing = |input: &RunInput| input.field.read(c).is_composing();
        if panel.is_some_and(|panel| panel.inputs.iter().any(composing)) {
            return;
        }
        match panel.and_then(|panel| Some(panel.calendar.as_ref()?.input)) {
            Some(at) => self.toggle_calendar(at, w, c),
            None => self.leave_run(w, c),
        }
    }

    /// Tab stays in the dialog, and a key of the workbench behind it brings the
    /// keyboard back.
    fn question_key(
        &mut self,
        stops: &[(FocusHandle, Option<usize>)],
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let plain = key.modifiers == Modifiers::default();
        let shift = key.modifiers == Modifiers::shift();
        let stops: Vec<_> = stops.iter().filter(|(s, _)| s.is_rendered(w)).collect();
        let at = stops.iter().position(|(stop, _)| stop.is_focused(w));
        let in_month = self.in_memory.as_ref().is_some_and(|panel| {
            let calendar = panel.calendar.as_ref();
            calendar.is_some_and(|calendar| calendar.focus[1].is_focused(w))
        });
        let in_text = self.in_memory.as_ref().is_some_and(|panel| {
            let field = |input: &RunInput| input.field.focus_handle(c).is_focused(w);
            panel.inputs.iter().any(field)
        });
        match key.key.as_str() {
            // Nothing runs yet, and the key of Stop never starts a run.
            "f5" if shift => {}
            "f5" if key.modifiers == Modifiers::control() => {
                let run = self.in_memory.as_ref().map(|panel| panel.launch.clone());
                if let Some(run) = run.filter(|_| !event.is_held) {
                    self.invoke_in_memory_run(&run, w, c);
                }
            }
            "tab" if (plain || shift) && !stops.is_empty() => {
                let step = if shift { stops.len() - 1 } else { 1 };
                let next = at.map_or(0, |at| (at + step) % stops.len());
                let (stop, question) = stops[next];
                if let (Some(question), Some(panel)) = (question, &self.in_memory) {
                    panel.setup_scroll.scroll_to_item(*question);
                }
                w.focus(stop, c);
            }
            // The first press asked. The ones that follow while the key is held
            // answer nothing. A held space in a text is a row of spaces.
            "enter" | "space" if plain && event.is_held && !in_text => {}
            "escape" if plain && at.is_none() => {
                if !event.is_held {
                    self.leave_question(w, c);
                }
            }
            key if plain && in_month && self.calendar_key(key, w, c) => {}
            _ if at.is_none() => {
                if let Some((stop, _)) = stops.first() {
                    w.focus(stop, c);
                }
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    fn questions(&self, panel: &Panel, theme: Theme, c: &Context<Self>) -> AnyElement {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let note = |id: &'static str, words: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Status)
                .aria_label(words)
                .flex_none()
                .whitespace_normal()
                .text_color(rgb(theme.muted))
                .child(words)
        };
        if panel.unsupported_inputs {
            return div()
                .px_6()
                .pb_4()
                .child(note(
                    "runtime-v1-status",
                    say(
                        "This workflow asks for something that a run cannot ask for yet. It can ask for texts, yes or no, whole numbers, dates and files, 256 at most.",
                        "Quy trình này hỏi một thứ mà lượt chạy chưa hỏi được. Hiện hỏi được văn bản, có hoặc không, số nguyên, ngày và tệp, tối đa 256 mục.",
                    ),
                ))
                .into_any_element();
        }
        let question = |at: usize, body: Div| {
            div()
                .flex()
                .flex_none()
                .gap_3()
                .py_4()
                .when(at > 0, |row| {
                    row.border_t_1().border_color(rgb(theme.border))
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .rounded_full()
                        .bg(rgb(theme.pressed))
                        .text_size(px(metrics::CAPTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(locale.quantity(at + 1)),
                )
                .child(body.flex_1().min_w_0())
        };
        let values = panel.inputs.iter().enumerate();
        let values =
            values.map(|(at, input)| question(at, self.value_question(panel, at, input, theme, c)));
        let first = panel.inputs.len();
        let files = self.run_file_rows(&panel.files, theme, c);
        let files = files.into_iter().enumerate();
        let files_note =
            || self.run_file_heading(&panel.files, self.starts_by_itself(panel), theme);
        let files = files.map(|(row, file)| {
            // The note stands by the files, not above a question about a value.
            let body = div().flex().flex_col().gap_2().child(file);
            question(
                first + row,
                body.children((row == 0 && first > 0).then(files_note)),
            )
        });
        let heading =
            (first == 0 && !panel.files.is_empty()).then(|| div().px_6().child(files_note()));
        div()
            .flex()
            .flex_col()
            .flex_shrink(1.)
            .min_h_0()
            .children(heading)
            .child(
                div()
                    .id("runtime-v1-setup-aperture")
                    .debug_selector(|| "runtime-v1-setup-aperture".into())
                    .flex()
                    .flex_col()
                    .flex_shrink(1.)
                    .min_h_0()
                    .px_6()
                    .overflow_y_scroll()
                    .track_scroll(&panel.setup_scroll)
                    .children(values)
                    .children(files)
                    .children(self.not_asked(panel, theme)),
            )
            .when(panel.inputs.is_empty() && panel.files.is_empty(), |body| {
                body.child(div().px_6().pb_4().child(note(
                    "runtime-v1-status",
                    say(
                        "Nothing to fill in. Press Run to start.",
                        "Không cần nhập gì thêm. Nhấn Chạy để bắt đầu.",
                    ),
                )))
            })
            .into_any_element()
    }

    /// What the run takes from the workflow without a question.
    fn not_asked(&self, panel: &Panel, theme: Theme) -> Option<Stateful<Div>> {
        const LISTED: usize = 6;
        if panel.saved.is_empty() || panel.inputs.is_empty() && panel.files.is_empty() {
            return None;
        }
        let locale = self.locale;
        let names = panel.saved.iter().take(LISTED).map(|(_, name)| &**name);
        let mut names = names.collect::<Vec<_>>().join(", ");
        if let Some(more) = panel
            .saved
            .len()
            .checked_sub(LISTED)
            .filter(|more| *more > 0)
        {
            names += &match locale {
                Locale::En => format!(" and {} more", locale.quantity(more)),
                Locale::Vi => format!(" và {} mục nữa", locale.quantity(more)),
            };
        }
        let words = match locale {
            Locale::En => format!("Saved in the workflow, not asked: {names}"),
            Locale::Vi => format!("Đã lưu trong quy trình, không hỏi: {names}"),
        };
        Some(
            Parts::new(theme, Density::Comfortable)
                .note(words.clone())
                .id("run-not-asked")
                .debug_selector(|| "run-not-asked".into())
                .role(Role::Label)
                .aria_label(words)
                .flex_none()
                .py_3()
                .border_t_1()
                .border_color(rgb(theme.border)),
        )
    }

    fn value_question(
        &self,
        panel: &Panel,
        at: usize,
        input: &RunInput,
        theme: Theme,
        c: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let stable = input.id.as_str().to_owned();
        let answer = input.field.read(c).value();
        let error = panel.validate_inputs.then(|| input.parse(c).err());
        let error = error.flatten().map(|error| locale.label(error));
        let again = input.before.as_deref() == Some(answer) && !answer.is_empty();
        let hint = match input.ty {
            _ if again => Some(say(
                "The same answer as last time.",
                "Như câu trả lời lần trước.",
            )),
            Scalar::Integer => Some(say("A whole number.", "Một số nguyên.")),
            Scalar::Date => Some(say(
                "Year, month and day, like 2026-12-22.",
                "Năm, tháng, ngày, như 2026-12-22.",
            )),
            _ => None,
        };
        let field = |c: &Context<Self>| match input.ty {
            Scalar::Boolean => self.yes_or_no(at, input, theme, c).into_any_element(),
            Scalar::Date => self
                .day_question(panel, at, input, theme, c)
                .into_any_element(),
            _ => input.field.clone().into_any_element(),
        };
        let selector = format!("runtime-v1-input-{stable}");
        div()
            .flex()
            .flex_col()
            .gap_2()
            .debug_selector(move || selector)
            .child(
                div()
                    .whitespace_normal()
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(input.name.clone()),
            )
            .child(field(c))
            .children(hint.filter(|_| error.is_none()).map(|hint| {
                div()
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(hint)
            }))
            .children(error.map(|error| {
                div()
                    .debug_selector(move || format!("runtime-v1-error-{stable}"))
                    .id(format!("run-error-{}", input.id.as_str()))
                    .role(Role::Status)
                    .aria_label(format!("{} · {error}", input.name))
                    .whitespace_normal()
                    .text_color(rgb(theme.danger))
                    .child(error)
            }))
    }

    fn yes_or_no(
        &self,
        at: usize,
        input: &RunInput,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Comfortable);
        let answer = input.field.read(c).value();
        let choices = [
            ("true", Msg::Source("Yes", "Có"), "run-answer-yes"),
            ("false", Msg::Source("No", "Không"), "run-answer-no"),
        ];
        let choices = choices.into_iter().zip(&input.choice);
        let choices = choices.map(|((value, words, name), focus)| {
            let choice = parts
                .segment((name, at), locale.label(words), answer == value)
                .debug_selector(move || format!("{name}-{at}"))
                .flex_none()
                .track_focus(focus);
            pressed(choice, c, move |s, w, c| s.answer(at, value, w, c))
        });
        parts
            .segments(("run-answer", at), input.name.clone())
            .self_start()
            .children(choices)
    }

    fn day_question(
        &self,
        panel: &Panel,
        at: usize,
        input: &RunInput,
        theme: Theme,
        c: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Comfortable);
        let calendar = panel.calendar.as_ref().filter(|open| open.input == at);
        let [today, month] = &input.day;
        // Without the time zone of the computer nobody knows which day it is.
        let knows_today = crate::today::today().is_some();
        let words = say("Choose a day", "Chọn ngày");
        let open = parts
            .button(
                ("run-calendar", at),
                Button::Icon,
                words,
                Some(Icon::Calendar),
            )
            .debug_selector(move || format!("run-calendar-{at}"))
            .aria_label(format!("{words} · {}", input.name))
            .flex_none()
            .aria_expanded(calendar.is_some())
            .track_focus(month);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(180.)).flex_none().child(input.field.clone()))
                    .when(knows_today, |row| {
                        let words = say("Today", "Hôm nay");
                        let button = parts
                            .button(("run-today", at), Button::Secondary, words, None)
                            .debug_selector(move || format!("run-today-{at}"))
                            .aria_label(format!("{words} · {}", input.name))
                            .flex_none()
                            .track_focus(today);
                        row.child(pressed(button, c, move |s, w, c| s.answer_today(at, w, c)))
                    })
                    .child(pressed(open, c, move |s, w, c| s.toggle_calendar(at, w, c))),
            )
            .children(calendar.and_then(|calendar| self.month_view(calendar, input, theme, c)))
    }

    fn month_view(
        &self,
        calendar: &Calendar,
        input: &RunInput,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let at = calendar.input;
        let (on, first) = (calendar.day, calendar.first()?);
        let chosen = input.typed_day(c);
        let today = crate::today::today().and_then(as_day);
        let title = month_words(on, locale);
        let [earlier, days, later] = &calendar.focus;
        let turn = |id: &'static str, words, icon, focus: &FocusHandle, months: i64| {
            // At the first and the last month there is nothing to go to.
            let to = on.checked_add(months.months()).ok().filter(in_years)?;
            let button = parts
                .button(id, Button::Icon, words, Some(icon))
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(focus);
            Some(pressed(button, c, move |s, w, c| {
                s.move_calendar(Some(to), w, c)
            }))
        };
        let names = match locale {
            Locale::En => ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"],
            Locale::Vi => ["T2", "T3", "T4", "T5", "T6", "T7", "CN"],
        };
        let cell = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(CELL))
        };
        let weeks = (0..6).map(|week| {
            let days = (0..7).filter_map(move |day| {
                let day = first.checked_add((week * 7 + day).days()).ok()?;
                // A day of another month is only a space.
                Some((day.first_of_month() == on.first_of_month()).then_some(day))
            });
            div().flex().children(days.map(|day| {
                let Some(day) = day else {
                    return cell().into_any_element();
                };
                let is = chosen == Some(day);
                let number = day.day();
                cell()
                    .id(("run-day", number as usize))
                    .debug_selector(move || format!("run-day-{number}"))
                    .role(Role::GridCell)
                    .aria_label(day.to_string())
                    .aria_selected(is)
                    .h(px(28.))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(today == Some(day), |cell| {
                        cell.border_color(rgb(theme.control_outline))
                    })
                    .when(day == on, |cell| {
                        cell.border_color(rgb(theme.ink)).aria_active_descendant()
                    })
                    .map(|cell| match is {
                        true => cell.bg(rgb(theme.accent)).text_color(rgb(theme.accent_on)),
                        false => cell.hover(move |cell| cell.bg(rgb(theme.hover))),
                    })
                    .child(number.to_string())
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(c.listener(move |s, _, w, c| s.take_day(at, day, w, c)))
                    .into_any_element()
            }))
        });
        Some(
            div()
                .id("run-month")
                .debug_selector(|| "run-month".into())
                .role(Role::Group)
                .aria_label(title.clone())
                .self_start()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.panel))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl_2()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.clone()),
                        )
                        .children(turn(
                            "run-month-earlier",
                            say("The month before", "Tháng trước"),
                            Icon::Back,
                            earlier,
                            -1,
                        ))
                        .children(turn(
                            "run-month-later",
                            say("The month after", "Tháng sau"),
                            Icon::Right,
                            later,
                            1,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .children(names.map(|name| cell().child(name))),
                )
                .child(
                    div()
                        .id("run-days")
                        .role(Role::Grid)
                        .aria_label(title)
                        .track_focus(days)
                        .focus_visible(move |days| theme.focus_ring(days))
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .flex()
                        .flex_col()
                        .children(weeks),
                ),
        )
    }
}

/// A person reads what the dialog asks before pressing anything in it.
#[cfg(test)]
pub(in crate::studio) fn read_first(cx: &mut gpui::VisualTestContext) {
    cx.executor().advance_clock(super::SECOND_PRESS);
    cx.run_until_parked();
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "run_questions_test.rs"]
mod tests;
