use lensweft_queue::{
    admit, initialize, initialize_employee_target, Binding, Coordinator, Employee,
};
use rusqlite::Connection;
use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::args().nth(1).as_deref() == Some("refuse") {
        // Format 5 (PROPOSED): a historical binary pointed at a Format 5 active store
        // must refuse it before any write. The caller compares every file byte for byte.
        let mut db = Connection::open(env::args().nth(2).unwrap()).unwrap();
        let init = initialize(&db);
        let epoch = init.as_ref().ok().map(|_| Coordinator::start_epoch(&mut db).is_ok());
        println!("initialize_ok={} start_epoch_ok={:?}", init.is_ok(), epoch);
        assert!(
            init.is_err() || epoch == Some(false),
            "historical binary accepted a Format 5 store"
        );
        return;
    }
    let dir = PathBuf::from(env::var_os("ROLLBACK_DIR").unwrap());
    let mut db = Connection::open(dir.join("queue.sqlite3")).unwrap();
    let target = dir.join("target.sqlite3");
    initialize(&db).unwrap();
    if env::args().nth(1).as_deref() == Some("catalog") {
        let reference = Connection::open_in_memory().unwrap();
        reference
            .execute_batch(&std::fs::read_to_string(env::args().nth(2).unwrap()).unwrap())
            .unwrap();
        let catalog = |db: &Connection| {
            db.prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name")
                .unwrap()
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(
            catalog(&db),
            catalog(&reference),
            "historical binary catalog differs from pinned source"
        );
        return;
    }
    let coord = Coordinator::start_epoch(&mut db).unwrap();
    match env::args().nth(1).unwrap().as_str() {
        "redeem" => {
            initialize_employee_target(&target).unwrap();
            let hash = "a".repeat(64);
            admit(
                &mut db,
                &Binding {
                    queue_id: "entry",
                    workflow_id: "employee:v1",
                    revision_hash: &hash,
                    profile_hash: &hash,
                },
                &[Employee {
                    id: "002",
                    name: "fixture",
                    start_month: "01/2026",
                    amount: "1",
                }],
            )
            .unwrap();
            let lease = coord
                .claim_next(&mut db, "entry", "old", 60000)
                .unwrap()
                .unwrap()
                .lease;
            let permit = coord
                .prepare_employee_save(&mut db, &lease, &target)
                .unwrap();
            assert!(Command::new(env::var_os("MIGRATOR").unwrap())
                .args(["--ignored", "--exact", "initialize_rollback_fixture"])
                .status()
                .unwrap()
                .success());
            assert!(permit.dispatch(&coord, &mut db, &target).is_err());
        }
        "prepare" => {
            let lease = coord
                .claim_next(&mut db, "entry", "old", 60000)
                .unwrap()
                .unwrap()
                .lease;
            assert!(coord
                .prepare_employee_save(&mut db, &lease, &target)
                .is_err());
        }
        "abandoned"
            if env::var("ROLLBACK_REVISION")
                .unwrap()
                .starts_with("3e8f2a7") =>
        {
            assert!(Coordinator::outstanding(&db, "entry").unwrap().is_none());
        }
        "abandoned" | "reconcile" => {
            let claim = Coordinator::outstanding(&db, "entry").unwrap().unwrap();
            assert!(claim.needs_reconciliation);
            assert!(coord
                .reconcile_employee_save(&mut db, &claim.lease, &target)
                .is_err());
        }
        _ => panic!("unknown rollback scenario"),
    }
}
