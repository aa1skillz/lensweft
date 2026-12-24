#[allow(dead_code, reason = "shared with the tests of the runtime")]
mod tables {
    include!("../../crates/lensweft-runtime/tests/support/tables.rs");
}

/// Open `wire` from a file, as a user does, and choose both files for the run.
fn open_and_choose<'a>(
    app: &'a mut TestAppContext,
    file: &std::path::Path,
    locale: Locale,
    dark: bool,
    bounds: (f32, f32),
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), locale, dark);
    resize(cx, bounds);
    keys(cx, "ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![file.to_owned()]));
    settle(cx);
    setup(cx);
    // The keyboard starts at the first file and moves on to the next, then Run.
    keys(cx, "enter");
    keys(cx, "enter");
    let launch = |w: &mut Window, c: &mut App| {
        studio
            .read(c)
            .in_memory
            .as_ref()
            .unwrap()
            .launch
            .is_focused(w)
    };
    assert!(cx.update(launch), "both files are ready");
    (studio, cx)
}

/// 50,000 orders of 20 columns: a unique order, one of 1,000 customers, one of
/// 7 states and numbers. The customers have a town, except every tenth.
fn write_orders(folder: &std::path::Path) -> [PathBuf; 2] {
    use std::fmt::Write as _;
    let mut orders = "order,customer,state".to_owned();
    for column in 3..20 {
        write!(orders, ",value {column}").unwrap();
    }
    for n in 0..50_000 {
        let (order, customer, state) = (n * 7919 % 50_000, n % 1000, n % 7);
        write!(
            orders,
            "\norder-{order:06},customer-{customer:03},state {state}"
        )
        .unwrap();
        for column in 3..20 {
            write!(orders, ",{:09}", n * column).unwrap();
        }
    }
    assert!(orders.len() > 9_000_000);
    let mut people = "name,town\n".to_owned();
    for n in (0..1000).filter(|n| n % 10 != 0) {
        writeln!(people, "customer-{n:03},town {n}").unwrap();
    }
    let paths = ["orders.csv", "people.csv"].map(|name| folder.join(name));
    std::fs::write(&paths[0], orders).unwrap();
    std::fs::write(&paths[1], people).unwrap();
    paths
}

/// Read, Filter, Sort, Group and Join, as saved with the names of the columns.
fn orders_flow(folder: &std::path::Path) -> PathBuf {
    let [orders, people] = &write_orders(folder);
    let named = |serial: u8, name: &str| format!("column_p_{serial:016x}:{name}");
    let (order, customer) = (named(1, "order"), named(2, "customer"));
    let body = json!([
        read_step("read", literal(orders), "raw"),
        tables::filter(
            "filter",
            "raw",
            &[(&named(3, "state"), "ne", "state 3")],
            "kept"
        ),
        tables::sort(
            "sort",
            "kept",
            &[(&customer, "desc"), (&order, "asc")],
            "sorted"
        ),
        tables::group("group", "sorted", &[&customer], "orders", "counted"),
        read_step("people", literal(people), "people"),
        step(
            "join",
            "data.join",
            json!({"left":tables::from("counted"),"right":tables::from("people"),
                "keys":tables::pairs("counted", "people", &[(&customer, &named(4, "name"))]),
                "mode":typed("Text", "inner"),"cardinality":typed("Text", "one_to_one")}),
            json!({"table":"joined","unmatched":"alone"}),
        ),
    ]);
    let variables = json!([
        table("raw", "local"),
        table("kept", "local"),
        table("sorted", "output"),
        table("counted", "local"),
        table("people", "local"),
        table("joined", "output"),
        table("alone", "local"),
    ]);
    let file = folder.join("orders.lwflow");
    std::fs::write(&file, flow(variables, body).to_string()).unwrap();
    file
}

