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
    cx.debug_bounds("table-form").is_none()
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
            None => click(cx, confirm),
        }
        comparison_pause(cx);
    }
    click(cx, "runtime-v1-submit");
    wait_until(cx, "the run ends", |cx| {
        studio.read_with(cx, |s, _| s.in_memory.is_none())
    });
    terminal(studio, cx)
}

fn exported(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path) -> String {
    click(cx, "run-export-save");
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
    assert!(cx.debug_bounds("table-form").is_none());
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
        tab_to(cx, "Browse…");
        press(cx, "enter");
        select_comparison_file(cx, &path);
        wait_until(cx, "the rows of the file", |cx| {
            cx.debug_bounds("table-form-total").is_some()
        });
        tab_to(cx, "Apply");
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
    tab_to(cx, "Apply");
    press(cx, "enter");
    assert!(cx.debug_bounds("table-form").is_none());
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
    walk_to(cx, "shift-tab", "Save as CSV…");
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
        hears(cx, "One has more than one row with key"),
        "{:#?}",
        heard(cx)
    );
    assert!(cx.debug_bounds("run-export-save").is_none());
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
    let (rows, counts) = answer(["One", "Two"], [&tables[0], &tables[1]], 1);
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
    let left_out = "Cột số 17, Cột số 18, Cột số 19, Cột số 20, Cột số 21, Cột số 22 and 17 more";
    assert!(hears(cx, &format!("Not compared: {left_out}")));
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
    assert!(cx.debug_bounds("table-form").is_none());
    click(cx, "saved-table-edit");
    assert!(cx.debug_bounds("compare-too-many").is_none());
    assert!(hears(
        cx,
        "In both tables but not compared: Cột số 1, Cột số 17"
    ));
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
    assert!(cx.debug_bounds("table-form").is_none());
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
    assert!(cx.debug_bounds("run-export-save").is_none());

    select_step(cx, "#1");
    // The results have the right side after a run.
    click(cx, "right-properties-tab");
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
    assert!(cx.debug_bounds("run-export-save").is_none());
}

// The tests below fail at 059f0738. Each one is a finding of the review.

/// Check is the place to find this before a run, and the form knows it.
#[gpui::test]
fn finding_check_says_nothing_about_a_column_that_is_gone(app: &mut TestAppContext) {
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
    assert!(!hears(cx, "Nothing to fix"));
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
        if cx.debug_bounds("table-form").is_some() {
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

/// The form tells how many match cells it could not read, and says nothing
/// about the compared ones.
#[gpui::test]
fn finding_unreadable_amounts_are_not_told(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let texts = ["id,amount\n1,\"1,000\"\n2,5\n", "id,amount\n1,1000\n2,5\n"];
    compare_texts(&studio, cx, dir.path(), texts);
    presses::press(cx, "pair-1-options");
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 2);
    counted(cx, [1, 1, 0, 0], ["One", "Two"]);
    assert!(hears(cx, "unreadable") || hears(cx, "cannot be read"));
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
    click(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_some());
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert!(cx.debug_bounds("results-list").is_some());
}

/// Turn the wheel sideways over the rows of the preview.
fn scroll_rows(cx: &mut VisualTestContext, by: f32) {
    let grid = cx.debug_bounds("table-form-table").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: grid.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(-by), px(0.))),
        modifiers: Default::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle(cx);
}

/// Seven digits that differ in the last one, at many widths and many places of
/// the scroll. A part of an amount is never drawn alone: the cell is in view as
/// a whole, up to its padding, or it has the ellipsis.
#[gpui::test]
fn recheck_no_part_of_an_amount_is_shown_alone(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    let rows = |more: u32| {
        let line = |id: u32| format!("{id},{},{}\n", 2_634_810 + id + more, 7_182_540 + id - more);
        "id,due,paid\n".to_owned() + &(1..=6).map(line).collect::<String>()
    };
    let texts = [rows(0), rows(1)];
    compare_texts(
        &studio,
        cx,
        dir.path(),
        texts.each_ref().map(String::as_str),
    );
    counted(cx, [0, 6, 0, 0], ["One", "Two"]);
    let cells = [
        ("compare-preview-cell-2-1", "compare-preview-cell-2-1-edge"),
        ("compare-preview-cell-2-2", "compare-preview-cell-2-2-edge"),
        ("compare-preview-cell-2-3", "compare-preview-cell-2-3-edge"),
        ("compare-preview-cell-2-4", "compare-preview-cell-2-4-edge"),
    ];
    let (mut whole, mut cut, mut slivers) = (0, 0, 0);
    for width in (1000..1960).step_by(96) {
        resize(cx, (width as f32, 800.));
        scroll_rows(cx, -2000.);
        for _ in 0..16 {
            let answer = cx.debug_bounds("compare-preview-cell-2-5").unwrap();
            let key = cx.debug_bounds("compare-preview-cell-2-0").unwrap();
            let grid = cx.debug_bounds("table-form-table").unwrap();
            // The middle of the table, between the columns that stay.
            let right = if answer.right() <= grid.right() {
                answer.left().min(grid.right())
            } else {
                grid.right()
            };
            for (cell, edge) in cells {
                let Some(cell) = cx.debug_bounds(cell) else {
                    continue;
                };
                let left = cell.left().max(key.right());
                let seen = cell.right().min(right) - left;
                let edge = cx.debug_bounds(edge).is_some();
                if seen <= px(1.) {
                    continue;
                } else if edge {
                    cut += 1;
                } else if seen + px(14.) >= cell.size.width {
                    whole += 1;
                } else {
                    assert!(
                        seen < px(24.),
                        "{width}: {seen:?} of {:?} without an ellipsis",
                        cell.size.width
                    );
                    slivers += 1;
                }
            }
            scroll_rows(cx, 17.);
        }
    }
    println!("whole {whole}, with an ellipsis {cut}, too narrow for one {slivers}");
    assert!(whole > 100 && cut > 100);
}

