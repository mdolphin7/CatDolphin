use catdolphin::{Ledger, worker::Reply};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const SOURCE: &str = "old_workers = 2\nworkers = 42";
fn reply(id: i64) -> Reply {
    Reply {
        job_id: id,
        attempt: 1,
        worker: "A".into(),
        line: 2,
        excerpt: "workers = 42".into(),
        answer: "42".into(),
    }
}

#[test]
fn only_the_bound_source_worker_and_current_lease_can_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("db");
    let mut db = Ledger::open(&path).unwrap();
    assert!(db.assign_job(root, "task", 1, 10, "A", SOURCE).is_err());
    let id = db.enqueue(root, "task", "demo", 10).unwrap().id;
    let valid = reply(id);
    assert!(db.assign_job(root, "task", 1, 10, "A", SOURCE).is_err());
    let job = db.tick(root, 10).unwrap().unwrap();
    assert!(!db.verify_job(root, "task", 10, SOURCE, &valid).unwrap());
    for bad in [
        "old_workers = 2",
        "workers=42",
        "workers = x",
        "workers = 42\nworkers = 42",
        "workers = 42\nworkers=43",
        "workers = 42\n workers = 43",
        "workers: 43\nworkers = 42",
        "\tworkers\nworkers = 42",
        &"x".repeat(65537),
    ] {
        assert!(db.assign_job(root, "task", 1, 10, "A", bad).is_err());
    }
    for _ in 0..2 {
        assert_eq!(
            db.assign_job(root, "task", 1, 10, "A", SOURCE).unwrap(),
            job
        );
    }
    assert!(db.assign_job(root, "task", 1, 10, "B", SOURCE).is_err());
    assert!(!db.complete_job(root, "task", 1, 11).unwrap());
    drop(db);
    let mut db = Ledger::open(&path).unwrap();
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    assert!(!db.verify_job(&other, "task", 11, SOURCE, &valid).unwrap());
    for bad in [
        Reply {
            worker: "B".into(),
            ..reply(id)
        },
        reply(id + 1),
        Reply {
            line: 1,
            ..reply(id)
        },
        Reply {
            excerpt: "workers = 2".into(),
            ..reply(id)
        },
        Reply {
            answer: "2".into(),
            ..reply(id)
        },
    ] {
        assert!(!db.verify_job(root, "task", 11, SOURCE, &bad).unwrap());
    }
    assert!(
        !db.verify_job(root, "task", 11, &format!("{SOURCE}\n"), &valid)
            .unwrap()
    );
    assert!(!db.verify_job(root, "task", 40, SOURCE, &valid).unwrap());
    db.tick(root, 40).unwrap();
    assert!(!db.complete_job(root, "task", 2, 41).unwrap());
    assert!(
        db.assign_job(root, "task", 2, 41, "B", "workers = 1")
            .is_err()
    );
    db.assign_job(root, "task", 2, 41, "B", SOURCE).unwrap();
    assert!(!db.verify_job(root, "task", 42, SOURCE, &valid).unwrap());
    let retry = Reply {
        attempt: 2,
        worker: "B".into(),
        ..valid
    };
    let writers = [db, Ledger::open(&path).unwrap()];
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let replies = writers.map(|mut handle| {
            let (barrier, retry) = (&barrier, &retry);
            scope.spawn(move || {
                barrier.wait();
                handle.verify_job(root, "task", 42, SOURCE, retry).unwrap()
            })
        });
        let [a, b] = replies.map(|r| r.join().unwrap());
        assert_ne!(a, b);
    });
    assert_eq!(
        Ledger::open(path)
            .unwrap()
            .job(root, "task")
            .unwrap()
            .unwrap()
            .state,
        "done"
    );
}

#[test]
fn offline_cli_rejects_cancelled_or_malformed_replies() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    let call = |args: &[&str], input: &str| {
        let mut cmd = vec!["queue", "--project", "."];
        cmd.extend_from_slice(args);
        invoke(root, &cmd, input)
    };
    let job = db.enqueue(root, "event", "demo", 1).unwrap();
    db.tick(root, 1).unwrap();
    assert!(
        call(
            &[
                "assign",
                "event",
                "--attempt",
                "1",
                "--now",
                "1",
                "--worker",
                "A"
            ],
            SOURCE
        )
        .status
        .success()
    );
    let verify = ["verify", "event", "--now", "2"];
    assert!(!call(&verify, "{}").status.success());
    db.cancel_job(root, "event").unwrap();
    let envelope = serde_json::json!({"source":SOURCE,"reply":{"job_id":job.id,"worker":"A","attempt":1,"line":2,"excerpt":"workers = 42","answer":"42"}});
    let out = call(&verify, &envelope.to_string());
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["accepted"],
        false
    );
}

