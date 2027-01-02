//! Daily orders through the actual runner and the mounted Data panel.
use super::*;

#[gpui::test]
fn data_panel_after_filtering_orders(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = mount(app, (1440., 900.));
    #[cfg(target_os = "linux")]
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
        cx.simulate_resize(size(px(1440.), px(900.)));
    }
    let directory = tempfile::tempdir().unwrap();
    let csv = directory.path().join("orders.csv");
    std::fs::write(
        &csv,
        "Order,Customer,Date,Amount\n\
        A-1001,Ava Lee,2027-01-15,420\nA-1002,Minh Tran,2027-01-15,1150\n\
        A-1003,Sara Hall,2027-01-15,75\nA-1004,Jo Park,2027-01-14,640\n\
        A-1005,Alex Bell,2027-01-14,315\nA-1006,Ana Ruiz,2027-01-14,980\n\
        A-1007,Otto Berg,2027-01-14,720\nA-1008,Kim Seo,2027-01-13,290\n\
        A-1009,Lina Vo,2027-01-13,610\nA-1010,Tom Hill,2027-01-13,480\n\
        A-1011,Sam Reed,2027-01-13,560\nA-1012,Rae Chen,2027-01-13,840\n",
    )
    .unwrap();
    let col = |name: &str| json!({"table_id":"orders","provider_id":"p","schema_id":"s","schema_revision":"r","column_id":name});
    let condition = json!({"match":"all","rows":"keep","rules":[
        {"column":col("column_p_0000000000000003:Amount"),"compare":{"kind":"number","decimal":".","group":","},"op":"gt","values":[{"kind":"variable","id":"minimum"}]},
        {"column":col("column_p_0000000000000001:Customer"),"compare":{"kind":"text","ignore_case":false},"op":"ne","values":[{"kind":"literal","value":"Jo Park"}]}
    ]});
    let mut variables = vec![
        json!({"id":"source","name":"Orders file","type":"FilePath","scope":"input"}),
        json!({"id":"minimum","name":"Minimum order","type":"Integer","scope":"input"}),
        json!({"id":"orders","name":"Orders","type":"DataTable","scope":"local"}),
        json!({"id":"big","name":"Big orders","type":"DataTable","scope":"output"}),
        json!({"id":"row","name":"Order row","type":"Text","scope":"local"}),
        json!({"id":"receipts","name":"Receipts","type":"List","scope":"output"}),
    ];
    let mut cells = Vec::new();
    for (at, name) in ["Order", "Customer", "Date", "Amount"]
        .into_iter()
        .enumerate()
    {
        let key = name.to_lowercase();
        variables.push(json!({"id":key,"name":name,"type":"Text","scope":"local"}));
        let mut column = col(&format!("column_p_{at:016}:{name}"));
        column["table_id"] = json!("big");
        cells.push(json!({"column":column,"item":key}));
    }
    // The runner has no append action. Split a real list of expected receipt
    // names separately from logging the order numbers in the loop.
    let wire = json!({"schema_version":1,"workflow_id":"daily","name":"Daily orders","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{},"orientation":"horizontal"},
        "variables":variables,
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"variable","id":"source"}},"outputs":{"table":"orders"}},
        {"id":"keep","kind":"action","action":"data.filter","version":2,
        "inputs":{"table":{"kind":"variable","id":"orders"},"condition":{"kind":"literal","value":{"type":"JSON","value":condition}}},"outputs":{"table":"big"}},
        {"id":"each","kind":"for_each","version":2,"items":"big","item":"row","cells":cells,
         "body":[{"kind":"action","action":"system.log","version":1,"id":"write",
            "inputs":{"message":{"kind":"variable","id":"order"}},"outputs":{}}]},
        {"id":"names","kind":"action","action":"text.split","version":1,
         "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"A-1002.pdf,A-1006.pdf,A-1007.pdf,A-1009.pdf,A-1011.pdf,A-1012.pdf"}},
         "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},"outputs":{"parts":"receipts"}}]});
    let file = directory.path().join("Daily orders.lwflow");
    std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.own_frame = true;
        s.locale = Locale::En;
        s.load_file(file, w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    let capture = |name: &str, cx: &mut VisualTestContext| capture_data(&studio, name, cx);
    click(cx, "data-tab");
    capture("before-run", cx);
    click(cx, "data-add-input");
    cx.simulate_input("Delivery date");
    settle(cx);
    click(cx, "data-port-type-select");
    settle_type_picker(cx);
    capture("kinds", cx);
    click(cx, "data-port-kind-6");
    settle_type_picker(cx);
    click(cx, "data-port-default-set");
    cx.simulate_input("2027-01-15");
    settle(cx);
    capture("add", cx);
    keys(cx, "escape");
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    // Headless rendering owns a separate platform from TestAppContext's
    // native dialog simulator. Use Studio's actual re-open path for this CSV.
    let file = lensweft_runtime::SelectedFile::hold_up_to(
        csv.to_str().unwrap().to_owned(),
        1024 * 1024,
        Arc::new(StopSignal::default().control()),
        lensweft_wait::Deadline::after(Duration::from_secs(3)).unwrap(),
    )
    .unwrap()
    .remember()
    .unwrap();
    let given = HashMap::from([(id("read"), dropped_run::GivenFile::Known(file))]);
    studio.update_in(cx, |s, w, c| {
        s.run_with(in_memory_run::Reach::All, None, Some(&given), w, c)
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    click(cx, "runtime-v1-input-minimum");
    cx.simulate_input("500");
    settle(cx);

    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    assert!(says(cx, "500"));
    click(cx, "runtime-v1-submit");
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(40));
        settle(cx);
    }
    studio.read_with(cx, |s, _| {
        assert_eq!(s.last_report().unwrap().terminal, Terminal::Succeeded)
    });
    studio.update_in(cx, |s, w, c| s.show_run_step(&id("keep"), w, c));
    settle(cx);
    if cx.debug_bounds("data-list").is_none() {
        click(cx, "data-tab");
    }
    assert!(cx.debug_bounds("data-item-orders").is_some());
    assert!(cx.debug_bounds("data-detail").is_none());
    assert!(cx.debug_bounds("data-item-customer").is_none());
    capture("panel", cx);
    click(cx, "data-find");
    cx.simulate_input("customer");
    settle(cx);
    assert!(cx.debug_bounds("data-item-big").is_some());
    assert!(cx.debug_bounds("data-item-orders").is_some());
    assert!(cx.debug_bounds("data-item-receipts").is_none());
    capture("search", cx);
    keys(cx, "ctrl-a backspace");
    look_at(cx, "data-item-orders");
    capture("chosen", cx);
    click(cx, "data-explore");
    assert!(cx.debug_bounds("data-overview").is_some());
    capture("page", cx);
    click(cx, "data-facts");
    capture("facts", cx);
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-overview").is_none());
    assert!(says(cx, "12 rows"));
    assert!(says(cx, "6 rows"));
    assert!(cx.debug_bounds("data-from-0").is_some());
    assert!(cx.debug_bounds("data-by-0").is_some());
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        0
    );

    keys(cx, "escape");
    studio.update_in(cx, |s, w, c| s.show_run_step(&id("write"), w, c));
    settle(cx);
    assert!(cx.debug_bounds("data-item-customer").is_some());
    capture("inside-loop", cx);
    look_at(cx, "data-item-orders");
    keys(cx, "f2");
    cx.simulate_input("Current orders");
    settle(cx);
    keys(cx, "enter");
    assert!(studio.read_with(cx, |s, _| s.last_run_is_old()));
    capture("changed", cx);
    look_at(cx, "data-item-source");
    keys(cx, "f2");
    cx.simulate_input("Current orders");
    settle(cx);
    keys(cx, "enter");
    assert!(cx.debug_bounds("data-name-wrong").is_some());
    capture("duplicate", cx);
    keys(cx, "escape");
    look_at(cx, "data-item-customer");
    keys(cx, "f2");
    cx.simulate_input("Mật khẩu");
    settle(cx);
    keys(cx, "enter");
    studio.read_with(cx, |s, _| {
        let row = &s.data.0.as_ref().unwrap().structure.loops[&id("row")];
        assert!(row.masked.contains(&id("customer")));
        assert!(!row.samples.contains_key(&id("customer")));
    });
}

