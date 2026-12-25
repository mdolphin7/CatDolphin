use catdolphin::{Ledger, Usage};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};

#[test]
fn live_frames_follow_committed_work_and_keep_reviews_scoped() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("db");
    let mut db = Ledger::open(&path).unwrap();
    let parent = db.start("parent", None).unwrap();
    db.start("other root", None).unwrap();
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    for project in [root, other.as_path()] {
        db.enqueue(project, "example", "private", 0).unwrap();
        for now in [0, 30, 60] {
            db.tick(project, now).unwrap();
        }
    }
    let command = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_catd"));
        c.env("CATD_DB", &path)
            .current_dir(root)
            .args(["dashboard", "--project", "."]);
        c
    };
    for n in ["0", "61"] {
        assert!(
            !command()
                .args(["--frames", n])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let mut child = command()
        .args(["--json", "--frames", "2"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut next =
        || serde_json::from_str::<serde_json::Value>(&lines.next().unwrap().unwrap()).unwrap();
    let first = next();
    assert_eq!(first["ledger"]["active_children"], 0);
    assert_eq!(first["project_reviews"].as_array().unwrap().len(), 1);
    assert!(!first.to_string().contains("private"));
    let run = db.start("child", Some(parent)).unwrap();
    let second = next();
    assert_eq!(second["ledger"]["active_children"], 1);
    assert!(child.wait().unwrap().success());
    assert!(lines.next().is_none());
    db.record(
        run,
        Usage {
            call_id: "a".into(),
            model: "mock".into(),
            input: 50,
            cached: 20,
            output: 7,
            cost_microusd: None,
        },
    )
    .unwrap();
    db.record_invalid(run, "b".into(), "mock".into()).unwrap();
    let output = command().output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.find("  #3 ← #1").unwrap() < text.find("#2").unwrap());
    assert!(text.contains("50 input (20 cached) + 7 output · unpriced calls 1"));
    assert!(text.contains("missing usage · 1 (1 invalid)"));
    assert!(text.contains("example · attempt 2"));
}

fn escalate_jobs(db: &mut Ledger, root: &std::path::Path) {
    for i in 0..21 {
        db.enqueue(root, &i.to_string(), "demo", 0).unwrap();
        for now in [0, 30, 60] {
            db.tick(root, now).unwrap();
        }
    }
}

#[test]
fn dashboard_hint_retrieves_the_remaining_project_review() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("demo ledger");
    let mut db = Ledger::open(&path).unwrap();
    escalate_jobs(&mut db, root);
    let output = Command::new(env!("CARGO_BIN_EXE_catd"))
        .arg("--db")
        .arg(&path)
        .args(["dashboard", "--project"])
        .arg(root)
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("reuse the same ledger and project"));
    let hint = text
        .lines()
        .find_map(|line| line.strip_prefix("catd "))
        .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_catd"));
    for arg in hint.split_whitespace() {
        match arg {
            "DB" => command.arg(&path),
            "PROJECT" => command.arg(root),
            _ => command.arg(arg),
        };
    }
    let page = command.output().unwrap();
    assert!(page.status.success());
    let reviews: serde_json::Value = serde_json::from_slice(&page.stdout).unwrap();
    assert_eq!(reviews.as_array().unwrap().len(), 1);
    assert_eq!(reviews[0]["event_id"], "20");
}

#[test]
fn frame_limits_are_explicit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = Ledger::open(":memory:").unwrap();
    assert!(db.dashboard(root).unwrap().project_reviews.is_empty());
    escalate_jobs(&mut db, root);
    for _ in 0..500 {
        db.start("run", None).unwrap();
    }
    let frame = db.dashboard(root).unwrap();
    assert_eq!(frame.project_reviews.len(), 20);
    assert!(frame.more_reviews);
    assert_eq!(frame.ledger.active, 500);
    db.start("overflow", None).unwrap();
    assert!(db.dashboard(root).is_err());
    assert_eq!(db.status().unwrap().active, 501);
}
