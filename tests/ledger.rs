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
        let reader = Ledger::open_read_only(&path).unwrap();
        assert_eq!(reader.status().unwrap().runs[0].label, "legacy");
        assert_eq!(
            db.pragma_query_value(None, "application_id", |r| r.get::<_, i32>(0))
                .unwrap(),
            0
        );
        drop(reader);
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

fn verified_batch(db: &mut Ledger) -> i64 {
    let id = db.start("repair_batch", None).unwrap();
    for _ in 0..2 {
        let child = db.start("repair", Some(id)).unwrap();
        db.record(child, sample("1")).unwrap();
        db.finish(child, Outcome::Succeeded).unwrap();
    }
    id
}

#[test]
fn repair_experience_is_bounded_isolated_and_survives_restart() {
    use catdolphin::{MemoryKey, RepairHistory};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let other = tempfile::tempdir().unwrap();
    let history = RepairHistory::new(tmp.path()).unwrap();
    let second = RepairHistory::new(other.path()).unwrap();
    let mut db = Ledger::open(&path).unwrap();
    let version = ledger_version(&path);
    assert!(history.summary(&db).unwrap().batches.is_empty());
    assert!(!history.clear(&mut db).unwrap());
    assert_eq!(ledger_version(&path), version);
    let mut ids = vec![];
    for _ in 0..5 {
        let id = verified_batch(&mut db);
        history.finish(&mut db, id, 2, Outcome::Succeeded).unwrap();
        ids.insert(0, id);
    }
    let sql = Connection::open(&path).unwrap();
    let (scope, value): (String, String) = sql
        .query_row("SELECT project,note FROM notes", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(scope.starts_with("repairs-v1:"));
    assert!(!scope.contains(tmp.path().to_str().unwrap()));
    assert!(value.len() <= 256 && !value.contains("fixture"));
    let key = MemoryKey::new(tmp.path(), "batches").unwrap();
    db.remember(&key, "separate").unwrap();
    drop(db);
    let mut db = Ledger::open(&path).unwrap();
    let summary = history.summary(&db).unwrap();
    assert_eq!(summary.batches, ids[..4]);
    let report = history.by_batch(&db, false).unwrap();
    assert_eq!(report.by_batch.len(), 4);
    for (batch, id) in report.by_batch.iter().zip(&ids) {
        assert_eq!(batch.batches, [*id]);
        assert_eq!(batch.succeeded, 2);
        assert_eq!(batch.usage.cached, 120);
        assert_eq!(batch.usage.known_cost_microusd, 250);
    }
    assert!(second.by_batch(&db, false).unwrap().by_batch.is_empty());
    assert_eq!(summary.succeeded, 8);
    let totals = summary.usage;
    assert_eq!(
        (
            totals.calls,
            totals.input,
            totals.cached,
            totals.output,
            totals.known_cost_microusd
        ),
        (8, 800, 480, 160, 1000)
    );
    assert!(second.summary(&db).unwrap().batches.is_empty());
    let id = verified_batch(&mut db);
    second.finish(&mut db, id, 2, Outcome::Succeeded).unwrap();
    sql.execute(
        "UPDATE notes SET note=? WHERE project<>? AND project LIKE 'repairs-v1:%'",
        [&value, &scope],
    )
    .unwrap();
    assert!(second.summary(&db).is_err());
    assert!(second.by_batch(&db, false).is_err());
    assert!(second.clear(&mut db).unwrap());
    assert_eq!(history.summary(&db).unwrap().succeeded, 8);
    assert!(history.clear(&mut db).unwrap());
    assert_eq!(db.recall(&key).unwrap().as_deref(), Some("separate"));
    assert_eq!(db.status().unwrap().totals.calls, 12);
}

#[test]
fn failed_experience_update_rolls_back_finish_and_does_not_double_count() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    let id = verified_batch(&mut db);
    let version = ledger_version(&path);
    assert!(history.finish(&mut db, id, 2, Outcome::Failed).is_err());
    assert!(history.finish(&mut db, id, 3, Outcome::Succeeded).is_err());
    assert!(
        !history
            .finish_if(&mut db, id, 2, Outcome::Succeeded, || false)
            .unwrap()
    );
    assert_eq!(ledger_version(&path), version);
    assert_eq!(db.status().unwrap().active, 1);
    history.finish(&mut db, id, 2, Outcome::Succeeded).unwrap();
    assert!(history.finish(&mut db, id, 2, Outcome::Succeeded).is_err());
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(
        "CREATE TRIGGER blocked BEFORE UPDATE ON notes BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    )
    .unwrap();
    let next = verified_batch(&mut db);
    let events = db.events(0, 100).unwrap().len();
    assert!(
        history
            .finish(&mut db, next, 2, Outcome::Succeeded)
            .is_err()
    );
    assert_eq!(db.events(0, 100).unwrap().len(), events);
    assert_eq!(db.status().unwrap().active, 1);
    assert_eq!(history.summary(&db).unwrap().usage.calls, 2);
    sql.execute_batch("DROP TRIGGER blocked").unwrap();
    history
        .finish(&mut db, next, 2, Outcome::Succeeded)
        .unwrap();
    assert_eq!(history.summary(&db).unwrap().batches, [next, id]);
    sql.execute("UPDATE runs SET label='other' WHERE parent=?", [id])
        .unwrap();
    assert!(history.summary(&db).is_err());
    assert!(history.by_batch(&db, true).is_err());
}

#[test]
fn simultaneous_experience_updates_keep_both_batches() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let mut expected = [verified_batch(&mut db), verified_batch(&mut db)];
    let barrier = Arc::new(Barrier::new(2));
    let writers = expected.map(|id| {
        let path = path.clone();
        let barrier = barrier.clone();
        thread::spawn(move || {
            let history = catdolphin::RepairHistory::new(path.parent().unwrap()).unwrap();
            barrier.wait();
            let mut db = Ledger::open(&path).unwrap();
            history.finish(&mut db, id, 2, Outcome::Succeeded).unwrap();
        })
    });
    for writer in writers {
        writer.join().unwrap();
    }
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    let report = history.by_batch(&db, true).unwrap();
    let mut summary = report.summary;
    assert_eq!(report.by_batch.len(), 2);
    for (batch, id) in report.by_batch.iter().zip(&summary.batches) {
        assert_eq!(batch.batches, [*id]);
        assert_eq!(batch.usage.calls, 2);
    }
    summary.batches.sort();
    expected.sort();
    assert_eq!(summary.batches, expected);
    assert_eq!(summary.succeeded, 4);
    assert_eq!(summary.usage.calls, 4);
}