#[cfg(not(target_os = "linux"))]
pub(super) fn capture_data(_: &Entity<Studio>, _: &str, _: &mut VisualTestContext) {}
#[cfg(target_os = "linux")]
pub(super) fn capture_data(studio: &Entity<Studio>, name: &str, cx: &mut VisualTestContext) {
    let Some(dir) = std::env::var_os("LENSWEFT_DATA_GALLERY") else {
        return;
    };
    let states = std::env::var("LENSWEFT_DATA_STATES").ok();
    if let Some(states) = &states
        && !states
            .split(',')
            .any(|s| s.split('-').next() == Some(name) || s == name)
    {
        return;
    }
    let previous = studio.read_with(cx, |s, _| (s.locale, s.theme().ink));
    for (locale, lang) in [(Locale::En, "en"), (Locale::Vi, "vi")] {
        if let Some(states) = &states
            && !states
                .split(',')
                .any(|s| s == name || s == format!("{name}-{lang}"))
        {
            continue;
        }
        if matches!(name, "page" | "facts" | "wide" | "record") {
            studio.update_in(cx, |s, w, c| {
                s.close_variables(w, c);
                s.locale = locale;
                s.open_data_overview(w, c);
            });
            settle(cx);
            if name == "facts" {
                click(cx, "data-facts");
            }
        }
        for dark in [false, true] {
            for (width, height) in [(1366, 720), (1920, 1080)] {
                cx.simulate_resize(size(px(width as f32), px(height as f32)));
                studio.update(cx, |s, c| {
                    s.locale = locale;
                    s.apply_theme(dark, c);
                    c.notify();
                });
                settle(cx);
                if name == "drag" {
                    start_note_drag(cx);
                }
                let suffix = if dark { "dark" } else { "light" };
                cx.update(|w, _| w.render_to_image())
                    .unwrap()
                    .save(
                        std::path::PathBuf::from(&dir)
                            .join(format!("{name}-{lang}-{suffix}-{width}.png")),
                    )
                    .unwrap();
                if name == "drag" {
                    cx.simulate_mouse_up(
                        point(px(450.), px(240.)),
                        MouseButton::Left,
                        Default::default(),
                    );
                    settle(cx);
                }
            }
        }
    }
    cx.simulate_resize(size(px(1440.), px(900.)));
    studio.update(cx, |s, c| {
        s.locale = previous.0;
        s.apply_theme(previous.1 == Theme::DARK.ink, c);
        c.notify();
    });
    settle(cx);
}

