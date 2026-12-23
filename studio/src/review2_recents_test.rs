//! Independent review: device history edits a user makes in the Manager.
use super::*;
use crate::studio::preferences::Store;

const LOCK: &str = "recent-workflows.lock";

/// Three saved files in the device history, newest first, and the real Manager.
fn listed(
    app: &mut TestAppContext,
) -> (
    Entity<Studio>,
    &mut VisualTestContext,
    tempfile::TempDir,
    Vec<PathBuf>,
) {
    app.update(crate::ui::init_studio_kit);
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("prefs");
    let mut store = RecentStore::load(prefs.clone());
    let mut paths = Vec::new();
    for (stamp, name) in ["oldest.lwflow", "middle.lwflow", "newest.lwflow"]
        .into_iter()
        .enumerate()
    {
        let path = dir.path().join(name);
        fs::write(&path, Draft::sample().workflow_bytes()).unwrap();
        store
            .edit(&RecentEdit::Visit(
                &path,
                (1 + stamp as u64) * 60_000_000,
                None,
            ))
            .unwrap();
        paths.insert(0, path);
    }
    app.update(|app| {
        crate::studio::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let source = Store::load(prefs);
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, source));
    cx.simulate_resize(size(px(1024.), px(768.)));
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, _| s.locale = Locale::En);
    manager_from_workbench(&studio, cx);
    cx.simulate_keystrokes("tab tab");
    repaint_workspace_visit(cx);
    (studio, cx, dir, paths)
}

/// What a second Studio window does for the moment it publishes its history.
fn other_window_is_writing(dir: &tempfile::TempDir) -> fs::File {
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.path().join("prefs").join(LOCK))
        .unwrap();
    lock.lock().unwrap();
    lock
}

#[gpui::test]
fn a_removed_recent_does_not_return_with_the_next_open(app: &mut TestAppContext) {
    let (studio, cx, dir, paths) = listed(app);
    let lock = other_window_is_writing(&dir);
    cx.simulate_keystrokes("delete");
    repaint_workspace_visit(cx);
    drop(lock);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows, paths[1..], "the row leaves the list");
    });
    cx.simulate_keystrokes("escape");
    repaint_workspace_visit(cx);
    studio.update_in(cx, |s, w, c| s.load_file(paths[2].clone(), w, c));
    repaint_workspace_visit(cx);
    studio.read_with(cx, |s, _| {
        assert!(
            !s.recent_workflows.contains(&paths[0]),
            "REMOVED_RECENT_CAME_BACK: {:?}",
            s.recent_workflows
        );
    });
}

#[gpui::test]
fn every_removal_that_was_not_saved_is_reported(app: &mut TestAppContext) {
    let (studio, cx, dir, _paths) = listed(app);
    let _lock = other_window_is_writing(&dir);
    cx.simulate_keystrokes("delete");
    repaint_workspace_visit(cx);
    assert!(
        cx.debug_bounds("manager-history-warning").is_some(),
        "the first unsaved removal is reported"
    );
    cx.simulate_keystrokes("escape");
    repaint_workspace_visit(cx);
    manager_from_workbench(&studio, cx);
    cx.simulate_keystrokes("tab tab");
    repaint_workspace_visit(cx);
    cx.simulate_keystrokes("delete");
    repaint_workspace_visit(cx);
    assert!(
        cx.debug_bounds("manager-history-warning").is_some(),
        "SECOND_UNSAVED_REMOVAL_WAS_SILENT"
    );
}

#[gpui::test]
fn a_removal_not_saved_during_a_search_is_reported(app: &mut TestAppContext) {
    let (studio, cx, dir, paths) = listed(app);
    let _lock = other_window_is_writing(&dir);
    let find = cx.debug_bounds("manager-find").unwrap();
    cx.simulate_click(find.center(), Default::default());
    cx.simulate_input("newest");
    cx.simulate_keystrokes("enter");
    repaint_workspace_visit(cx);
    let remove = ["manager-remove-0", "manager-remove-1", "manager-remove-2"]
        .into_iter()
        .find_map(|name| cx.debug_bounds(name))
        .expect("the search lists the file");
    cx.simulate_click(remove.center(), Default::default());
    repaint_workspace_visit(cx);
    studio.read_with(cx, |s, _| {
        assert!(
            !s.recent_workflows.contains(&paths[0]),
            "the row is removed"
        );
    });
    assert!(
        cx.debug_bounds("manager-history-warning").is_some(),
        "an unsaved removal is reported while searching"
    );
}

#[gpui::test]
fn each_recent_row_has_its_own_remove_button_name(app: &mut TestAppContext) {
    let (_studio, cx, _dir, paths) = listed(app);
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let names: Vec<_> = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter(|n| n["aria"]["role"] == "Button")
        .filter_map(|n| n["aria"]["label"].as_str())
        .filter(|label| label.starts_with("Remove"))
        .collect();
    assert_eq!(names.len(), paths.len(), "{names:?}");
    let distinct: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(
        distinct.len(),
        names.len(),
        "SAME_ACCESSIBLE_NAME: {names:?}"
    );
}
