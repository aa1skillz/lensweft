//! Daily orders through the actual runner and the mounted Data panel.
use super::*;

#[test]
fn data_panel_after_filtering_orders() {
    use gpui::PlatformDispatcher as _;
    let platform = gpui_platform::current_platform(true);
    let mut head = gpui::HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(crate::style::Assets),
        gpui_platform::current_headless_renderer,
    );
    let mut app = TestAppContext::single();
    app.app = head.app.clone();
    app.background_executor = head.background_executor.clone();
    app.foreground_executor = head.foreground_executor.clone();
    app.dispatcher = head
        .background_executor
        .dispatcher()
        .as_test()
        .unwrap()
        .clone();
    let (studio, cx) = mount(&mut app, (1440., 900.));
    let window = cx.update(|w, _| w.window_handle());
    head.simulate_window_scale_factor_change(window, 1.);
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
        {"column":col("column_p_0000000000000003:Amount"),"compare":{"kind":"number","decimal":".","group":","},"op":"gt","values":[{"kind":"literal","value":"500"}]},
        {"column":col("column_p_0000000000000001:Customer"),"compare":{"kind":"text","ignore_case":false},"op":"ne","values":[{"kind":"literal","value":"Jo Park"}]}
    ]});
    let wire = json!({"schema_version":1,"workflow_id":"daily","name":"Daily orders","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"orders","name":"Orders","type":"DataTable","scope":"local"},
        {"id":"big","name":"Big orders","type":"DataTable","scope":"output"}],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":csv}}},"outputs":{"table":"orders"}},
        {"id":"keep","kind":"action","action":"data.filter","version":2,
        "inputs":{"table":{"kind":"variable","id":"orders"},"condition":{"kind":"literal","value":{"type":"JSON","value":condition}}},"outputs":{"table":"big"}}]});
    let file = directory.path().join("Daily orders.lwflow");
    std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.own_frame = true;
        s.locale = Locale::En;
        s.load_file(file, w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    click(cx, "canvas-across");
    keys(cx, "ctrl-f5");
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    if cx.debug_bounds("run-file-confirm-0").is_some() {
        click(cx, "run-file-confirm-0");
    }
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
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
    click(cx, "data-tab");
    let capture = |name: &str, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(30.), px(30.)), None, Default::default());
        for dark in [false, true] {
            studio.update(cx, |s, c| {
                s.apply_theme(dark, c);
                c.notify();
            });
            settle(cx);
            if let Some(dir) = std::env::var_os("LENSWEFT_DATA_GALLERY") {
                let suffix = if dark { "dark" } else { "light" };
                cx.update(|w, _| w.render_to_image())
                    .unwrap()
                    .save(std::path::PathBuf::from(dir).join(format!("{name}-{suffix}.png")))
                    .unwrap();
            }
        }
    };
    capture("panel", cx);
    look_at(cx, "data-item-orders");
    capture("chosen", cx);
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
}
