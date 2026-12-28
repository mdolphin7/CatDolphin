use catdolphin::{Error, Event, Ledger, Outcome, Usage};
use rusqlite::Connection;
use std::{
    sync::{Arc, Barrier},
    thread,
};

fn ledger_version(path: &std::path::Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn sample(key: &str) -> Usage {
    Usage {
        call_id: key.into(),
        model: "fixture".into(),
        input: 100,
        output: 20,
        cached: 60,
        cost_microusd: Some(125),
    }
}

#[test]
fn runs_and_costs_survive_reopening() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let root = db.start("report", None).unwrap();
    let child = db.start("research", Some(root)).unwrap();
    let other = db.start("pending", None).unwrap();
    db.record(root, sample("one")).unwrap();
    let mut free = sample("two");
    free.cost_microusd = Some(0);
    db.record(root, free).unwrap();
    let mut unknown = sample("one");
    unknown.cost_microusd = None;
    db.record(child, unknown).unwrap();
    drop(db);
    let mut db = Ledger::open(&path).unwrap();
    let s = db.status().unwrap();
    assert_eq!(
        (s.active, s.active_children, s.runs_without_usage),
        (3, 1, 1)
    );
    assert_eq!(s.runs[1].parent, Some(root));
    assert_eq!(s.runs[2].id, other);
    let t = s.totals;
    assert_eq!((t.calls, t.input, t.cached, t.output), (3, 300, 180, 60));
    assert_eq!((t.known_cost_microusd, t.unpriced_calls), (125, 1));
    db.finish(child, Outcome::Failed).unwrap();
    db.finish(root, Outcome::Cancelled).unwrap();
    assert_eq!(db.status().unwrap().active, 1);
    let page = db.events(6, 1).unwrap();
    assert_eq!(page[0].seq, 7);
    assert!(matches!(
        page[0].event,
        Event::Finished {
            outcome: Outcome::Failed,
            unreported_calls: None
        }
    ));
    assert_eq!(db.events(7, 5).unwrap().len(), 1);
    assert!(db.events(8, 99).unwrap().is_empty());
    assert!(db.events(-1, 1).is_err());
    assert!(db.events(0, 1001).is_err());
}

#[test]
fn close_children_first_and_reject_late_writes() {
    let mut db = Ledger::open(":memory:").unwrap();
    assert!(matches!(
        db.start("orphan", Some(42)),
        Err(Error::Missing(42))
    ));
    let root = db.start("a", None).unwrap();
    let child = db.start("b", Some(root)).unwrap();
    assert!(matches!(
        db.finish(root, Outcome::Succeeded),
        Err(Error::ActiveChildren(_))
    ));
    db.record(child, sample("one")).unwrap();
    db.finish(child, Outcome::Succeeded).unwrap();
    assert!(!db.record(child, sample("one")).unwrap());
    assert!(matches!(
        db.record(child, sample("two")),
        Err(Error::Closed(_))
    ));
    assert!(matches!(db.start("c", Some(child)), Err(Error::Closed(_))));
    assert!(db.finish(child, Outcome::Failed).is_err());
    db.finish(root, Outcome::Succeeded).unwrap();
    assert_eq!(db.events(0, 100).unwrap().len(), 5);
}

#[test]
fn invalid_observations_leave_no_event() {
    let mut db = Ledger::open(":memory:").unwrap();
    for label in ["  ", "bad\nlabel", &"x".repeat(257)] {
        assert!(db.start(label, None).is_err())
    }
    let id = db.start("猫海豚", None).unwrap();
    let mut bad = sample("call");
    bad.cached = 101;
    assert!(db.record(id, bad).is_err());
    assert!(db.record(id, sample("")).is_err());
    db.record(id, sample("call")).unwrap();
    let mut conflict = sample("call");
    conflict.output += 1;
    assert!(matches!(db.record(id, conflict), Err(Error::Conflict)));
    assert_eq!(db.events(0, 100).unwrap().len(), 2);
}