fn invoke(root: &std::path::Path, args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("ledger"))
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
    child.wait_with_output().unwrap()
}

#[test]
fn standalone_worker_returns_only_evidence_and_never_opens_a_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut request = serde_json::json!({"job_id":7,"attempt":2,"worker":"B","source":SOURCE});
    let call = |msg: &serde_json::Value| invoke(root, &["worker"], &msg.to_string());
    let out = call(&request);
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(),
        serde_json::json!({"job_id":7,"attempt":2,"worker":"B","line":2,"excerpt":"workers = 42","answer":"42"})
    );
    for text in [
        "other = 42",
        "workers = ",
        "workers = 1234567",
        "workers = 42\nworkers = 42",
        "workers = 42\nworkers=43",
        "workers = 42\n workers = 43",
        "workers: 43\nworkers = 42",
        "\tworkers\nworkers = 42",
        "workers = abc",
    ] {
        request["source"] = text.into();
        let out = call(&request);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    request["source"] = "workers_old = 7\nworkers = 42\nworkers2 = 11".into();
    let result = call(&request);
    assert!(result.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["line"],
        2
    );
    request["source"] = SOURCE.into();
    request["attempt"] = 0.into();
    assert!(!call(&request).status.success());
    request["attempt"] = 1.into();
    request["unexpected"] = true.into();
    assert!(!call(&request).status.success());
    assert!(!root.join("ledger").exists());
}

#[test]
fn local_handoff_completes_once_and_rejects_delayed_first_worker() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut db = Ledger::open(root.join("ledger")).unwrap();
    let id = db.enqueue(root, "task", "not executable", 10).unwrap().id;
    db.tick(root, 10).unwrap();
    db.assign_job(root, "task", 1, 10, "A", SOURCE).unwrap();
    db.tick(root, 40).unwrap();
    let args = [
        "queue",
        "--project",
        ".",
        "assign",
        "task",
        "--attempt",
        "2",
        "--now",
        "40",
        "--worker",
        "B",
        "--local",
    ];
    let out = invoke(root, &args, SOURCE);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["accepted"], true);
    assert_eq!(result["reply"]["answer"], "42");
    assert_eq!(result["reply"]["worker"], "B");
    assert!(!db.verify_job(root, "task", 41, SOURCE, &reply(id)).unwrap());
    assert!(!invoke(root, &args, SOURCE).status.success());
    assert_eq!(db.job(root, "task").unwrap().unwrap().state, "done");
}

#[test]
fn local_pair_reports_each_lease_independently() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    for event in ["a", "b", "c", "d"] {
        db.enqueue(root, event, "demo", 0).unwrap();
        db.tick(root, 0).unwrap();
    }
    let dispatch = |tasks: Value| {
        let out = invoke(
            root,
            &["queue", "--project", ".", "dispatch", "--now", "1"],
            &tasks.to_string(),
        );
        if !out.status.success() {
            assert!(out.stdout.is_empty());
            return None;
        }
        Some(serde_json::from_slice::<Value>(&out.stdout).unwrap())
    };
    let task = |event: &str, worker: &str| json!({"event":event,"worker":worker,"attempt":1,"source":SOURCE});
    let a = task("a", "A");
    let b = task("b", "B");
    for bad in [
        json!([a]),
        json!([a, b, a]),
        json!([a, task("a", "B")]),
        json!([a, task("b", "A")]),
    ] {
        assert!(dispatch(bad).is_none());
    }
    let sql = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        sql.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        4
    );
    assert_eq!(
        dispatch(json!([a, b])).unwrap(),
        json!({"outcomes":["accepted","accepted"]})
    );
    assert_eq!(
        dispatch(json!([a, b])).unwrap()["outcomes"],
        json!(["assignment_error", "assignment_error"])
    );
    db.cancel_job(root, "c").unwrap();
    assert_eq!(
        dispatch(json!([task("c", "C"), task("d", "D")])).unwrap()["outcomes"],
        json!(["assignment_error", "accepted"])
    );
    drop(db);
    let db = Ledger::open(&path).unwrap();
    for event in ["a", "b", "d"] {
        assert_eq!(db.job(root, event).unwrap().unwrap().state, "done");
    }
    assert_eq!(db.job(root, "c").unwrap().unwrap().state, "cancelled");
}
