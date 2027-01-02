// Independent review of Compare tables: what a person does in the window, from
// an empty canvas to a second pair of files. Every table is synthetic and the
// expected answer is worked out here, without the product's own comparison.
use super::*;
use runtime_v1::Terminal;
use std::{collections::HashMap, path::Path};
use table_form::{Open, PairPart};

fn quoted(cell: &str) -> String {
    if cell.is_empty() || cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

fn csv<R: AsRef<[S]>, S: AsRef<str>>(rows: &[R], end: &str) -> String {
    rows.iter()
        .map(|row| {
            let cells = row.as_ref().iter().map(|cell| quoted(cell.as_ref()));
            cells.collect::<Vec<_>>().join(",") + end
        })
        .collect()
}

/// The tables have the same columns in the same order. The first `keys`
/// columns say which rows belong together, and all of the others are compared.
fn answer(
    names: [&str; 2],
    tables: [&[Vec<String>]; 2],
    keys: usize,
) -> (Vec<Vec<String>>, [usize; 4]) {
    let [left, right] = tables;
    let head = &left[0];
    let mut rows = vec![head[..keys].to_vec()];
    for name in &head[keys..] {
        rows[0].extend(names.map(|table| format!("{name} ({table})")));
    }
    rows[0].push("Difference".into());
    let other: HashMap<_, _> = right[1..].iter().map(|row| (&row[..keys], row)).collect();
    let known: std::collections::HashSet<_> = left[1..].iter().map(|row| &row[..keys]).collect();
    let mut counts = [0; 4];
    let mut line = |key: &[String], sides: [Option<&Vec<String>>; 2], status: String| {
        let mut row = key.to_vec();
        for at in keys..head.len() {
            row.extend(sides.map(|side| side.map_or(String::new(), |side| side[at].clone())));
        }
        row.push(status);
        rows.push(row);
    };
    for row in &left[1..] {
        let Some(found) = other.get(&row[..keys]) else {
            counts[2] += 1;
            line(
                &row[..keys],
                [Some(row), None],
                format!("Only in {}", names[0]),
            );
            continue;
        };
        let differs: Vec<_> = (keys..head.len())
            .filter(|&at| row[at] != found[at])
            .map(|at| head[at].as_str())
            .collect();
        if differs.is_empty() {
            counts[0] += 1;
        } else {
            counts[1] += 1;
            line(&row[..keys], [Some(row), Some(found)], differs.join(", "));
        }
    }
    for row in right[1..]
        .iter()
        .filter(|row| !known.contains(&row[..keys]))
    {
        counts[3] += 1;
        line(
            &row[..keys],
            [None, Some(row)],
            format!("Only in {}", names[1]),
        );
    }
    (rows, counts)
}

/// A small fixed generator, so that a failure can be repeated.
struct Seed(u64);

impl Seed {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}

/// Two statements of one month: some rows agree, some differ and some are in
/// one of them only.
fn month(seed: u64, first: u64, rows: u64) -> [Vec<Vec<String>>; 2] {
    const PEOPLE: [&str; 4] = [
        "Công ty Ánh Dương",
        "Cửa hàng số 2, Bến Thành",
        "Quán \"Gió Lùa\"",
        "Đại lý Hoà Bình",
    ];
    let mut seed = Seed(seed);
    let head = ["Mã hoá đơn", "Khách hàng", "Số tiền", "Ghi chú"].map(str::to_owned);
    let mut tables = [vec![head.to_vec()], vec![head.to_vec()]];
    for number in first..first + rows {
        let row = vec![
            format!("{number:06}"),
            PEOPLE[seed.below(4) as usize].to_owned(),
            seed.below(90_000_000).to_string(),
            ["", "đã trả", "chờ"][seed.below(3) as usize].to_owned(),
        ];
        match seed.below(8) {
            0 => tables[0].push(row),
            1 => tables[1].push(row),
            kind => {
                let mut other = row.clone();
                if kind < 5 {
                    other[2].push('0');
                }
                if kind == 4 {
                    other[3] = "trả một phần".into();
                }
                tables[0].push(row);
                // The second table has another order.
                let at = 1 + seed.below(tables[1].len() as u64) as usize;
                tables[1].insert(at, other);
            }
        }
    }
    tables
}

fn blank(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    (studio, cx)
}

fn wait_until(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..400 {
        if done(cx) {
            return;
        }
        comparison_pause(cx);
    }
    panic!("{what}: {:#?}", heard(cx));
}

/// Every name in the window, as a screen reader gets it.
fn heard(cx: &mut VisualTestContext) -> Vec<String> {
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: Wire = serde_json::from_str(&tree).unwrap();
    let nodes = tree["nodes"].as_object().unwrap().values();
    let mut names: Vec<_> = nodes
        .filter_map(|node| node["aria"]["label"].as_str())
        .map(str::to_owned)
        .collect();
    names.dedup();
    names
}

fn hears(cx: &mut VisualTestContext, words: &str) -> bool {
    heard(cx).iter().any(|name| name.contains(words))
}

/// No form is left open. The panel then shows the chosen step.
fn form_done(cx: &mut VisualTestContext) -> bool {
    cx.update(|w, c| {
        let studio = w.root::<Studio>().flatten().expect("the window of Studio");
        studio.read(c).no_open_form()
    })
}

/// Add Read CSV after the last step and give it this file. False when the form
/// does not take the file; it is then still open.
fn read_file(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) -> bool {
    keys(cx, "a");
    cx.simulate_input("Read CSV");
    keys(cx, "enter");
    click(cx, "read-browse");
    select_comparison_file(cx, path);
    for _ in 0..40 {
        if cx.debug_bounds("table-form-total").is_some() {
            break;
        }
        comparison_pause(cx);
    }
    click(cx, "table-form-apply");
    for _ in 0..200 {
        if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
            break;
        }
        comparison_pause(cx);
    }
    form_done(cx)
}