#[gpui::test]
fn a_file_of_50_000_rows_runs_and_shows_its_result_in_pages(app: &mut TestAppContext) {
    let folder = folder();
    let file = orders_flow(folder.path());
    for (locale, dark, bounds) in [SIZES[0], SIZES[1]] {
        let (studio, cx) = open_and_choose(app, &file, locale, dark, bounds);
        keys(cx, "enter");
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);

        // Four pages hold the twenty columns of the first twenty rows.
        reach_table(&studio, cx);
        keys(cx, "enter");
        let rows = |from: usize, to: usize| {
            let total = locale.quantity(42_857);
            format!("{from}–{to} / {total}")
        };
        assert!(says(cx, &rows(1, 20)));
        assert!(says(cx, "customer-999") && !says(cx, "customer-000"));
        for _ in 0..3 {
            keys(cx, "right");
        }
        assert!(says(cx, &rows(1, 20)) && says(cx, "value 19"));
        keys(cx, "right");
        assert!(says(cx, &rows(21, 40)));
        assert!(cx.debug_bounds("run-table-row-21").is_some());
        assert!(cx.debug_bounds("run-table-row-20").is_none());
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            assert_eq!(panel.controls.reader_position(), Some((4, 2143 * 4)));
        });
        keys(cx, "escape");

        // The focus is back at the first table; the next stop is the second.
        keys(cx, "tab");
        keys(cx, "enter");
        assert!(says(cx, &format!("1–20 / {}", locale.quantity(900))));
        assert!(says(cx, "customer-999") && says(cx, "town 999"));
        assert!(!says(cx, "customer-990"), "this customer has no town");
    }
}

/// The run is on a real thread, inside the step, when Stop arrives.
#[gpui::test]
fn stop_ends_a_run_on_a_large_file_soon_and_keeps_nothing(app: &mut TestAppContext) {
    let folder = folder();
    let file = orders_flow(folder.path());
    // The first event of Read and of Sort.
    for (step, after, locale) in [("read", 0, Locale::En), ("sort", 4, Locale::Vi)] {
        let (studio, cx) = open_and_choose(app, &file, locale, false, (1440., 900.));
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
                after,
                reached,
                resume: worker_resume,
            });
        });
        keys(cx, "enter");
        worker_reached
            .recv_timeout(Duration::from_secs(30))
            .expect("the worker started the step");
        resume.send(()).expect("the worker still waits");
        std::thread::sleep(Duration::from_millis(5));
        let stopped = std::time::Instant::now();
        cx.simulate_keystrokes("shift-f5");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert!(
                s.in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .requested_stop
            );
        });
        let report = |s: &Studio, _: &App| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let report = active.report.as_ref()?;
            let last = report.events.last().unwrap().node.as_str().to_owned();
            Some((report.terminal, report.outputs.len(), last))
        };
        let ended = loop {
            if let Some(ended) = studio.read_with(cx, report) {
                break ended;
            }
            assert!(stopped.elapsed() < Duration::from_secs(5), "Stop in {step}");
            std::thread::sleep(Duration::from_millis(2));
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        };
        println!("{step}: ended {:?} after Stop", stopped.elapsed());
        assert_eq!(ended, (runtime_v1::Terminal::Stopped, 0, step.to_owned()));
        settle(cx);
        assert!(!says(cx, "customer-") && !says(cx, "order-0"));
    }
}

#[gpui::test]
fn a_file_over_a_limit_is_refused_with_both_numbers(app: &mut TestAppContext) {
    use lensweft_runtime::limits::{MAX_TABLE_CELLS, MAX_TABLE_FILE_BYTES};
    let folder = folder();
    let large = folder.path().join("large.csv");
    let file = std::fs::File::create(&large).unwrap();
    file.set_len(MAX_TABLE_FILE_BYTES as u64 + 1).unwrap();
    let wide = folder.path().join("wide.csv");
    let names: Vec<_> = (0..1000).map(|n| format!("Secret{n}")).collect();
    let row = format!("\n{}", ",".repeat(999));
    std::fs::write(&wide, names.join(",") + &row.repeat(2000)).unwrap();
    for (locale, dark, bounds) in SIZES {
        for (path, found, limit) in [
            (&large, MAX_TABLE_FILE_BYTES + 1, MAX_TABLE_FILE_BYTES),
            (&wide, 2_001_000, MAX_TABLE_CELLS),
        ] {
            let body = json!([read_step("read", literal(path), "raw")]);
            let wire = flow(json!([table("raw", "output")]), body);
            let (studio, cx) = mount(app, &wire, locale, dark);
            resize(cx, bounds);
            setup(cx);
            click(cx, "run-file-confirm-0");
            if path == &wide {
                click(cx, "runtime-v1-submit");
                assert!(matches!(
                    terminal(&studio, cx),
                    runtime_v1::Terminal::Failed(runtime_v1::Failure::File(
                        lensweft_runtime::ReadError::OverLimit(_)
                    ))
                ));
            }
            for number in [found, limit] {
                assert!(says(cx, &locale.quantity(number)), "{number}");
            }
            assert!(!says(cx, "Secret"));
        }
    }
}