#[gpui::test]
fn data_page_overview_keyboard_and_wide_table(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = mount(app, (1440., 900.));
    #[cfg(target_os = "linux")]
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
    }
    let header = (1..=40)
        .map(|i| format!("Column {i}"))
        .collect::<Vec<_>>()
        .join(",");
    run(
        &studio,
        cx,
        vec![(
            "orders",
            table(&format!("{header}\n{}\n", vec!["007"; 40].join(","))),
        )],
    );
    click(cx, "data-tab");
    look_at(cx, "data-item-orders");
    click(cx, "data-explore");
    assert!(cx.debug_bounds("data-facts").is_some());
    assert!(says(cx, "1 row · 40 columns"));
    capture_data(&studio, "wide", cx);
    keys(cx, "tab enter");
    assert!(says(cx, "Distinct") || says(cx, "Khác nhau"));
    keys(cx, "shift-tab up up");
    assert!(cx.debug_bounds("data-facts").is_none());
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-overview").is_none());
}

#[gpui::test]
fn file_check_and_record_in_data(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = mount(app, (1440., 900.));
    #[cfg(target_os = "linux")]
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
    }
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("orders.csv");
    std::fs::write(&csv, "Order,Customer\nA-1001,Ava Lee\n").unwrap();
    let wire = json!({"schema_version":1,"workflow_id":"files","name":"Check daily files","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"found","name":"Has receipts file","type":"Boolean","scope":"output"},
            {"id":"facts","name":"Orders file details","type":"Record","scope":"output"}],
        "body":[
            {"kind":"action","id":"check","action":"file.exists","version":1,
             "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":dir.path().join("receipts.csv")}}},"outputs":{"exists":"found"}},
            {"kind":"action","id":"info","action":"file.info","version":1,
             "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":csv}}},"outputs":{"info":"facts"}}]});
    let file = dir.path().join("Check daily files.lwflow");
    std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_file(file, w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    keys(cx, "ctrl-f5");
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    click(cx, "run-file-confirm-0");
    click(cx, "run-file-confirm-1");
    click(cx, "runtime-v1-submit");
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(40));
        settle(cx);
    }
    studio.read_with(cx, |s, _| {
        let report = s.last_report().unwrap();
        assert!(matches!(report.outputs[0].1, Value::Boolean(false)));
        assert!(matches!(report.outputs[1].1, Value::Record(_)));
    });
    if cx.debug_bounds("data-list").is_none() {
        click(cx, "data-tab");
    }
    look_at(cx, "data-item-found");
    capture_data(&studio, "missing", cx);
    look_at(cx, "data-item-facts");
    click(cx, "data-explore");
    assert!(says(cx, "size_bytes"));
    capture_data(&studio, "record", cx);
}