fn start_compare(cx: &mut VisualTestContext) {
    keys(cx, "a");
    cx.simulate_input("Compare tables");
    settle(cx);
    click(cx, "picker-compare-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

fn write(dir: &Path, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// Read both texts from `one.csv` and `two.csv` and open Compare tables.
fn compare_texts(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    dir: &Path,
    texts: [&str; 2],
) {
    for (name, text) in ["one.csv", "two.csv"].into_iter().zip(texts) {
        let path = write(dir, name, text);
        assert!(read_file(studio, cx, &path), "{:#?}", heard(cx));
    }
    start_compare(cx);
}

fn counted(cx: &mut VisualTestContext, [same, different, one, two]: [usize; 4], names: [&str; 2]) {
    let words = format!(
        "{} same · {} different · {} only in {} · {} only in {}",
        grouped(same),
        grouped(different),
        grouped(one),
        names[0],
        grouped(two),
        names[1]
    );
    wait_for_comparison(cx, &words);
}

fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn run_with(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    files: Option<[&Path; 2]>,
) -> Terminal {
    cx.executor().advance_clock(Duration::from_secs(2));
    keys(cx, "ctrl-f5");
    for (at, [confirm, browse]) in [
        ["run-file-confirm-0", "run-file-browse-0"],
        ["run-file-confirm-1", "run-file-browse-1"],
    ]
    .into_iter()
    .enumerate()
    {
        match files {
            Some(files) => {
                click(cx, browse);
                select_comparison_file(cx, files[at]);
            }
            // A file chosen in its form is ready without a second question.
            None if cx.debug_bounds(confirm).is_some() => click(cx, confirm),
            None => {}
        }
        comparison_pause(cx);
    }
    wait_for_ready_files(studio, cx, 2);
    click(cx, "runtime-v1-submit");
    wait_until(cx, "the run ends", |cx| {
        studio.read_with(cx, |s, _| s.in_memory.is_none())
    });
    terminal(studio, cx)
}

fn exported(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) -> String {
    crate::studio::results::tests::choose_entry(cx, "run-export-save");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.to_owned()));
    wait_until(cx, "the file is written", |cx| {
        path.exists() && studio.read_with(cx, |s, _| s.result_export.active.is_none())
    });
    std::fs::read_to_string(path).unwrap()
}

fn save_as(cx: &mut VisualTestContext, path: &Path) {
    keys(cx, "ctrl-s");
    if cx.did_prompt_for_new_path() {
        let path = path.to_owned();
        cx.simulate_new_path_selection(|_| Some(path));
    }
    wait_until(cx, "the workflow is saved", |_| path.exists());
    settle(cx);
}

fn open_saved(cx: &mut VisualTestContext, path: &Path) {
    keys(cx, "ctrl-o");
    select_comparison_file(cx, path);
    comparison_pause(cx);
}

fn select_step(cx: &mut VisualTestContext, number: &str) {
    keys(cx, "ctrl-f");
    cx.simulate_input(number);
    keys(cx, "enter");
}

/// The label of the control that has the keyboard.
fn focused(cx: &mut VisualTestContext) -> String {
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: Wire = serde_json::from_str(&tree).unwrap();
    let node = tree["gpui_focus"].as_str().map(|at| &tree["nodes"][at]);
    node.and_then(|node| node["aria"]["label"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Go to a control with Tab alone, as a person without a mouse does.
fn tab_to(cx: &mut VisualTestContext, label: &str) {
    walk_to(cx, "tab", label);
}

fn walk_to(cx: &mut VisualTestContext, step: &str, label: &str) {
    let mut way = Vec::new();
    for _ in 0..60 {
        let now = focused(cx);
        way.push(now.clone());
        if now == label {
            return;
        }
        keys(cx, step);
    }
    panic!("{step} does not reach {label}: {way:?}");
}

/// Press the control that has the keyboard: down, then up.
fn press(cx: &mut VisualTestContext, key: &'static str) {
    keys(cx, key);
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn as_text(rows: &[Vec<String>]) -> String {
    format!("\u{feff}{}", csv(rows, "\r\n"))
}

/// An empty canvas, two files, the comparison, Check, Run, the exported file,
/// Save and close. Then the saved workflow, two other files and Run.
#[gpui::test]
fn review_two_months_from_an_empty_canvas(app: &mut TestAppContext) {
    let dir = folder();
    let dir = dir.path();
    let names = ["Bank december", "Book december"];
    let first = month(0x51ed, 100, 160);
    let second = month(0x9e37, 900, 140);
    let write = |name: &str, rows: &[Vec<String>]| write(dir, name, csv(rows, "\n"));
    let december = [
        write("bank-december.csv", &first[0]),
        write("book-december.csv", &first[1]),
    ];
    let january = [
        write("bank-january.csv", &second[0]),
        write("book-january.csv", &second[1]),
    ];
    let saved = dir.join("statements.lwflow");

    let (studio, cx) = blank(app);
    for file in &december {
        assert!(read_file(&studio, cx, file));
    }
    start_compare(cx);
    let (rows, counts) = answer(names, [&first[0], &first[1]], 1);
    counted(cx, counts, names);
    click(cx, "table-form-apply");
    assert!(form_done(cx));
    let made = bytes(&studio, cx);
    keys(cx, "f5");
    assert!(hears(cx, "Nothing to fix"), "{:#?}", heard(cx));
    keys(cx, "escape");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert_eq!(
        exported(&studio, cx, &dir.join("december.csv")),
        as_text(&rows)
    );
    assert_eq!(
        bytes(&studio, cx),
        made,
        "a run changes nothing in the workflow"
    );
    save_as(cx, &saved);
    assert_eq!(std::fs::read(&saved).unwrap(), made);
    assert!(cx.simulate_close());

    let (studio, cx) = blank(app);
    open_saved(cx, &saved);
    assert_eq!(bytes(&studio, cx), made);
    let (rows, _) = answer(names, [&second[0], &second[1]], 1);
    let files = january.each_ref().map(PathBuf::as_path);
    assert_eq!(run_with(&studio, cx, Some(files)), Terminal::Succeeded);
    assert_eq!(
        exported(&studio, cx, &dir.join("january.csv")),
        as_text(&rows)
    );
    assert_eq!(std::fs::read(&saved).unwrap(), made);
}

/// The same way with no mouse at all.
#[gpui::test]
fn review_with_the_keyboard_alone(app: &mut TestAppContext) {
    let dir = folder();
    let dir = dir.path();
    let tables = month(0x77, 1, 24);
    let (studio, cx) = blank(app);
    for (name, rows) in ["one.csv", "two.csv"].into_iter().zip(&tables) {
        let path = write(dir, name, csv(rows, "\n"));
        keys(cx, "a");
        cx.simulate_input("Read CSV");
        press(cx, "enter");
        tab_to(cx, "Choose file");
        press(cx, "enter");
        select_comparison_file(cx, &path);
        wait_until(cx, "the rows of the file", |cx| {
            cx.debug_bounds("table-form-total").is_some()
        });
        tab_to(cx, "Add");
        press(cx, "enter");
        wait_until(cx, "the file is read", |cx| {
            !studio.read_with(cx, |s, _| s.reads_file_columns())
        });
    }
    keys(cx, "a");
    cx.simulate_input("Compare tables");
    settle(cx);
    press(cx, "enter");
    let (_, counts) = answer(["One", "Two"], [&tables[0], &tables[1]], 1);
    counted(cx, counts, ["One", "Two"]);
    tab_to(cx, "All rows");
    press(cx, "space");
    tab_to(cx, "Only differences");
    press(cx, "space");
    tab_to(cx, "Add");
    press(cx, "enter");
    assert!(form_done(cx));
    keys(cx, "f5");
    assert!(hears(cx, "Nothing to fix"));
    keys(cx, "escape");
    cx.executor().advance_clock(Duration::from_secs(2));
    keys(cx, "ctrl-f5");
    questions::read_first(cx);
    for _ in 0..2 {
        press(cx, "enter");
        for _ in 0..4 {
            comparison_pause(cx);
        }
    }
    press(cx, "enter");
    wait_until(cx, "the run ends", |cx| {
        studio.read_with(cx, |s, _| s.in_memory.is_none())
    });
    assert_eq!(terminal(&studio, cx), Terminal::Succeeded);
    // The rows have the keyboard, and the button is above them.
    walk_to(cx, "shift-tab", "Save or copy");
    // The menu begins with Excel and Copy. CSV begins its second part.
    press(cx, "enter");
    press(cx, "down down");
    let out = dir.join("out.csv");
    press(cx, "enter");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(out.clone()));
    wait_until(cx, "the file is written", |_| out.exists());
    let (rows, _) = answer(["One", "Two"], [&tables[0], &tables[1]], 1);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), as_text(&rows));
}

/// `x,y` with `z` is not `x` with `y,z`, in the preview, the run and the
/// message about a repeated key.
#[gpui::test]
fn review_commas_inside_a_key_of_two_columns(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let one = "shop,month,amount\n\"x,y\",z,1\nx,\"y,z\",2\n\"a,b\",c,3\n";
    let two = "shop,month,amount\nx,\"y,z\",2\n\"x,y\",z,7\na,\"b,c\",3\n";
    compare_texts(&studio, cx, dir.path(), [one, two]);
    presses::press(cx, "compare-add-key");
    let pair = cx.debug_bounds("pair-3").expect("the new pair");
    assert!(pair.size.width > px(0.));
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(3, PairPart::Column(side)), 1);
    }
    // The month is a key now, so it is not compared as well.
    presses::press(cx, "pair-1-remove");
    counted(cx, [1, 1, 1, 1], ["One", "Two"]);
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert_eq!(
        exported(&studio, cx, &dir.path().join("out.csv")),
        "\u{feff}shop,month,amount (One),amount (Two),Difference\r\n\
         \"x,y\",z,1,7,amount\r\n\
         \"a,b\",c,3,\"\",Only in One\r\n\
         a,\"b,c\",\"\",3,Only in Two\r\n"
    );
    let twice = write(dir.path(), "twice.csv", format!("{one}\"x,y\",z,9\n"));
    let other = dir.path().join("two.csv");
    assert_eq!(
        run_with(&studio, cx, Some([&twice, &other])),
        Terminal::Failed(runtime_v1::Failure::DuplicateKey)
    );
    assert!(
        hears(cx, "One has the same shop + month in more than one row"),
        "{:#?}",
        heard(cx)
    );
    crate::studio::results::tests::saves_no_table(cx);
}

