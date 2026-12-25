use catdolphin::{Ledger, MemoryKey};
use std::{fs, process::Command};

#[test]
fn intake_and_cancellation_are_idempotent_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("other")).unwrap();
    let db = root.join("ledger");
    let call = |project: &str, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .env("CATD_DB", &db)
            .current_dir(root)
            .args(["queue", "--project", project])
            .args(args)
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap())
    };
    let add = ["add", "alpha", "synthetic", "--due", "40"];
    let get = ["get", "alpha"];
    let cancel = ["cancel", "alpha"];
    assert!(call(".", &get).is_none());
    assert_eq!(call(".", &cancel).unwrap()["cancelled"], false);
    let first = call(".", &add).unwrap();
    assert_eq!(first["state"], "pending");
    assert_eq!(call(".", &add).unwrap(), first);
    assert!(call("other", &get).is_none());
    let other = call("other", &add).unwrap();
    assert_ne!(first["id"], other["id"]);
    assert!(call(".", &["add", "alpha", "changed", "--due", "40"]).is_none());
    assert!(call(".", &["add", "alpha", "synthetic", "--due", "41"]).is_none());
    assert_eq!(call(".", &cancel).unwrap()["cancelled"], true);
    assert_eq!(call(".", &cancel).unwrap()["cancelled"], false);
    assert_eq!(call(".", &add).unwrap()["state"], "cancelled");
    assert_eq!(call("other", &get).unwrap(), other);
    let sql = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        sql.query_row("SELECT COUNT(*) FROM job_events", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        3
    );
    sql.execute_batch("DROP INDEX job_history").unwrap();
    assert!(Ledger::open(&db).is_err());
}

#[test]
fn simultaneous_delivery_preserves_notes_and_accounting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = root.join("ledger");
    let mut ledger = Ledger::open(&db).unwrap();
    let run = ledger.start("sample", None).unwrap();
    ledger
        .record_missing(run, "first".into(), "demo".into())
        .unwrap();
    let key = MemoryKey::new(root, "note").unwrap();
    ledger.remember(&key, "saved").unwrap();
    let connections = [Ledger::open(&db).unwrap(), Ledger::open(&db).unwrap()];
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let workers = connections.map(|mut writer| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                writer.enqueue(root, "event", "demo", 10).unwrap()
            })
        });
        let [a, b] = workers.map(|worker| worker.join().unwrap());
        assert_eq!(a, b);
    });
    assert!(ledger.enqueue(root, "bad", "demo", -1).is_err());
    assert!(ledger.enqueue(root, " ", "demo", 0).is_err());
    assert!(!ledger.cancel_job(root, "missing").unwrap());
    ledger
        .record_missing(run, "next".into(), "demo".into())
        .unwrap();
    let reopened = Ledger::open(&db).unwrap();
    assert_eq!(reopened.status().unwrap().totals.unreported_calls, 2);
    assert_eq!(reopened.recall(&key).unwrap().as_deref(), Some("saved"));
    assert_eq!(reopened.job(root, "event").unwrap().unwrap().due, 10);
    let sql = rusqlite::Connection::open(db).unwrap();
    assert_eq!(
        sql.query_row("SELECT COUNT(*) FROM job_events", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}
