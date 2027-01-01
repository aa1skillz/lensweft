use super::*;

#[test]
fn every_catalog_action_and_current_version_has_a_preview_classification() {
    let mut all = SubflowFileCapabilities::default();
    for entry in catalog::ENTRIES {
        let action = match &entry.kind {
            Kind::Action(action) => action,
            Kind::Control(_) => continue,
        };
        // Later versions may change the capabilities or credential fields.
        for version in 1..=action.version.max(3) {
            if let Ok(profile) = catalog::resolve(entry.id, Some(version)) {
                let Kind::Action(profile) = &profile.kind else {
                    panic!("expected action")
                };
                all.include(profile)
                    .unwrap_or_else(|_| panic!("{}@{version}", entry.id));
            }
        }
    }
    assert_eq!(
        all,
        SubflowFileCapabilities {
            reads_files: true,
            writes_files: true,
            calls_web_servers: true,
            opens_browser: true,
            runs_python: true,
            runs_javascript: true,
            controls_excel_or_desktop: true,
        }
    );

    type Flag = fn(&SubflowFileCapabilities) -> bool;
    let cases: [(Flag, &str); 8] = [
        (|c| c.reads_files, "file.read_text"),
        (|c| c.writes_files, "file.delete"),
        (|c| c.calls_web_servers, "http.download"),
        (|c| c.opens_browser, "browser.launch"),
        (|c| c.runs_python, "script.python"),
        (|c| c.runs_javascript, "script.javascript"),
        (|c| c.controls_excel_or_desktop, "excel.open"),
        (|c| c.controls_excel_or_desktop, "desktop.click"),
    ];
    for (has, id) in cases {
        let Kind::Action(action) = &catalog::lookup(id).unwrap().kind else {
            panic!("expected action")
        };
        let mut capabilities = SubflowFileCapabilities::default();
        capabilities.include(action).unwrap();
        assert!(has(&capabilities), "{id}");
    }
}