/// A cell that one side cannot read as a number is a difference. Two cells that
/// neither side can read are the same only when their text is.
#[gpui::test]
fn review_cells_that_are_no_numbers_or_dates(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let one = "id,amount,paid\n1,100,2026-12-01\n2,n/a,2026-12-02\n3,abc,none\n4,5,2026-12-04\n5,x,2026-13-40\n6,,\n7,,2026-12-07\n";
    let two = "id,amount,paid\n1,100.0,2026-12-01\n2,7,2026-12-02\n3,abc,none\n4,5.00,soon\n5,y,2026-13-40\n6,,\n7,0,2026-12-07\n";
    compare_texts(&studio, cx, dir.path(), [one, two]);
    presses::press(cx, "pair-1-options");
    // As number, 1234.5. The other side follows.
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 2);
    presses::press(cx, "pair-2-options");
    presses::choose(&studio, cx, Open::Pair(2, PairPart::Reading(0)), 6);
    counted(cx, [3, 4, 0, 0], ["One", "Two"]);
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert_eq!(
        exported(&studio, cx, &dir.path().join("out.csv")),
        "\u{feff}id,amount (One),amount (Two),paid (One),paid (Two),Difference\r\n\
         2,n/a,7,2026-12-02,2026-12-02,amount\r\n\
         4,5,5.00,2026-12-04,soon,paid\r\n\
         5,x,y,2026-13-40,2026-13-40,amount\r\n\
         7,\"\",0,2026-12-07,2026-12-07,amount\r\n"
    );
}

