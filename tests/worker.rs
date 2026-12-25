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
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &path)
            .args(["queue", "--project", "."])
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