#[test]
fn experience_distinguishes_missing_usage_from_no_call() {
    let tmp = tempfile::tempdir().unwrap();
    let mut db = Ledger::open(tmp.path().join("db")).unwrap();
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    let parent = db.start("repair_batch", None).unwrap();
    let first = db.start("repair", Some(parent)).unwrap();
    db.finish(first, Outcome::Failed).unwrap();
    let second = db.start("repair", Some(parent)).unwrap();
    let mut unpriced = sample("1");
    unpriced.cost_microusd = None;
    db.record(second, unpriced).unwrap();
    db.record_invalid(second, "2".into(), "fixture".into())
        .unwrap();
    db.finish_with_usage_gaps(second, Outcome::Failed, Some(1))
        .unwrap();
    history.finish(&mut db, parent, 2, Outcome::Failed).unwrap();
    let summary = history.summary(&db).unwrap();
    assert_eq!(
        (
            summary.failed,
            summary.failed_without_call,
            summary.failed_after_retry
        ),
        (2, 1, 1)
    );
    assert_eq!(summary.retries, 1);
    let t = summary.usage;
    assert_eq!(
        (
            t.calls,
            t.unreported_calls,
            t.invalid_calls,
            t.unpriced_calls
        ),
        (1, 1, 1, 1)
    );
}