#[gpui::test]
fn review_ten_thousand_rows(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let tables = month(0xabcdef, 1, 11_600);
    assert!(tables.iter().all(|table| table.len() > 10_000));
    let texts = tables.each_ref().map(|table| csv(table, "\n"));
    compare_texts(
        &studio,
        cx,
        dir.path(),
        texts.each_ref().map(String::as_str),
    );
    let (rows, _) = answer(["One", "Two"], [&tables[0], &tables[1]], 1);
    let sample = tables.each_ref().map(|table| {
        &table[..=lensweft_runtime::runtime_v1::StepPreview::SAMPLE_ROWS]
    });
    let (_, counts) = answer(["One", "Two"], sample, 1);
    counted(cx, counts, ["One", "Two"]);
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    let out = exported(&studio, cx, &dir.path().join("out.csv"));
    assert!(
        out == as_text(&rows),
        "the exported file is not the expected answer"
    );
}

/// Forty shared columns: those that are left out are named, Apply waits, and
/// the saved step still says so when it is opened again.
#[gpui::test]
fn review_forty_shared_columns(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let mut head = vec!["Mã đơn".to_owned()];
    head.extend((1..40).map(|at| format!("Cột số {at}")));
    let row = |last: &str| {
        let mut row = vec!["1".to_owned(); 39];
        row.insert(0, "00A".into());
        row[39] = last.into();
        row
    };
    let texts = ["8", "9"].map(|last| csv(&[head.clone(), row(last)], "\n"));
    compare_texts(
        &studio,
        cx,
        dir.path(),
        texts.each_ref().map(String::as_str),
    );
    counted(cx, [1, 0, 0, 0], ["One", "Two"]);
    let left_out = (17..40).map(|at| format!("Cột số {at}")).collect::<Vec<_>>().join(", ");
    assert!(hears(cx, &format!("Left out of the first table (23) · {left_out}")));
    assert!(hears(cx, &format!("Left out of the second table (23) · {left_out}")));
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before, "Apply waits");
    // Take the last column in place of the first, which is the one that differs.
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(1, PairPart::Column(side)), 39);
    }
    counted(cx, [0, 1, 0, 0], ["One", "Two"]);
    click(cx, "table-form-apply");
    assert_eq!(
        bytes(&studio, cx),
        before,
        "a changed column is not an agreement"
    );
    click(cx, "compare-accept-columns");
    click(cx, "table-form-apply");
    assert!(form_done(cx));
    click(cx, "saved-table-edit");
    assert!(cx.debug_bounds("compare-too-many").is_none());
    wait_until(cx, "reopened comparison shows omitted columns", |cx| {
        hears(cx, "Left out of the first table (23) · Cột số 1, Cột số 17")
    });
    keys(cx, "escape");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    let out = exported(&studio, cx, &dir.path().join("out.csv"));
    assert!(out.contains("Cột số 39 (One),Cột số 39 (Two)"), "{out}");
    assert!(out.ends_with(",Cột số 39\r\n"), "{out}");
}

