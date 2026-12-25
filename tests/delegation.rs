use catdolphin::{
    Ledger, MemoryKey,
    delegation::{
        Policy,
        Workflow::{Reply, Report},
    },
};
use std::process::Command;

#[test]
fn explicit_limits_are_scoped_and_revocable_across_processes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join("other")).unwrap();
    let call = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("ledger"))
            .arg("policy")
            .args(args)
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap())
    };
    let disabled = serde_json::json!({"revision":0,"limit":0});
    assert_eq!(call(&["--project", ".", "report"]).unwrap(), disabled);
    assert!(call(&["--project", ".", "send", "--limit", "1"]).is_none());
    assert!(call(&["--project", ".", "report", "--limit", "101"]).is_none());
    let set = ["--project", ".", "report", "--limit", "100"];
    let first = call(&set).unwrap();
    assert_eq!(first, serde_json::json!({"revision":1,"limit":100}));
    assert_eq!(call(&set).unwrap(), first);
    assert_eq!(call(&["--project", "other", "report"]).unwrap(), disabled);
    assert_eq!(call(&["--project", ".", "reply"]).unwrap(), disabled);
    let revoked = call(&["--project", ".", "report", "--limit", "0"]).unwrap();
    assert_eq!(revoked, serde_json::json!({"revision":2,"limit":0}));
    assert_eq!(call(&["--project", ".", "report"]).unwrap(), revoked);
}

#[test]
fn policy_upgrade_preserves_prior_versions_and_rejects_schema_drift() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for v in 1..=5 {
        let path = root.join(v.to_string());
        let mut db = Ledger::open(&path).unwrap();
        let run = db.start("demo", None).unwrap();
        let key = MemoryKey::new(root, "report").unwrap();
        if v >= 2 {
            db.record_missing(run, "a".into(), "mock".into()).unwrap();
        }
        if v >= 3 {
            db.remember(&key, "demo").unwrap();
        }
        if v >= 4 {
            db.enqueue(root, "a", "demo", 0).unwrap();
        }
        if v == 5 {
            db.tick(root, 0).unwrap();
            db.assign_job(root, "a", 1, 0, "A", "workers = 1").unwrap();
        }
        assert_eq!(db.set_policy(root, Reply, 0).unwrap(), Policy::default());
        let sql = rusqlite::Connection::open(&path).unwrap();
        let version = || {
            sql.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
                .unwrap()
        };
        assert_eq!(version(), v);
        let policy = db.set_policy(root, Reply, 1).unwrap();
        drop(db);
        let mut db = Ledger::open(&path).unwrap();
        assert_eq!(db.policy(root, Reply).unwrap(), policy);
        assert_eq!(db.policy(root, Report).unwrap(), Policy::default());
        assert_eq!(db.status().unwrap().active, 1);
        if v >= 3 {
            assert_eq!(db.recall(&key).unwrap().as_deref(), Some("demo"));
        }
        assert_eq!(db.job(root, "a").unwrap().is_some(), v >= 4);
        if v == 5 {
            assert!(!db.complete_job(root, "a", 1, 1).unwrap());
        }
        db.record_missing(run, "b".into(), "mock".into()).unwrap();
        assert_eq!(version(), 6);
        sql.execute_batch("DROP INDEX policy_history").unwrap();
        assert!(Ledger::open(&path).is_err());
    }
}

#[test]
fn simultaneous_grants_and_revocations_each_append_one_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    let run = db.start("demo", None).unwrap();
    db.record_missing(run, "a".into(), "mock".into()).unwrap();
    let snapshot =
        |db: &Ledger| serde_json::json!([db.status().unwrap(), db.events(0, 10).unwrap()]);
    let before = snapshot(&db);
    drop(db);

    for (revision, limit) in [(1, 5), (2, 0)] {
        let expected = Policy { revision, limit };
        let connections = [Ledger::open(&path).unwrap(), Ledger::open(&path).unwrap()];
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let writers = connections.map(|mut writer| {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    writer.set_policy(root, Report, limit).unwrap()
                })
            });
            for writer in writers {
                assert_eq!(writer.join().unwrap(), expected);
            }
        });
        let reopened = Ledger::open(&path).unwrap();
        assert_eq!(reopened.policy(root, Report).unwrap(), expected);
        assert_eq!(snapshot(&reopened), before);
        let sql = rusqlite::Connection::open(&path).unwrap();
        let count: i64 = sql
            .query_row("SELECT COUNT(*) FROM draft_policies", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, revision);
    }
}