#[test]
fn retry_limits_follow_each_child_across_interleaving_restart_and_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    let mut db = Ledger::open(&path).unwrap();
    let parent = db.start("repair_batch", None).unwrap();
    let a = db.start("repair", Some(parent)).unwrap();
    let b = db.start("repair", Some(parent)).unwrap();
    let c = db.start("repair", Some(parent)).unwrap();
    let d = db.start("repair", Some(parent)).unwrap();
    db.record(a, sample("z")).unwrap();
    db.record(b, sample("1")).unwrap();
    db.record(c, sample("1")).unwrap();
    let mut last = sample("a");
    last.input = 120;
    last.cached = 80;
    db.record(a, last).unwrap();
    db.record_invalid(b, "2".into(), "fixture".into()).unwrap();
    db.finish(a, Outcome::Succeeded).unwrap();
    db.finish_with_usage_gaps(b, Outcome::Failed, Some(1))
        .unwrap();
    db.finish_with_usage_gaps(c, Outcome::Failed, Some(1))
        .unwrap();
    db.finish(d, Outcome::Failed).unwrap();
    history.finish(&mut db, parent, 4, Outcome::Failed).unwrap();
    let other = tempfile::tempdir().unwrap();
    let unrelated = verified_batch(&mut db);
    catdolphin::RepairHistory::new(other.path())
        .unwrap()
        .finish(&mut db, unrelated, 2, Outcome::Succeeded)
        .unwrap();
    drop(db);
    let db = Ledger::open(&path).unwrap();
    let events = db.events(0, 100).unwrap().len();
    let limits = history.retry_limits(&db).unwrap().retry_limits.unwrap();
    assert_eq!(limits.len(), 2);
    let first = &limits[0];
    assert_eq!(
        (
            first.reached,
            first.verified_here,
            first.lost_successes,
            first.skipped_calls
        ),
        (3, 0, 1, 3)
    );
    assert_eq!(first.skipped_reported_tokens, 140);
    let u = &first.skipped_usage;
    assert_eq!(
        (
            u.calls,
            u.unreported_calls,
            u.invalid_calls,
            u.unpriced_calls
        ),
        (1, 2, 1, 0)
    );
    assert_eq!(
        (u.input, u.cached, u.output, u.known_cost_microusd),
        (120, 80, 20, 125)
    );
    assert_eq!(
        (
            limits[1].reached,
            limits[1].verified_here,
            limits[1].skipped_calls
        ),
        (3, 1, 0)
    );
    assert_eq!(db.events(0, 100).unwrap().len(), events);
}

#[test]
fn retry_replay_counts_reported_gaps_once_and_refuses_ambiguous_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut db = Ledger::open(tmp.path().join("db")).unwrap();
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    for gaps in [1, 3] {
        let parent = db.start("repair_batch", None).unwrap();
        let child = db.start("repair", Some(parent)).unwrap();
        db.record(child, sample("first")).unwrap();
        db.record_missing(child, "next".into(), "fixture".into())
            .unwrap();
        db.finish_with_usage_gaps(child, Outcome::Failed, Some(gaps))
            .unwrap();
        let sibling = db.start("repair", Some(parent)).unwrap();
        db.finish(sibling, Outcome::Failed).unwrap();
        history.finish(&mut db, parent, 2, Outcome::Failed).unwrap();
        if gaps == 1 {
            let rows = history.retry_limits(&db).unwrap().retry_limits.unwrap();
            assert_eq!(rows.len(), 2);
            let first = &rows[0];
            assert_eq!(first.skipped_calls, 1);
            assert_eq!(first.skipped_usage.unreported_calls, 1);
            assert_eq!(first.skipped_usage.invalid_calls, 0);
            assert_eq!(first.skipped_reported_tokens, 0);
        } else {
            assert!(history.retry_limits(&db).is_err());
            assert!(history.by_batch(&db, true).is_err());
            let groups = history.by_batch(&db, false).unwrap().by_batch;
            assert_eq!(groups[0].usage.unreported_calls, 3);
            assert_eq!(groups[1].usage.unreported_calls, 1);
            assert_eq!(history.summary(&db).unwrap().failed, 4);
        }
    }
}