/// Cancel leaves no trace, and each Apply is one Undo.
#[gpui::test]
fn review_cancel_undo_and_redo(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let empty = bytes(&studio, cx);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    let read = bytes(&studio, cx);
    click(cx, "compare-all");
    click(cx, "cancel-insert");
    assert!(form_done(cx));
    assert_eq!(bytes(&studio, cx), read);

    start_compare(cx);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let made = bytes(&studio, cx);
    click(cx, "saved-table-edit");
    click(cx, "compare-all");
    presses::press(cx, "pair-1-remove");
    click(cx, "table-form-apply");
    let changed = bytes(&studio, cx);
    assert_ne!(changed, made);
    let revision = |bytes: &[u8]| {
        let mut wire: Wire = serde_json::from_slice(bytes).unwrap();
        wire.as_object_mut().unwrap().remove("revision");
        wire
    };
    for expected in [&made, &read] {
        keys(cx, "ctrl-z");
        assert_eq!(revision(&bytes(&studio, cx)), revision(expected));
    }
    for expected in [&made, &changed] {
        keys(cx, "ctrl-shift-z");
        assert_eq!(revision(&bytes(&studio, cx)), revision(expected));
    }
    for _ in 0..4 {
        keys(cx, "ctrl-z");
    }
    assert_eq!(revision(&bytes(&studio, cx)), revision(&empty));
}