#[test]
fn concurrent_delivery_only_counts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let id = db.start("one", None).unwrap();
    let gate = Arc::new(Barrier::new(8));
    let jobs: Vec<_> = (0..8)
        .map(|_| {
            let gate = gate.clone();
            let path = path.clone();
            thread::spawn(move || {
                let mut db = Ledger::open(path).unwrap();
                gate.wait();
                db.record(id, sample("key")).unwrap()
            })
        })
        .collect();
    let inserted = jobs
        .into_iter()
        .map(|j| j.join().unwrap())
        .filter(|&v| v)
        .count();
    assert_eq!(inserted, 1);
    assert_eq!(db.status().unwrap().totals.calls, 1);
}

#[test]
fn journal_failure_rolls_back_state() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let id = db.start("one", None).unwrap();
    Connection::open(&path).unwrap().execute_batch("CREATE TRIGGER fail BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'simulated failure'); END;").unwrap();
    assert!(
        db.finish_with_usage_gaps(id, Outcome::Succeeded, Some(1))
            .is_err()
    );
    assert_eq!(ledger_version(&path), 1);
    assert!(db.start("two", None).is_err());
    assert_eq!(db.status().unwrap().active, 1);
    assert_eq!(db.events(0, 100).unwrap().len(), 1);
}

#[test]
fn future_schema_is_preserved() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let sql = Connection::open(&path).unwrap();
    sql.pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(Ledger::open(&path), Err(Error::Version(99))));
    assert_eq!(
        sql.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        99
    );
}

#[test]
fn never_initialize_an_unrelated_database() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TABLE other (id INTEGER);")
        .unwrap();
    assert!(matches!(Ledger::open(&path), Err(Error::Invalid(_))));
    assert_eq!(
        sql.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn missing_usage_survives_an_unfinished_run_and_deduplicates_replays() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut ledger = Ledger::open(&path).unwrap();
    let id = ledger.start("ask", None).unwrap();
    let missing = |db: &mut Ledger| db.record_missing(id, "1".into(), "fixture".into());
    assert_eq!(ledger_version(&path), 1);
    assert!(missing(&mut ledger).unwrap());
    drop(ledger);
    assert_eq!(ledger_version(&path), 2);

    let mut ledger = Ledger::open(&path).unwrap();
    let s = ledger.status().unwrap();
    assert_eq!(s.active, 1);
    assert_eq!(s.totals.unreported_calls, 1);
    assert_eq!((s.totals.calls, s.totals.unpriced_calls), (0, 0));
    assert!(!missing(&mut ledger).unwrap());
    assert!(matches!(
        ledger.record(id, sample("1")),
        Err(Error::Conflict)
    ));
    ledger.record(id, sample("2")).unwrap();
    ledger
        .finish_with_usage_gaps(id, Outcome::Cancelled, Some(1))
        .unwrap();
    assert!(!missing(&mut ledger).unwrap());
    let s = ledger.status().unwrap();
    assert_eq!((s.totals.calls, s.totals.unreported_calls), (1, 1));
    assert_eq!(s.totals.input, 100);
    assert_eq!(ledger.events(0, 10).unwrap().len(), 4);
}

#[test]
fn summary_only_promotes_the_ledger_for_positive_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    for (summary, expected) in [(None, 1), (Some(0), 1), (Some(2), 2), (None, 2)] {
        let mut ledger = Ledger::open(&path).unwrap();
        let id = ledger.start("summary", None).unwrap();
        ledger
            .finish_with_usage_gaps(id, Outcome::Succeeded, summary)
            .unwrap();
        drop(ledger);
        assert_eq!(ledger_version(&path), expected);
    }
    assert_eq!(
        Ledger::open(path)
            .unwrap()
            .status()
            .unwrap()
            .totals
            .unreported_calls,
        2
    );
}