#[test]
fn read_only_experience_groups_interleaved_children_by_parent_in_finish_order() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let history = catdolphin::RepairHistory::new(tmp.path()).unwrap();
    assert!(Ledger::open_read_only(&path).is_err());
    assert!(!path.exists());
    let mut db = Ledger::open(&path).unwrap();
    let first = db.start("repair_batch", None).unwrap();
    let failed = db.start("repair", Some(first)).unwrap();
    let second = verified_batch(&mut db);
    let late = db.start("repair", Some(first)).unwrap();
    let skipped = db.start("repair", Some(first)).unwrap();
    let mut call = sample("one");
    call.cost_microusd = None;
    db.record(failed, call).unwrap();
    db.record_invalid(failed, "two".into(), "fixture".into())
        .unwrap();
    db.finish_with_usage_gaps(failed, Outcome::Failed, Some(1))
        .unwrap();
    for id in ["a", "b", "c", "d"] {
        db.record(late, sample(id)).unwrap();
    }
    db.finish(late, Outcome::Succeeded).unwrap();
    db.finish(skipped, Outcome::Failed).unwrap();
    history
        .finish(&mut db, second, 2, Outcome::Succeeded)
        .unwrap();
    history.finish(&mut db, first, 3, Outcome::Failed).unwrap();
    let mut reader = Ledger::open_read_only(&path).unwrap();
    assert!(reader.start("not writable", None).is_err());
    let detail = history.by_batch(&reader, true).unwrap();
    assert_eq!(detail.summary.batches, [first, second]);
    let rows = detail.by_batch;
    assert_eq!(rows.len(), 2);
    let mixed = &rows[0];
    assert_eq!(mixed.batches, [first]);
    assert_eq!(
        (mixed.succeeded, mixed.failed, mixed.failed_without_call),
        (1, 2, 1)
    );
    assert_eq!(
        (
            mixed.retries,
            mixed.recovered_after_retry,
            mixed.failed_after_retry
        ),
        (4, 1, 1)
    );
    let u = &mixed.usage;
    assert_eq!(
        (
            u.calls,
            u.unreported_calls,
            u.invalid_calls,
            u.unpriced_calls
        ),
        (5, 1, 1, 1)
    );
    assert_eq!(
        (u.input, u.output, u.cached, u.known_cost_microusd),
        (500, 100, 300, 500)
    );
    assert_eq!(rows[1].batches, [second]);
    assert_eq!(rows[1].usage.calls, 2);
    assert_eq!(detail.summary.retry_limits.unwrap()[3].verified_here, 1);
    assert!(history.clear(&mut db).unwrap());
    assert!(
        history
            .by_batch(&reader, false)
            .unwrap()
            .by_batch
            .is_empty()
    );
    assert_eq!(reader.status().unwrap().totals.calls, 7);
}

#[test]
fn cancellation_after_staging_commits_only_the_cancelled_finish() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    let id = db.start("local_repair", None).unwrap();
    let reader = Connection::open(&path).unwrap();
    reader
        .pragma_update(None, "journal_mode", "DELETE")
        .unwrap();
    reader.busy_timeout(std::time::Duration::ZERO).unwrap();
    let read = || {
        reader.query_row("SELECT state FROM runs WHERE id = ?", [id], |row| {
            row.get::<_, String>(0)
        })
    };
    assert_eq!(read().unwrap(), "running");
    let outcome = db
        .finish_cancellable(id, Outcome::Succeeded, || {
            assert_eq!(
                read().unwrap_err().sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            true
        })
        .unwrap();
    assert_eq!(read().unwrap(), "cancelled");
    assert_eq!(outcome, Outcome::Cancelled);
    assert_eq!(db.status().unwrap().runs[0].state, "cancelled");
    let entries = db.events(0, 10).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(matches!(
        entries[1].event,
        Event::Finished {
            outcome: Outcome::Cancelled,
            ..
        }
    ));
}
