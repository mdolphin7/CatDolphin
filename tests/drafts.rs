use catdolphin::{
    Ledger,
    delegation::Workflow::{Reply, Report},
};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn drafts_and_denials_survive_restart_without_storing_content() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("ledger");
    let call = |args: &[&str], input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        if !out.status.success() {
            assert!(out.stdout.is_empty());
            return None;
        }
        Some(serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap())
    };
    let report = ["draft", "--project", ".", "report", "a"];
    let input = "[60,90,40]";
    let reply = ["draft", "--project", ".", "reply", "b"];
    for bad in ["[]", "[101]", "[true]", "[1.2]", &" ".repeat(1025)] {
        assert!(call(&report, bad).is_none());
    }
    assert!(call(&reply, input).is_none());
    assert!(call(&reply, input).is_none());
    let audit = call(&["decision", "--project", ".", "b"], "").unwrap();
    assert_eq!(
        audit,
        serde_json::json!({"run_id":1,"workflow":"reply","revision":0,"allowed":false})
    );
    let mut db = Ledger::open(&path).unwrap();
    let policy = db.set_policy(root, Report, 3).unwrap();
    let draft = call(&report, input).unwrap();
    assert_eq!(
        draft["text"],
        "Draft report. Observations 3. Range 40% to 90%. Latest 40%."
    );
    assert_eq!(call(&report, input).unwrap(), draft);
    assert!(call(&report, "[40,90,60]").is_none());
    let decision = db.decision(root, "a").unwrap().unwrap();
    assert!(decision.allowed);
    assert_eq!(decision.revision, policy.revision);
    db.set_policy(root, Reply, 2).unwrap();
    assert!(call(&reply, input).is_none());
    assert!(db.draft(root, Reply, "c", &[60, 90, 40]).is_err());
    assert!(!db.decision(root, "c").unwrap().unwrap().allowed);
    let reply = db.draft(root, Reply, "d", &[90, 40]).unwrap();
    assert_eq!(
        reply.text,
        "Draft reply. The latest reported progress is 40%. The previous update was 90%."
    );
    db.set_policy(root, Report, 0).unwrap();
    assert!(call(&report, input).is_none());
    db.set_policy(root, Report, 3).unwrap();
    assert!(call(&report, input).is_none());
    let s = db.dashboard(root).unwrap().ledger;
    assert_eq!(
        (
            s.runs.len(),
            s.active,
            s.totals.calls,
            s.totals.unreported_calls
        ),
        (4, 0, 0, 0)
    );
    assert_eq!(s.runs[0].state, "failed");
    assert_eq!(s.runs[1].state, "succeeded");
    drop(db);
    let bytes = std::fs::read(path).unwrap();
    for private in [
        input.as_bytes(),
        reply.text.as_bytes(),
        draft["text"].as_str().unwrap().as_bytes(),
    ] {
        assert!(!bytes.windows(private.len()).any(|w| w == private));
    }
}

#[test]
fn concurrent_duplicates_share_one_run_and_ids_are_project_local() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    db.set_policy(root, Report, 100).unwrap();
    let gate = std::sync::Barrier::new(2);
    let writers = [Ledger::open(&path).unwrap(), Ledger::open(&path).unwrap()];
    std::thread::scope(|scope| {
        let threads = writers.map(|mut writer| {
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                writer.draft(root, Report, "id", &[100; 100]).unwrap()
            })
        });
        let [a, b] = threads.map(|t| t.join().unwrap());
        assert_eq!(a.run_id, b.run_id);
        assert_eq!(a.text, b.text);
    });
    assert!(db.draft(root, Reply, "id", &[100; 100]).is_err());
    assert!(db.draft(root, Report, "bad", &[0; 101]).is_err());
    assert_eq!(db.events(0, 10).unwrap().len(), 2);
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    assert!(db.decision(&other, "id").unwrap().is_none());
    assert!(db.draft(&other, Report, "id", &[0]).is_err());
    assert!(!db.decision(&other, "id").unwrap().unwrap().allowed);
}

#[test]
fn failed_finish_rolls_back_decision_run_and_migration() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    db.set_policy(root, Reply, 1).unwrap();
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON events WHEN NEW.payload ->> 'kind'='finished' BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(db.draft(root, Reply, "id", &[0]).is_err());
    assert!(db.decision(root, "id").unwrap().is_none());
    assert!(db.status().unwrap().runs.is_empty());
    assert!(db.events(0, 1).unwrap().is_empty());
    assert_eq!(
        sql.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        6
    );
    sql.execute_batch("DROP TRIGGER fail").unwrap();
    assert_eq!(db.draft(root, Reply, "id", &[0]).unwrap().run_id, 1);
}
