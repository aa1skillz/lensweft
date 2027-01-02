use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use std::{cell::Cell, rc::Rc};

type Answered = Rc<Cell<Option<usize>>>;

struct Below(FocusHandle);

impl Render for Below {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.0)
    }
}

fn ask<'a>(
    cx: &'a mut TestAppContext,
    answers: &[PromptButton],
    (width, height): (f32, f32),
) -> (Answered, FocusHandle, &'a mut VisualTestContext) {
    cx.update(|cx| {
        crate::ui::init_studio_kit(cx);
        crate::ui::apply_theme(false, cx);
        install(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| Below(cx.focus_handle()));
    cx.simulate_resize(size(px(width), px(height)));
    let below = view.read_with(cx, |view, _| view.0.clone());
    let answer = cx.update(|window, cx| {
        window.activate_window();
        window.focus(&below, cx);
        window.prompt(
            PromptLevel::Warning,
            "Save December orders?",
            Some("Your last changes are not saved yet."),
            answers,
            cx,
        )
    });
    let answered = Answered::default();
    let into = answered.clone();
    cx.update(|_, cx| {
        cx.spawn(async move |_| into.set(answer.await.ok()))
            .detach();
    });
    draw(cx);
    (answered, below, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn leave() -> [PromptButton; 3] {
    [
        PromptButton::cancel("Cancel"),
        PromptButton::new("Don't save"),
        PromptButton::new("Save"),
    ]
}

#[gpui::test]
fn the_answers_stand_in_their_places_at_every_size(cx: &mut TestAppContext) {
    for at in [(1440., 900.), (640., 430.)] {
        let (_answer, _, cx) = ask(cx, &leave(), at);
        let card = cx.debug_bounds("prompt-card").unwrap();
        assert!(f32::from(card.size.width) <= WIDTH);
        assert!(card.left() >= px(0.) && card.right() <= px(at.0));
        let [cancel, drop, save] = ["prompt-answer-0", "prompt-answer-1", "prompt-answer-2"]
            .map(|answer| cx.debug_bounds(answer).unwrap());
        assert!(
            drop.left() - card.left() < px(20.),
            "what loses stands apart"
        );
        assert!(drop.right() < cancel.left() && cancel.right() < save.left());
        assert!(card.right() - save.right() < px(20.));
    }
}

#[gpui::test]
fn the_keyboard_starts_on_what_loses_nothing_and_stays_inside(cx: &mut TestAppContext) {
    let (answer, below, cx) = ask(cx, &leave(), (1440., 900.));
    // Save has the keyboard. Tab goes around the three answers.
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    arm_for_test(cx);
    cx.simulate_keystrokes("shift-tab shift-tab enter");
    draw(cx);
    assert_eq!(answer.get(), Some(2));
    assert!(cx.debug_bounds("prompt-card").is_none());
    cx.update(|window, _| assert!(below.is_focused(window), "back to where it was"));

    let two = [PromptButton::cancel("Cancel"), PromptButton::new("Discard")];
    let (answer, _, cx) = ask(cx, &two, (1440., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(answer.get(), Some(0), "Enter alone loses nothing");
}

#[gpui::test]
fn escape_and_a_press_answer_once(cx: &mut TestAppContext) {
    let (answer, _, cx) = ask(cx, &leave(), (640., 430.));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(answer.get(), Some(0));

    let (answer, below, cx) = ask(cx, &leave(), (640., 430.));
    // A redraw in the workbench can give focus to a control behind the prompt.
    cx.update(|window, c| window.focus(&below, c));
    draw(cx);
    cx.update(|window, c| window.simulate_next_frame(c));
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(answer.get(), Some(0));

    let (answer, _, cx) = ask(cx, &leave(), (640., 430.));
    let outside = gpui::point(px(8.), px(8.));
    cx.simulate_click(outside, Modifiers::default());
    assert_eq!(answer.get(), None, "a press outside is no answer");
    let drop = cx.debug_bounds("prompt-answer-1").unwrap();
    cx.simulate_click(drop.center(), Modifiers::default());
    draw(cx);
    assert_eq!(answer.get(), None);
    arm_for_test(cx);
    cx.simulate_click(drop.center(), Modifiers::default());
    draw(cx);
    assert_eq!(answer.get(), Some(1));
}

#[gpui::test]
fn continuing_requires_frames_and_time_but_cancel_is_immediate(cx: &mut TestAppContext) {
    let buttons = [
        PromptButton::cancel("Cancel"),
        PromptButton::new("Continue"),
    ];
    let (answer, _, cx) = ask(cx, &buttons, (900., 600.));
    cx.simulate_keystrokes("tab enter");
    assert_eq!(answer.get(), None);
    cx.executor().advance_clock(PRESENTATION_TIME);
    cx.simulate_keystrokes("enter");
    assert_eq!(answer.get(), None, "time alone is insufficient");
    cx.simulate_keystrokes("tab");
    arm_for_test(cx);
    cx.simulate_keystrokes("tab enter");
    draw(cx);
    assert_eq!(answer.get(), Some(1));
}

/// The key that asked is often still down when the question shows.
#[gpui::test]
fn a_key_that_is_still_down_answers_nothing(cx: &mut TestAppContext) {
    let (answer, _, cx) = ask(cx, &leave(), (900., 600.));
    arm_for_test(cx);
    for key in ["enter", "space"] {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
        assert_eq!(answer.get(), None, "{key}");
    }
}