/// The bank renames a column after the workflow was saved. The run names the
/// column, the form points at the pair, and a new choice repairs the step.
#[gpui::test]
fn review_a_column_renamed_after_saving(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let saved = dir.path().join("check.lwflow");
    save_as(cx, &saved);
    let renamed = COMPARE_INVOICES[0].replace("amount_minor", "amount");
    let renamed = write(dir.path(), "renamed.csv", renamed);
    let other = dir.path().join("two.csv");
    assert_eq!(
        run_with(&studio, cx, Some([&renamed, &other])),
        Terminal::Failed(runtime_v1::Failure::MissingColumn)
    );
    assert!(hears(cx, "amount_minor"));
    crate::studio::results::tests::saves_no_table(cx);

    select_step(cx, "#1");
    // The results have the right side after a run.
    give_read_file(cx, &renamed, "30000");
    click(cx, "table-form-apply");
    wait_until(cx, "the file is read", |cx| {
        !studio.read_with(cx, |s, _| s.reads_file_columns())
    });
    select_step(cx, "#3");
    click(cx, "saved-table-edit");
    wait_for_comparison(cx, "Choose a column that is still in the table");
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before);
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Column(0)), 1);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
}

/// A file with only a header is a table with no rows. An empty file is none.
#[gpui::test]
fn review_files_without_rows(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), ["id,v\n", "id,v\n1,2\n"]);
    counted(cx, [0, 0, 0, 1], ["One", "Two"]);
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert_eq!(
        exported(&studio, cx, &dir.path().join("out.csv")),
        "\u{feff}id,v (One),v (Two),Difference\r\n1,\"\",2,Only in Two\r\n"
    );
    let empty = write(dir.path(), "empty.csv", "");
    let other = dir.path().join("two.csv");
    let ended = run_with(&studio, cx, Some([&empty, &other]));
    assert!(matches!(ended, Terminal::Failed(_)), "{ended:?}");
    crate::studio::results::tests::saves_no_table(cx);
}

/// What the closed lists of the window say.
fn chosen(cx: &mut VisualTestContext) -> Vec<String> {
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: Wire = serde_json::from_str(&tree).unwrap();
    let nodes = tree["nodes"].as_object().unwrap().values();
    nodes
        .filter_map(|node| node["aria"]["value"].as_str())
        .map(str::to_owned)
        .collect()
}

/// What the form says about cells that it could not read.
fn told(cx: &mut VisualTestContext) -> Vec<String> {
    let mut words = heard(cx);
    words.retain(|one| one.contains("cannot be read") || one.starts_with("Such a cell"));
    words.sort();
    words.dedup();
    words
}

/// How many compared amounts could not be read, where, and one of them. The
/// answer is the same as without the note.
#[gpui::test]
fn finding_unreadable_amounts_are_not_told(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let texts = ["id,amount\n1,\"1,000\"\n2,5\n", "id,amount\n1,1000\n2,5\n"];
    compare_texts(&studio, cx, dir.path(), texts);
    presses::press(cx, "pair-1-options");
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 2);
    counted(cx, [1, 1, 0, 0], ["One", "Two"]);
    let how = "Such a cell never equals a number or date. Change how the column is read, or correct the file.";
    assert_eq!(
        told(cx),
        [
            "1 cell of amount in One cannot be read as number, 1234.5. Example: “1,000”.",
            how
        ]
    );
    assert!(hears(cx, "cannot be read as number, 1234.5"));
    // The right way to read the first table leaves nothing to tell.
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 3);
    counted(cx, [2, 0, 0, 0], ["One", "Two"]);
    assert!(told(cx).is_empty());
}

