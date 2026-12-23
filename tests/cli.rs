use serde_json::{Value, json};
use std::process::Command;
#[test]
fn cli_round_trip_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .env("CATD_DB", "nested/test.sqlite3")
            .args(args)
            .output()
            .unwrap()
    };
    let ok = |args: &[&str]| {
        let out = invoke(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let read = |args: &[&str]| serde_json::from_str::<Value>(&ok(args)).unwrap();
    assert_eq!(read(&["start", "root", "--json"]), json!({"id":1}));
    assert!(ok(&["status"]).contains("unknown"));
    ok(&["start", "child", "--parent", "1"]);
    let invalid = invoke(&["finish", "1", "succeeded"]);
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    let record = [
        "--json",
        "record",
        "2",
        "--call-id",
        "a",
        "--model",
        "mock",
        "--input",
        "0",
        "--output",
        "0",
        "--cost-microusd",
        "0",
    ];
    assert_eq!(read(&record)["recorded"], true);
    assert_eq!(read(&record)["recorded"], false);
    let s = read(&["--json", "status"]);
    assert_eq!(s["active_children"], 1);
    assert_eq!(s["runs_without_usage"], 1);
    assert_eq!(s["totals"]["unpriced_calls"], 0);
    assert_eq!(s["totals"]["calls"], 1);
    let events = read(&["events", "--json", "--after", "2"]);
    assert_eq!(events[0]["kind"], "usage");
    assert_eq!(events[0]["run_id"], 2);
    ok(&["finish", "2", "succeeded"]);
    ok(&["finish", "1", "succeeded"]);
    assert_eq!(read(&["status", "--json"])["active"], 0);
    assert_eq!(
        read(&["--db", "another.sqlite3", "--json", "status"])["runs"],
        json!([])
    );
}