/// The program for a blind user reads the whole value of each cell in view,
/// also where only an ellipsis is drawn, with two match columns and values that
/// are empty, long or have spaces at their ends.
#[gpui::test]
fn recheck_cells_keep_their_names_while_scrolling(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    // The table names up to 200 characters of a cell.
    let long = "Đây là một ghi chú rất dài ".repeat(6);
    let texts = [
        format!("Mã,Kỳ,Ghi chú,Số,Trống,Cách\nA,1,{long}a,1234567,,x\nA,2,b,5,,y\n"),
        format!("Mã,Kỳ,Ghi chú,Số,Trống,Cách\nA,1,{long}b,1234568,có,x  \nA,2,b,5,,y\n"),
    ];
    compare_texts(
        &studio,
        cx,
        dir.path(),
        texts.each_ref().map(String::as_str),
    );
    click(cx, "compare-add-key");
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(6, PairPart::Column(side)), 1);
    }
    counted(cx, [1, 1, 0, 0], ["One", "Two"]);
    for width in [1920., 1440., 1366., 1280.] {
        resize(cx, (width, 800.));
        scroll_rows(cx, -4000.);
        let mut named: std::collections::HashSet<String> = Default::default();
        for _ in 0..40 {
            named.extend(heard(cx));
            scroll_rows(cx, 37.);
        }
        let has = |words: &str| named.iter().any(|one| one == words);
        for words in [
            "Different, 1234567".to_owned(),
            "Different, 1234568".to_owned(),
            "Different, có".to_owned(),
            "Different, x".to_owned(),
        ] {
            assert!(has(&words), "{width}: {words}");
        }
        let notes: Vec<_> = { named.iter() }
            .filter(|one| one.starts_with("Different, Đây là một ghi chú"))
            .collect();
        assert_eq!(notes.len(), 2, "{width}");
        let spaces = named.iter().filter(|one| one.starts_with("Different, x"));
        assert!(spaces.count() > 1, "{width}: the spaces are told");
    }
}

/// The unfolded list belongs to one workflow. Another one opens folded, and
/// going back does not depend on it either.
#[gpui::test]
fn recheck_another_workflow_does_not_take_over_the_open_list(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let saved = dir.path().join("first.lwflow");
    save_as(cx, &saved);
    let other = dir.path().join("second.lwflow");
    std::fs::copy(&saved, &other).unwrap();
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    click(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_some());
    // An edit is the same workflow, and a failed run in between as well.
    assert_eq!(run_with(&studio, cx, None), Terminal::Succeeded);
    assert!(cx.debug_bounds("results-list").is_some());
    let gone = write(dir.path(), "gone.csv", "invoice,other\n1,2\n");
    let two = dir.path().join("two.csv");
    assert!(matches!(
        run_with(&studio, cx, Some([&gone, &two])),
        Terminal::Failed(_)
    ));
    let one = dir.path().join("one.csv");
    assert_eq!(
        run_with(&studio, cx, Some([&one, &two])),
        Terminal::Succeeded
    );
    assert!(
        cx.debug_bounds("results-list").is_some(),
        "after a failed run"
    );

    open_saved(cx, &other);
    assert_eq!(
        run_with(&studio, cx, Some([&one, &two])),
        Terminal::Succeeded
    );
    assert!(
        cx.debug_bounds("results-list").is_none(),
        "another workflow"
    );
}

/// A person moves the mouse more than once before resting on a cell.
#[gpui::test]
fn recheck_the_full_value_after_a_real_mouse_move(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    let cell = cx.debug_bounds("compare-preview-cell-0-1").unwrap();
    let mut shown = Vec::new();
    for moves in 1..4 {
        cx.simulate_mouse_move(gpui::point(px(5.), px(400.)), None, Default::default());
        settle(cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(cx);
        for at in 0..moves {
            let to = cell.center() + gpui::point(px(at as f32), px(0.));
            cx.simulate_mouse_move(to, None, Default::default());
            settle(cx);
            cx.executor().advance_clock(Duration::from_millis(100));
            settle(cx);
        }
        cx.executor().advance_clock(Duration::from_secs(2));
        settle(cx);
        shown.push(cx.debug_bounds("studio-status-detail-tip").is_some());
    }
    assert_eq!(shown, [true; 3]);
}

/// The scroll bar and the marked row draw the table again while the mouse
/// rests. The tip waits half a second and must outlive that.
#[gpui::test]
fn recheck_the_full_value_survives_a_new_frame(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = blank(app);
    compare_texts(&studio, cx, dir.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    let cell = cx.debug_bounds("compare-preview-cell-0-1").unwrap();
    cx.simulate_mouse_move(cell.center(), None, Default::default());
    settle(cx);
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.update(|window, _| window.refresh());
        settle(cx);
    }
    cx.executor().advance_clock(Duration::from_secs(1));
    settle(cx);
    assert!(cx.debug_bounds("studio-status-detail-tip").is_some());
}