/// Many unread columns do not push the rows out of view.
#[gpui::test]
fn many_unread_columns_are_summed_up(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let texts = [
        "id,a,b,c\n1,x,\"x\ny\",x\n2,y,1,1\n",
        "id,a,b,c\n1,z,z,z\n2,2,1,1\n",
    ];
    compare_texts(&studio, cx, dir.path(), texts);
    for pair in 1..=3 {
        presses::press(cx, format!("pair-{pair}-options").leak());
        presses::choose(&studio, cx, Open::Pair(pair, PairPart::Reading(0)), 2);
    }
    counted(cx, [0, 2, 0, 0], ["One", "Two"]);
    assert_eq!(
        told(cx),
        [
            "1 cell of a in Two cannot be read as number, 1234.5. Example: “z”.",
            "1 cell of b in One cannot be read as number, 1234.5. Example: “x y”.",
            "2 cells of a in One cannot be read as number, 1234.5. Example: “x”.",
            "3 more columns have cells that cannot be read.",
            "Such a cell never equals a number or date. Change how the column is read, or correct the file.",
        ]
    );
}

/// The end of "as number, 1.234,5" says which number it is. The two fields
/// share the width of the form, and a value that needs more takes a new line.
#[gpui::test]
fn the_chosen_format_is_not_cut(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    presses::press(cx, "pair-1-options");
    let bounds = |cx: &mut VisualTestContext, name: &'static str| cx.debug_bounds(name).unwrap();
    let line = bounds(cx, "pair-1-left-reading").size.height;
    let ways = [
        "as number, 1234.5",
        "as number, 1,234.5",
        "as number, 1234,5",
        "as number, 1.234,5",
        "as date, 2026-12-31",
        "as date, 31/12/2026",
        "as date, 12/31/2026",
    ];
    for (way, words) in ways.into_iter().enumerate() {
        presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), way + 2);
        assert!(chosen(cx).iter().any(|one| one == words));
        let [left, right] =
            ["pair-1-left-reading", "pair-1-right-reading"].map(|name| bounds(cx, name));
        assert_eq!(left.left(), bounds(cx, "pair-1-left").left());
        assert_eq!(right.right(), bounds(cx, "pair-1-remove").right());
        // The box of the text itself, without padding and arrow.
        let room = left.size.width - px(2. * metrics::SPACE_12 + 16. + 8. + 2.);
        let wide = cx.update(|window, _| {
            let run = gpui::TextRun {
                len: words.len(),
                font: crate::style::interface_font(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped =
                window
                    .text_system()
                    .shape_line(words.into(), px(metrics::BODY), &[run], None);
            shaped.width > room
        });
        assert!(!wide || left.size.height > line, "{words} is cut");
    }
}

/// Each column has its heading above its three names, and the names of the
/// status have one of their own.
#[gpui::test]
fn names_in_the_result_have_a_heading_for_each_column(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let texts = [
        "id,Số tiền,Ngày,Tổng\n1,2,3,4\n",
        "id,Số tiền,Ngày,Tổng\n1,2,3,4\n",
    ];
    compare_texts(&studio, cx, dir.path(), texts);
    presses::choose(&studio, cx, Open::Pair(3, PairPart::Column(1)), 1);
    click(cx, "compare-names");
    let headings = [
        "compare-name-heading-0",
        "compare-name-heading-1",
        "compare-name-heading-2",
        "compare-name-heading-3",
    ];
    let words = heard(cx);
    for name in ["Ngày", "Tổng = Số tiền", "Status of each row"] {
        assert!(words.iter().any(|one| one == name), "{name}: {words:#?}");
    }
    let tops = headings.map(|name| cx.debug_bounds(name).unwrap().top());
    assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
    assert!(cx.debug_bounds("compare-name-heading-4").is_none());
}

/// A lost column keeps its old name in view, and the note names the table
/// whose columns were not read from a file.
#[gpui::test]
fn a_lost_column_keeps_its_name_in_view(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let saved = dir.path().join("lost.lwflow");
    save_as(cx, &saved);
    open_saved(cx, &saved);
    let renamed = COMPARE_INVOICES[0].replace("amount_minor", "amount");
    let renamed = write(dir.path(), "renamed.csv", renamed);
    select_step(cx, "#3");
    click(cx, "saved-table-edit");
    assert!(hears(
        cx,
        "These column names come from this workflow, not from a file opened now."
    ));
    keys(cx, "escape");
    select_step(cx, "#1");
    give_read_file(cx, &renamed, "30000");
    click(cx, "table-form-apply");
    wait_until(cx, "the file is read", |cx| {
        !studio.read_with(cx, |s, _| s.reads_file_columns())
    });
    select_step(cx, "#3");
    click(cx, "saved-table-edit");
    wait_for_comparison(cx, "Choose a column that is still in the table");
    assert!(
        chosen(cx)
            .iter()
            .any(|one| one == "amount_minor, not in this table")
    );
    assert!(hears(
        cx,
        "The column names of Two come from this workflow, not from a file opened now."
    ));
    click(cx, "compare-names");
    assert!(
        heard(cx)
            .iter()
            .any(|one| one == "amount_minor, not in this table = amount_minor")
    );
    let first = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().body()[0]
            .id()
            .clone()
    });
    let at = studio.read_with(cx, |s, _| {
        let at = s.canvas_controls.borrow()[&format!("node-{}", first.as_str())]
            .bounds
            .get()
            .center();
        assert!(s.scroll.bounds().contains(&at));
        at
    });
    assert!(!cx.debug_bounds("table-form").unwrap().contains(&at));
    cx.simulate_click(at, gpui::Modifiers::default());
    settle(cx);
    assert!(cx.debug_bounds("form-leave-question").is_none());
    assert!(cx.debug_bounds("read-path").is_some());
}

