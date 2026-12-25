// Independent review of X1: a second CSV reader, awkward targets and the largest table.

/// A strict RFC 4180 reader written from the standard, not from the product parser.
fn oracle(bytes: &[u8]) -> Vec<Vec<String>> {
    let mut at = bytes.strip_prefix(b"\xef\xbb\xbf").expect("one BOM");
    let mut records = Vec::new();
    let mut record = Vec::new();
    while !at.is_empty() {
        let mut cell = Vec::new();
        if at[0] == b'"' {
            at = &at[1..];
            loop {
                let quote = at.iter().position(|b| *b == b'"').expect("closing quote");
                cell.extend_from_slice(&at[..quote]);
                at = &at[quote + 1..];
                if at.first() != Some(&b'"') {
                    break;
                }
                cell.push(b'"');
                at = &at[1..];
            }
        } else {
            let end = at
                .iter()
                .position(|b| matches!(b, b',' | b'\r' | b'\n' | b'"'))
                .expect("a record end");
            cell.extend_from_slice(&at[..end]);
            at = &at[end..];
        }
        record.push(String::from_utf8(cell).unwrap());
        if let Some(rest) = at.strip_prefix(b",") {
            at = rest;
        } else {
            at = at.strip_prefix(b"\r\n").expect("CRLF ends every record");
            records.push(std::mem::take(&mut record));
        }
    }
    assert!(record.is_empty());
    records
}

#[test]
fn review10_an_independent_reader_gets_every_cell_back() {
    let atoms = [
        "",
        " ",
        "\"",
        "\"\"",
        ",",
        "\r",
        "\n",
        "\r\n",
        "\0",
        "\t",
        "\u{feff}",
        "\u{202e}",
        "שלום",
        "🧵👩‍👩‍👧",
        "e\u{301}",
        ";",
        "'",
        "0007",
        "=A1",
    ];
    let long = "x\"\r".repeat(20_000);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let mut tables = Vec::new();
    for case in 0..300 {
        let width = 1 + next(5);
        // The first header itself starts with a BOM in every third table.
        let mut fields: Vec<Vec<String>> = vec![
            (0..width)
                .map(|c| {
                    let bom = if c == 0 && case % 3 == 0 {
                        "\u{feff}"
                    } else {
                        ""
                    };
                    format!("{bom}{}h{c}", atoms[next(atoms.len())])
                })
                .collect(),
        ];
        for _ in 0..next(8) {
            fields.push(
                (0..width)
                    .map(|_| match next(40) {
                        0 => long.clone(),
                        _ => (0..next(5)).map(|_| atoms[next(atoms.len())]).collect(),
                    })
                    .collect(),
            );
        }
        tables.push(fields);
    }
    tables.push(vec![
        (0..16_384).map(|c| format!("c{c}")).collect(),
        vec![String::new(); 16_384],
    ]);
    tables.push(vec![
        vec!["only".into()],
        vec![String::new()],
        vec![String::new()],
    ]);
    tables.push(vec![vec!["header only".into()]]);
    for fields in tables {
        let table = read_table(&encode_source(&fields));
        let mut out = Vec::new();
        write_csv(&table, Delimiter::Comma, &mut out, &Cancellation::default()).unwrap();
        assert!(oracle(&out) == fields, "oracle differs");
        let back = read_table(&out);
        assert!(back.columns().map(|c| c.name).eq(fields[0].iter()));
        assert!(back.rows().iter().map(|r| r.cells()).eq(fields[1..].iter()));
    }
}

#[test]
fn review10_negative_numbers_are_not_reported_as_formulas() {
    let table = read_table(b"amount\n-5\n-12.50\n-1000\n");
    let mut out = Vec::new();
    let count = write_csv(&table, Delimiter::Comma, &mut out, &Cancellation::default()).unwrap();
    assert_eq!(formula_notice(Locale::En, count), "");
}

#[cfg(unix)]
#[test]
fn review10_awkward_targets_are_refused_and_stay_whole() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.csv");
    let link = dir.path().join("link.csv");
    let dangling = dir.path().join("dangling.csv");
    let folder = dir.path().join("folder.csv");
    fs::write(&real, b"keep").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    std::os::unix::fs::symlink(dir.path().join("none"), &dangling).unwrap();
    fs::create_dir(&folder).unwrap();
    let cancel = Cancellation::default();
    for target in [&link, &dangling, &folder] {
        assert!(matches!(
            Destination::inspect(target.clone(), &cancel),
            Err(SaveError::NotFile)
        ));
    }
    let long = dir.path().join(format!("{}.csv", "n".repeat(300)));
    assert!(matches!(
        Destination::inspect(long, &cancel),
        Err(SaveError::Io(_))
    ));

    // The confirmed file turns into a link, or goes away, before publication.
    let table = read_table(b"h\nx\n");
    let victim = dir.path().join("victim.csv");
    for gone in [false, true] {
        fs::write(&victim, b"old").unwrap();
        let cancel = Cancellation::default();
        let dest = Destination::inspect(victim.clone(), &cancel).unwrap();
        fs::remove_file(&victim).unwrap();
        if !gone {
            std::os::unix::fs::symlink(&real, &victim).unwrap();
        }
        assert!(save(&table, Delimiter::Comma, &dest, &cancel).is_err());
        assert_eq!(fs::symlink_metadata(&victim).is_err(), gone);
        let _ = fs::remove_file(&victim);
    }
    assert_eq!(fs::read(&real).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}

#[cfg(target_os = "linux")]
#[test]
fn review10_largest_table_cancels_fast_without_a_second_copy() {
    use std::time::Instant;
    let status = |key: &str| {
        fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix(key).map(str::to_owned))
            .unwrap()
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<u64>()
            .unwrap()
    };
    let mut source = (0..200)
        .map(|c| format!("c{c}"))
        .collect::<Vec<_>>()
        .join(",");
    source.push('\n');
    let row = format!("{}\n", ["12,345678901"; 100].join(","));
    source.push_str(&row.repeat(9_999));
    let table = read_table(source.as_bytes());
    drop(source);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.csv");

    // Reset the peak so that only the save counts.
    let reset = fs::write("/proc/self/clear_refs", "5").is_ok();
    let before = status("VmRSS:");
    let cancel = Cancellation::default();
    let dest = Destination::inspect(path.clone(), &cancel).unwrap();
    let start = Instant::now();
    let stats = save(&table, Delimiter::Comma, &dest, &cancel).unwrap();
    let took = start.elapsed();
    let grown = status("VmHWM:").saturating_sub(before);
    println!(
        "SAVE {took:?} bytes={} peak+{grown}KiB reset={reset}",
        stats.bytes
    );
    assert!(!reset || grown < 8 * 1024, "peak grew by {grown} KiB");

    let old = fs::read(&path).unwrap();
    for percent in [10, 50, 90] {
        let cancel = Cancellation::default();
        let dest = Destination::inspect(path.clone(), &cancel).unwrap();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| save(&table, Delimiter::Comma, &dest, &cancel));
            std::thread::sleep(took * percent / 100);
            let accepted = cancel.transition(CANCELLED);
            let asked = Instant::now();
            let result = worker.join().unwrap();
            println!(
                "CANCEL {percent}% accepted={accepted} {:?}",
                asked.elapsed()
            );
            assert_eq!(accepted, result.is_err());
            assert!(asked.elapsed() < Duration::from_secs(1));
        });
        assert!(fs::read(&path).unwrap() == old);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
