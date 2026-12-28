use catdolphin::{
    Ledger,
    delegation::Workflow::{Reply, Report},
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const BATCH: &str = r#"[{"kind":"progress_summary","id":"a","values":[21,67]},
    {"kind":"progress_question","id":"b","values":[15]}]"#;

fn invoke(root: &Path, input: &str) -> Option<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", "ledger")
        .args(["batch", "--project", "."])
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
    Some(serde_json::from_slice(&out.stdout).unwrap())
}

#[test]
fn malformed_tail_rejects_the_whole_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = Ledger::open(root.join("ledger")).unwrap();
    let first = r#"{"kind":"progress_summary","id":"a","values":[1]}"#;
    for tail in [
        first,
        r#"["b","progress_summary",[0]]"#,
        r#"{"id":"b","id":"c","kind":"progress_summary","values":[1]}"#,
        r#"{"id":"b","kind":"send","values":[1]}"#,
        r#"{"id":"b","kind":{"progress_question":null},"values":[1]}"#,
        r#"{"id":"b","kind":"progress_question","values":[1],"project":"other"}"#,
    ] {
        assert!(db.batch(root, &format!("[{first},{tail}]")).is_err());
    }
    for bad in ["[]", "[101]", "[true]", "[1.5]"] {
        assert!(db.batch(root, &BATCH.replace("[15]", bad)).is_err());
    }
    assert!(db.batch(root, "[]").is_err());
    let boundary = BATCH.to_owned() + &" ".repeat(8192 - BATCH.len());
    assert!(invoke(root, &(boundary.clone() + " ")).is_none());
    assert!(db.events(0, 1).unwrap().is_empty());
    assert!(invoke(root, &boundary).is_some());
}

#[test]
fn concurrent_replay_preserves_order_and_respects_policy_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = Ledger::open(root.join("ledger")).unwrap();
    db.set_policy(root, Reply, 1).unwrap();
    let gate = std::sync::Barrier::new(2);
    let [first, second] = std::thread::scope(|scope| {
        let workers = [0, 1].map(|_| {
            scope.spawn(|| {
                gate.wait();
                invoke(root, BATCH).unwrap()
            })
        });
        workers.map(|w| w.join().unwrap())
    });
    assert_eq!(first, second);
    assert_eq!(first[0], json!({"id":"a","status":"denied","run_id":1}));
    assert_eq!(
        first[1],
        json!({"id":"b","status":"drafted","run_id":2,"text":"Draft reply. The latest reported progress is 15%."})
    );
    assert!(db.decision(root, "b").unwrap().unwrap().allowed);
    db.set_policy(root, Reply, 0).unwrap();
    let retry = invoke(root, &BATCH.replace("21,67", "42")).unwrap();
    assert_eq!(
        retry,
        json!([{"id":"a","status":"conflict"},{"id":"b","status":"policy_changed"}])
    );
    assert_eq!(db.events(0, 10).unwrap().len(), 4);
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    db.set_policy(&other, Report, 2).unwrap();
    let receipts = serde_json::to_value(db.batch(&other, BATCH).unwrap()).unwrap();
    assert_eq!(receipts[0]["status"], "drafted");
    assert_eq!(receipts[1]["status"], "denied");
    let state = db.dashboard(root).unwrap().ledger;
    assert_eq!(
        (state.active, state.runs.len(), state.totals.calls),
        (0, 4, 0)
    );
}

#[test]
fn storage_error_rolls_back_only_the_failed_event() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = Ledger::open(root.join("ledger")).unwrap();
    db.set_policy(root, Report, 2).unwrap();
    db.set_policy(root, Reply, 1).unwrap();
    let sql = rusqlite::Connection::open(root.join("ledger")).unwrap();
    sql.execute_batch(
        "CREATE TRIGGER fail_second BEFORE INSERT ON runs
         WHEN NEW.label='Local reply draft' BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(db.batch(root, BATCH).is_err());
    assert_eq!(db.decision(root, "a").unwrap().unwrap().run_id, 1);
    assert!(db.decision(root, "b").unwrap().is_none());
    sql.execute_batch("DROP TRIGGER fail_second").unwrap();
    let result = invoke(root, BATCH).unwrap();
    assert_eq!(result[0]["run_id"], 1);
    assert_eq!(result[1]["run_id"], 2);
    let bytes = std::fs::read(root.join("ledger")).unwrap();
    for private in [
        "[21,67]",
        result[0]["text"].as_str().unwrap(),
        result[1]["text"].as_str().unwrap(),
    ] {
        assert!(
            !bytes
                .windows(private.len())
                .any(|part| part == private.as_bytes())
        );
    }
    assert_eq!(db.events(0, 10).unwrap().len(), 4);
}

#[test]
fn input_limits_are_inclusive() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = Ledger::open(":memory:").unwrap();
    db.set_policy(root, Report, 100).unwrap();
    let mut events: Vec<_> = (0..9)
        .map(|i| json!({"id":format!("{i:048}"),"kind":"progress_summary","values":vec![100;100]}))
        .collect();
    let encode = |items: &[Value]| serde_json::to_string(items).unwrap();
    assert!(db.batch(root, &encode(&events)).is_err());
    events.pop();
    for id in ["", "bad id", "A", &"a".repeat(49)] {
        let mut invalid = events.clone();
        invalid[7]["id"] = json!(id);
        assert!(db.batch(root, &encode(&invalid)).is_err());
    }
    let mut invalid = events.clone();
    invalid[7]["values"] = json!(vec![1; 101]);
    assert!(db.batch(root, &encode(&invalid)).is_err());
    assert!(db.batch(root, &" ".repeat(8193)).is_err());
    assert!(db.events(0, 1).unwrap().is_empty());
    assert_eq!(db.batch(root, &encode(&events)).unwrap().len(), 8);
    assert_eq!(db.status().unwrap().runs.len(), 8);
}
