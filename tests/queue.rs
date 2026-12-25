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

#[test]
fn leases_recover_on_restart_and_reject_stale_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    assert!(db.tick(root, 0).unwrap().is_none());
    assert!(!db.complete_job(root, "x", 1, 0).unwrap());
    db.enqueue(root, "x", "test", 10).unwrap();
    assert!(db.tick(root, 9).unwrap().is_none());
    let first = db.tick(root, 10).unwrap().unwrap();
    assert_eq!((first.attempt, first.lease_until), (1, Some(40)));
    assert_eq!(db.enqueue(root, "x", "test", 10).unwrap(), first);
    drop(db);
    let mut db = Ledger::open(&path).unwrap();
    assert!(db.tick(root, 39).unwrap().is_none());
    assert!(!db.complete_job(root, "x", 1, 40).unwrap());
    let retry = db.tick(root, 40).unwrap().unwrap();
    assert_eq!((retry.attempt, retry.lease_until), (2, Some(70)));
    assert!(!db.complete_job(root, "x", 1, 41).unwrap());
    assert!(!db.complete_job(root, "x", 2, 39).unwrap());
    assert!(db.complete_job(root, "x", 2, 69).unwrap());
    assert!(!db.complete_job(root, "x", 2, 69).unwrap());
    assert!(!db.cancel_job(root, "x").unwrap());
    assert_eq!(db.enqueue(root, "x", "test", 10).unwrap().state, "done");
    assert!(db.tick(root, 100).unwrap().is_none());
}

#[test]
fn one_transition_per_tick_with_stable_order_isolation_and_escalation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let mut db = Ledger::open(":memory:").unwrap();
    db.enqueue(&other, "a", "other", 0).unwrap();
    for (event, due) in [("late", 70), ("a", 10), ("b", 10), ("skip", 1)] {
        db.enqueue(root, event, "test", due).unwrap();
    }
    db.cancel_job(root, "skip").unwrap();
    assert_eq!(db.tick(root, 10).unwrap().unwrap().event_id, "a");
    assert_eq!(db.job(root, "b").unwrap().unwrap().state, "pending");
    assert_eq!(db.tick(root, 10).unwrap().unwrap().event_id, "b");
    assert!(db.cancel_job(root, "b").unwrap());
    assert!(!db.complete_job(root, "b", 1, 11).unwrap());
    assert!(!db.complete_job(&other, "a", 1, 11).unwrap());
    assert_eq!(db.tick(root, 40).unwrap().unwrap().attempt, 2);
    let escalated = db.tick(root, 70).unwrap().unwrap();
    assert_eq!(escalated.state, "review");
    assert_eq!(escalated.attempt, 2);
    assert_eq!(escalated.lease_until, None);
    assert!(!db.complete_job(root, "a", 2, 70).unwrap());
    assert_eq!(db.tick(root, 70).unwrap().unwrap().event_id, "late");
    assert!(db.tick(root, 70).unwrap().is_none());
    assert!(db.tick(root, -1).is_err());
    assert!(db.tick(&other, i64::MAX).is_err());
    assert_eq!(db.job(&other, "a").unwrap().unwrap().state, "pending");
    assert!(!db.complete_job(root, "missing", 1, 5).unwrap());
    assert!(db.complete_job(root, "a", 0, 0).is_err());
}

#[test]
fn simultaneous_ticks_claim_one_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("db");
    let mut db = Ledger::open(&path).unwrap();
    db.enqueue(root, "a", "demo", 10).unwrap();
    let writers = [db, Ledger::open(&path).unwrap()];
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let workers = writers.map(|mut writer| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                writer.tick(root, 10).unwrap()
            })
        });
        let claims = workers.map(|worker| worker.join().unwrap());
        assert_eq!(claims.iter().flatten().count(), 1);
    });
    let output = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", &path)
        .args(["queue", "--project", ".", "tick", "--now", "40"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["attempt"],
        2
    );
    let output = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", &path)
        .args([
            "queue",
            "--project",
            ".",
            "complete",
            "a",
            "--attempt",
            "2",
            "--now",
            "41",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["completed"],
        true
    );
}

#[test]
fn reviews_follow_escalation_order_across_restarts_and_projects() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    assert!(db.reviews(root, 0, 1).unwrap().is_empty());
    for (after, limit) in [(-1, 1), (0, 0), (0, 1001)] {
        assert!(db.reviews(root, after, limit).is_err());
    }
    db.enqueue(root, "late", "private", 100).unwrap();
    db.enqueue(root, "early", "private", 0).unwrap();
    db.enqueue(&other, "hidden", "private", 0).unwrap();
    for (project, start) in [(root, 0), (other.as_path(), 0), (root, 100)] {
        for now in [start, start + 30, start + 60] {
            db.tick(project, now).unwrap().unwrap();
        }
    }
    drop(db);
    let db = Ledger::open(&path).unwrap();
    let first = db.reviews(root, 0, 1).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].event_id, "early");
    let cursor = first[0].seq;
    let page = db.reviews(root, cursor, 1000).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].event_id, "late");
    assert!(db.reviews(root, page[0].seq, 1).unwrap().is_empty());
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .env("CATD_DB", path)
        .current_dir(root)
        .args([
            "queue",
            "--project",
            ".",
            "reviews",
            "--after",
            &cursor.to_string(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(),
        serde_json::json!([{"seq":page[0].seq,"event_id":"late","attempt":2}])
    );
}
