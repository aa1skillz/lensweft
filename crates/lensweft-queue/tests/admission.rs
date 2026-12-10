use lensweft_queue::{admit, initialize, AdmissionError, Binding, Employee};
use rusqlite::Connection;

const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn binding() -> Binding<'static> {
    Binding {
        queue_id: "entry",
        workflow_id: "employee-form",
        revision_hash: REV,
        profile_hash: PROFILE,
    }
}

fn employee(id: &str) -> Employee<'_> {
    Employee {
        id,
        name: "Nhân viên mẫu",
        start_month: "01/2026",
        amount: "1250.50",
    }
}

#[test]
fn exact_intent_is_idempotent_and_conflicts_roll_back_the_entire_batch() {
    let mut db = Connection::open_in_memory().unwrap();
    initialize(&db).unwrap();
    let original = admit(&mut db, &binding(), &[employee("001")]).unwrap();
    let same = admit(&mut db, &binding(), &[employee("001")]).unwrap();
    assert_eq!(same[0].item_id, original[0].item_id);
    assert!(!same[0].inserted);
    let changed = Employee {
        amount: "1250.5",
        ..employee("001")
    };
    assert!(matches!(
        admit(&mut db, &binding(), &[employee("1"), changed]),
        Err(AdmissionError::ConflictingIntent(2))
    ));
    assert!(admit(&mut db, &binding(), &[employee("1")]).unwrap()[0].inserted);
    for changed in [
        Binding {
            workflow_id: "other-processor",
            ..binding()
        },
        Binding {
            revision_hash: PROFILE,
            ..binding()
        },
        Binding {
            profile_hash: REV,
            ..binding()
        },
    ] {
        assert!(matches!(
            admit(&mut db, &changed, &[employee("001")]),
            Err(AdmissionError::ConflictingIntent(1))
        ));
    }
    let separate = Binding {
        queue_id: "other-queue",
        ..binding()
    };
    assert!(admit(&mut db, &separate, &[employee("001")]).unwrap()[0].inserted);
}

#[test]
fn concurrent_connections_admit_a_thousand_items_once() {
    let path = std::env::temp_dir().join(format!(
        "lensweft-admission-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let db = Connection::open(&path).unwrap();
    initialize(&db).unwrap();
    let start = std::sync::Barrier::new(2);
    let keys: Vec<_> = (1..=1000).map(|i| format!("{i:06}")).collect();
    let rows: Vec<_> = keys.iter().map(|key| employee(key)).collect();
    std::thread::scope(|scope| {
        let write = || {
            let mut writer = Connection::open(&path).unwrap();
            start.wait();
            admit(&mut writer, &binding(), &rows).unwrap()
        };
        let thread = scope.spawn(write);
        let a = write();
        let b = thread.join().unwrap();
        for (left, right) in a.iter().zip(b) {
            assert_eq!(left.item_id, right.item_id);
            assert_ne!(left.inserted, right.inserted);
        }
    });
    drop(db);
    let mut reopened = Connection::open(&path).unwrap();
    assert!(admit(&mut reopened, &binding(), &rows)
        .unwrap()
        .iter()
        .all(|r| !r.inserted));
    let count: i64 = reopened
        .query_row(
            "SELECT count(*) FROM employee_work_item_v1 WHERE state='pending'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1000);
    drop(reopened);
    std::fs::remove_file(path).unwrap();
}
