# Studio structural editing on Linux

Linux aarch64, Rust 1.100.0, GPUI 0.3.0, X11 on Xvfb with Mesa software rendering. Synthetic Intake review sample. Base `715127c2a7177f8fba8d7632deee5390f082e824`. The draft PR records the exact head and tree.

## Input trace

| Input | Observed |
| --- | --- |
| 1366×768, Shift+F10 | [Vertical menu](vertical.png) at revision 0. Move earlier is unavailable for the first action. |
| Escape, Alt+3, Alt+Down | [Steps](steps.png) at revision 1. Log intake follows the entire If block and retains focus. |
| Alt+2, Delete | [Horizontal](deleted.png) at revision 2. The If block survives. |
| Ctrl+Z, resize to 640×430, F, right-click Log intake | [Context menu](narrow.png) at revision 3. Undo restored the action and the menu fits inside the window. |
| Click the Actions button outside the menu | [Dismissal](outside.png) retains revision 3 without opening the drawer. |

## Verification log

Run the editor tests from the repository root. Run Studio checks from `studio/` with `CARGO_PROFILE_DEV_DEBUG=0` after offline Hero preparation. Local paths omitted.

```text
$ cargo test -p lensweft-editor --locked --offline --test structural_edits
running 4 tests
test nested_move_delete_to_empty_and_undo_each_predecessor ... ok
test rejected_targets_leave_prior_history_intact ... ok
test slots_expire_across_move_undo_and_divergent_delete_at_saved_depth ... ok
test every_root_gap_uses_pre_removal_neighbors_and_one_inverse ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

$ python3 -I hero/prepare.py <cached-herogpui-components-0.16.0.crate>
PASS
$ cargo fmt --all -- --check
PASS
$ cargo clippy --locked --offline -j4 --all-targets -- -D warnings
    Finished `dev` profile [unoptimized] target(s) in 42.00s
$ cargo build --offline --locked -j4
    Finished `dev` profile [unoptimized] target(s) in 46.58s
$ cargo test --locked --offline -j4 structural
running 6 tests
test model::tests::structural_gaps_and_stale_intents_preserve_identity ... ok
test model::tests::structural_nested_delete_selects_sibling_then_parent ... ok
test studio::commands::tests::structural_right_click_and_outside_click_are_non_mutating ... ok
test studio::commands::tests::structural_stale_menu_and_palette_cannot_retarget ... ok
test studio::commands::tests::structural_keyboard_menu_palette_and_focus ... ok
test studio::file_test::structural_save_reopen_and_divergent_undo ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 68 filtered out; finished in 4.29s

$ cargo test --offline --locked -j4
running 74 tests
test catalog::tests::log_rejects_drift_before_dispatch ... ok
test catalog::tests::studio_projections_match_catalog_contracts ... ok
test catalog::tests::log_search_matches_r3_id_titles_category_and_hint ... ok
test graph::parity::layout_timings ... ignored, manual paired layout timings, run with --release --ignored --nocapture
test graph::tests::both_layouts_expose_identical_semantic_slots ... ok
test catalog::tests::groups_and_languages_preserve_wait_bindings ... ok
test model::tests::branch_insertion_crosses_views_and_undoes_once ... ok
test model::tests::exhausted_revision_cannot_move_the_saved_point_or_pop_history ... ok
test model::tests::insertion_handles_ids_already_present_in_opened_documents ... ok
test catalog::tests::navigation_paths_preserve_taxonomy_ids_in_both_locales ... ok
test model::tests::failed_writes_keep_the_path_edits_and_disk_files ... ok
test model::tests::pending_property_cannot_follow_selection_or_a_new_revision ... ok
test model::tests::opened_workflow_round_trips_through_the_studio_session ... ok
test model::tests::rejected_publications_preserve_the_previous_point_and_external_guard ... ok
test model::tests::stale_drag_cannot_open_a_fresh_slot_after_undo ... ok
test model::tests::structural_gaps_and_stale_intents_preserve_identity ... ok
test model::tests::log_whitespace_survives_insertion_edit_save_and_reopen ... ok
test model::tests::structural_nested_delete_selects_sibling_then_parent ... ok
test model::tests::unsupported_workflows_have_no_editor_and_keep_original_bytes ... ok
test model::tests::saved_history_prefix_is_clean_until_undo_discards_it ... ok
test model::tests::uncertain_acknowledgement_marks_a_clean_draft_dirty_until_save ... ok
test studio::adaptive::tests::adaptive_drag_undock_and_backdrop ... ok
test graph::parity::cached_layout_matches_recursive_layout ... ok
test studio::adaptive::tests::adaptive_read_only_and_measured_chrome ... ok
test studio::camera::tests::camera_bounds_and_pointer_anchor ... ok
test studio::camera::tests::camera_dispatch_geometry_and_document_boundaries ... ok
test studio::camera::tests::camera_empty_sequence_fits_both_orientations ... ok
test studio::adaptive::tests::adaptive_focus_palette_restores_dock_and_respects_menu ... ok
test studio::commands::tests::command_read_only_and_busy_guards ... ok
test studio::commands::tests::structural_keyboard_menu_palette_and_focus ... ok
test studio::commands::tests::structural_right_click_and_outside_click_are_non_mutating ... ok
test studio::adaptive::tests::adaptive_overlay_precedence_and_focus_restoration ... ok
test studio::adaptive::tests::adaptive_pending_edit_survives_focus_and_band_changes ... ok
test studio::commands::tests::structural_stale_menu_and_palette_cannot_retarget ... ok
test studio::commands::tests::command_menus_and_narrow_keyboard_routes ... ok
test studio::file_test::cancel_open_keeps_dirty_document_and_history ... ok
test studio::file_test::dirty_close_allows_cancel_or_discard_without_stacking_prompts ... ok
test studio::file_test::save_as_cancel_occupied_and_success ... ok
test studio::library::tests::library_groups_are_contiguous_and_identities_survive_translation ... ok
test studio::preferences::placement::tests::restore_uses_visible_work_areas_and_bounded_dip ... ok
test studio::preferences::placement::tests::saved_dip_size_survives_scale_changes_until_work_area_is_smaller ... ok
test studio::preferences::tests::ambiguous_and_invalid_snapshots_do_not_enable_writes ... ok
test studio::file_test::undo_to_saved_point_closes_without_discard ... ok
test studio::file_test::structural_save_reopen_and_divergent_undo ... ok
test studio::preferences::tests::cancelled_close_and_busy_lock_leave_session_edits_intact ... ok
test studio::preferences::tests::close_only_placement_preserves_extensions ... ok
test studio::preferences::tests::deactivation_busy_and_drawers_never_publish ... ok
test studio::preferences::tests::corrupt_needs_explicit_recovery_and_preserves_original ... ok
test studio::preferences::tests::legacy_reads_without_migration_until_locale_only_apply ... ok
test studio::preferences::tests::locked_stale_and_interrupted_writers_preserve_destination ... ok
test studio::preferences::tests::no_reset_on_new_version_backup_collision_or_changed_baseline ... ok
test studio::preferences::tests::preview_cancel_and_commit ... ok
test studio::preferences::tests::read_only_workflow_allows_only_local_resize_and_stale_writer_stops ... ok
test studio::preferences::tests::both_orientations_preserve_document_and_history ... ok
test studio::preferences::tests::restart_preserves_intent_and_apply_only ... ok
test studio::preferences::tests::too_large_after_edit_or_race_during_staging_preserves_file ... ok
test studio::preferences::tests::unsupported_unreadable_and_corrupt_files_are_preserved ... ok
test style::tests::focus_is_paint_only_in_both_themes ... ok
test workbench::regressions::ht01_closing_a_docked_panel_is_persisted_once ... ok
test workbench::regressions::ht02_drag_is_cancelled_when_its_panel_undocks_during_resize ... ok
test workbench::regressions::ht03_drag_survives_resize_while_still_docked ... ok
test workbench::regressions::ht04_drawer_dropped_on_band_change_but_kept_in_focus ... ok
test workbench::regressions::ht05_geometry_is_total_for_any_window ... ok
test workbench::regressions::ht06_studio_min_window_640x430_meets_canvas_minimum ... ok
test workbench::regressions::ht07_r31_stress_samples ... ok
test workbench::regressions::ht08_rapid_resize_never_writes_prefs ... ok
test workbench::regressions::ht09_focus_hides_panels_and_escape_restores_without_write ... ok
test workbench::regressions::measured_chrome_drives_overflow_independently_of_band ... ok
test workbench::tests::escape_order_and_drag_cancel ... ok
test workbench::tests::preferences_survive_any_resize_sequence ... ok
test workbench::tests::shared_vectors_match_js_model ... ok
test studio::preferences::tests::splitter_has_nine_dip_hit_target_on_both_sides ... ok
test studio::preferences::tests::forced_inspector_during_ime_keeps_closed_preference ... ok
test studio::keyboard_test::keyboard_insertion_and_property_edits_share_cross_view_undo ... ok

test result: ok. 73 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 21.40s

```

The ignored test is a manual benchmark. Interactive Windows 11, native IME, Narrator and mixed DPI remain NOT TESTED.
