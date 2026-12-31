use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::WorkflowDraft;
use lensweft_editor::{EditorSession, WorkflowDocument};

pub(super) fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    settle(cx);
}

pub(super) fn form(studio: &Studio) -> &BindingForm {
    let Phase::Bindings(form) = &studio.picker.as_ref().expect("open picker").phase else {
        panic!("expected a Browser binding form");
    };
    form
}

pub(super) fn mount(
    app: &mut TestAppContext,
    draft: Draft,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1440.), px(900.)));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, c);
        w.activate_window();
        w.focus(&s.search_trigger, c);
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

pub(super) fn add(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &'static str) {
    studio.update_in(cx, |s, w, c| {
        let slot = s.document.editable().unwrap().target_after_selection();
        s.open_picker(slot, None, true, w, c);
        s.choose_entry(crate::catalog::registered_entry(id, 1).unwrap(), w, c);
    });
    settle(cx);
}

pub(super) fn target(studio: &Studio) -> &BrowserTargetDraft {
    form(studio)
        .rows
        .iter()
        .find_map(|row| row.browser_target.as_ref())
        .unwrap()
}

#[gpui::test]
fn browser_dismiss_unmounted_strategy_keeps_the_draft(app: &mut TestAppContext) {
    let document =
        WorkflowDocument::with_variables(Id::new("browser_unmount").unwrap(), 1, vec![], vec![])
            .unwrap();
    let draft = Draft::new(WorkflowDraft::new("Browser", EditorSession::new(document)));
    let (studio, cx) = mount(app, draft);
    add(&studio, cx, crate::catalog::BROWSER_WAIT_ID);
    let (strategy, value) = studio.read_with(cx, |s, _| {
        (target(s).strategy.clone(), target(s).value.clone())
    });
    studio.update_in(cx, |s, w, c| {
        w.focus(&value.focus_handle(c), c);
        form(s).reveal_focus(w, c);
    });
    cx.simulate_input("invoice-status");
    settle(cx);
    click(cx, "browser-target-find-by");
    assert!(cx.debug_bounds("browser-target-options").is_some());

    // Detach the picker across a frame while retaining its draft. Reattach it
    // and deliver Escape before the next frame can register its focus handles.
    let picker = studio.update_in(cx, |s, w, c| {
        let picker = s.picker.take().unwrap();
        w.focus(&s.search_trigger, c);
        c.notify();
        picker
    });
    settle(cx);
    assert!(cx.update(|w, _| !strategy.is_rendered(w)));
    studio.update(cx, |s, _| s.picker = Some(picker));
    cx.simulate_keystrokes("escape");
    settle(cx);
    studio.read_with(cx, |s, c| {
        assert!(s.picker.is_some(), "first Escape keeps the form");
        assert!(target(s).cursor.get().is_none());
        assert_eq!(value.read(c).value(), "invoice-status");
    });
    assert!(cx.update(|w, _| !strategy.is_focused(w)));

    cx.simulate_keystrokes("escape");
    settle(cx);
    studio.read_with(cx, |s, _| assert!(s.no_open_form()));
}