// The tests below fail at 059f0738. Each one is a finding of the review.

/// Check warns about the chosen file and another file can be used to run.
#[gpui::test]
fn check_warns_about_the_chosen_file_with_a_missing_column(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let renamed = COMPARE_INVOICES[0].replace("amount_minor", "amount");
    let renamed = write(dir.path(), "renamed.csv", renamed);
    select_step(cx, "#1");
    give_read_file(cx, &renamed, "30000");
    click(cx, "table-form-apply");
    wait_until(cx, "the file is read", |cx| {
        !studio.read_with(cx, |s, _| s.reads_file_columns())
    });
    keys(cx, "f5");
    assert!(hears(cx, "Nothing to fix, 1 to look at"));
    assert!(hears(
        cx,
        "“renamed.csv” had no column named “amount_minor” when checked."
    ));
    assert!(hears(
        cx,
        "In Run setup, you can choose a file that has this column."
    ));
    keys(cx, "escape");
    let first = dir.path().join("one.csv");
    let second = dir.path().join("two.csv");
    assert_eq!(
        run_with(&studio, cx, Some([&first, &second])),
        Terminal::Succeeded
    );
}

/// Both tables had a column of this name, so the user has to know which file
/// to correct.
#[gpui::test]
fn finding_a_missing_column_does_not_say_in_which_table(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let renamed = COMPARE_INVOICES[1].replace("amount_minor", "amount");
    let renamed = write(dir.path(), "renamed.csv", renamed);
    let first = dir.path().join("one.csv");
    run_with(&studio, cx, Some([&first, &renamed]));
    let told: Vec<_> = heard(cx)
        .into_iter()
        .filter(|words| words.contains("column"))
        .collect();
    assert!(
        told.iter()
            .any(|words| words.contains("Two") || words.contains("renamed.csv")),
        "{told:#?}"
    );
}

/// The two files are read, and the step to compare them is not there. Nothing
/// says that the reason is the first row of the file.
fn offered_after(app: &mut TestAppContext, head: &str) {
    let dir = folder();
    let (studio, cx) = blank(app);
    for name in ["one.csv", "two.csv"] {
        let path = write(dir.path(), name, format!("{head}\n1,2,3\n"));
        read_file(&studio, cx, &path);
        if !form_done(cx) {
            // Refused at once, with the reason: that is good too.
            return;
        }
    }
    keys(cx, "a");
    cx.simulate_input("Compare tables");
    settle(cx);
    let words = heard(cx);
    let told = words.iter().any(|one| one.contains("columns before"));
    assert!(
        cx.debug_bounds("picker-compare-authorized").is_some() || told,
        "{:#?}",
        &words[words.len() - 6..]
    );
}

#[gpui::test]
fn finding_a_repeated_column_name_ends_in_no_matching_actions(app: &mut TestAppContext) {
    offered_after(app, "id,amount,amount");
}

#[gpui::test]
fn finding_a_blank_column_name_ends_in_no_matching_actions(app: &mut TestAppContext) {
    offered_after(app, "id,,amount");
}

#[gpui::test]
fn finding_a_very_long_column_name_ends_in_no_matching_actions(app: &mut TestAppContext) {
    offered_after(app, &format!("id,{},amount", "n".repeat(513)));
}

/// The user unfolded the other results, and runs the same workflow again.
#[gpui::test]
fn finding_a_rerun_folds_the_results_list_again(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert!(cx.debug_bounds("results-list").is_none());
    crate::studio::results::tests::choose_entry(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_some());
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert!(cx.debug_bounds("results-list").is_some());
}