#[test]
fn adopt_only_matching_legacy_ledgers() {
    let tmp = tempfile::tempdir().unwrap();
    for version in [1, 2] {
        let path = tmp.path().join(version.to_string());
        let db = Connection::open(&path).unwrap();
        db.execute_batch(include_str!("../src/schema.sql")).unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        db.execute("INSERT INTO runs(label) VALUES ('legacy')", [])
            .unwrap();
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.status().unwrap().runs[0].label, "legacy");
        assert!(ledger.status_at(1).unwrap().runs.is_empty());
        assert_eq!(ledger_version(&path), version);
        assert_eq!(
            db.pragma_query_value(None, "application_id", |r| r.get::<_, i32>(0))
                .unwrap(),
            i32::from_be_bytes(*b"CATD")
        );
        drop(ledger);
        db.execute_batch("DROP INDEX history").unwrap();
        assert!(matches!(Ledger::open(&path), Err(Error::Invalid(_))));
    }
}

#[test]
fn foreign_databases_are_never_claimed() {
    let tmp = tempfile::tempdir().unwrap();
    for (version, app) in [(0, 99), (1, 0), (2, 0), (2, 99)] {
        let path = tmp.path().join(format!("{version}-{app}"));
        let db = Connection::open(&path).unwrap();
        if app == 0 {
            db.execute_batch(
                "CREATE TABLE runs(id INTEGER PRIMARY KEY); CREATE TABLE events(payload TEXT);",
            )
            .unwrap();
        }
        if app == 99 && version == 2 {
            db.execute_batch(include_str!("../src/schema.sql")).unwrap();
        }
        db.pragma_update(None, "application_id", app).unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        assert!(matches!(Ledger::open(&path), Err(Error::Invalid(_))));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn replay_uses_only_events_through_the_requested_sequence() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let root = db.start("root", None).unwrap();
    let child = db.start("child", Some(root)).unwrap();
    db.record(child, sample("one")).unwrap();
    db.record_invalid(child, "two".into(), "fixture".into())
        .unwrap();
    db.finish_with_usage_gaps(child, Outcome::Failed, Some(3))
        .unwrap();
    db.finish(root, Outcome::Cancelled).unwrap();
    drop(db);

    let db = Ledger::open(path).unwrap();
    assert!(matches!(db.status_at(-1), Err(Error::Invalid(_))));
    assert!(db.status_at(0).unwrap().runs.is_empty());
    assert_eq!(db.status_at(1).unwrap().runs.len(), 1);
    assert_eq!(db.status_at(2).unwrap().runs_without_usage, 2);
    let before = db.status_at(3).unwrap().totals;
    assert_eq!(
        (before.input, before.cached, before.known_cost_microusd),
        (100, 60, 125)
    );
    assert_eq!(before.invalid_calls, 0);
    let after = db.status_at(5).unwrap();
    assert_eq!(after.runs[1].state, "failed");
    assert_eq!(after.totals.unreported_calls, 3);
    assert_eq!(db.status_at(6).unwrap().runs[0].state, "cancelled");
    for _ in 0..2 {
        let s = db.status_at(4).unwrap();
        assert_eq!((s.active, s.active_children), (2, 1));
        assert_eq!((s.totals.unreported_calls, s.totals.invalid_calls), (1, 1));
    }
    assert!(db.events(6, 1).unwrap().is_empty());
}

#[test]
fn selected_runs_count_failures_and_gaps_once_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let a = db.start("repair", None).unwrap();
    let unrelated = db.start("ask", None).unwrap();
    let b = db.start("repair", None).unwrap();
    for id in [a, unrelated, b] {
        db.record(id, sample("one")).unwrap();
    }
    db.record_invalid(a, "two".into(), "fixture".into())
        .unwrap();
    db.finish(a, Outcome::Failed).unwrap();
    db.finish(b, Outcome::Succeeded).unwrap();
    drop(db);
    let db = Ledger::open(&path).unwrap();
    let s = db.status_for_runs(&[b, a, b, 999]).unwrap();
    assert_eq!(s.runs.iter().map(|r| r.id).collect::<Vec<_>>(), [a, b]);
    assert_eq!(s.active, 0);
    let t = s.totals;
    assert_eq!(
        (t.calls, t.input, t.cached, t.output, t.known_cost_microusd),
        (2, 200, 120, 40, 250)
    );
    assert_eq!((t.unreported_calls, t.invalid_calls), (1, 1));
    assert!(db.status_for_runs(&[]).unwrap().runs.is_empty());
    assert!(db.status_for_runs(&[a; 33]).is_err());
}
