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
    assert_eq!(read(&["status", "--at", "3", "--json"]), s);
    assert_eq!(
        read(&["--db", "another.sqlite3", "--json", "status"])["runs"],
        json!([])
    );
}

#[test]
fn text_output_distinguishes_prices_and_retries() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .env("CATD_DB", dir.path().join("usage.sqlite3"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["start", "report"]);
    let call = [
        "record",
        "1",
        "--model",
        "fixture",
        "--input",
        "9",
        "--cached",
        "7",
        "--output",
        "2",
        "--call-id",
    ];
    let priced = [call.as_slice(), &["first", "--cost-microusd", "1000025"]].concat();
    assert!(run(&priced).contains("Usage recorded"));
    assert!(run(&priced).contains("Already recorded"));
    run(&[call.as_slice(), &["second"]].concat());
    let status = run(&["status"]);
    assert!(status.contains("18 input (14 cached)"));
    assert!(status.contains("$1.000025 USD"));
    assert!(status.contains("1 unpriced"));
    assert!(run(&["events", "--after", "2"]).contains("second"));
}

#[test]
fn known_usage_gaps_are_counted_once_per_run() {
    use catdolphin::{Ledger, Outcome};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger");
    let mut ledger = Ledger::open(&db).unwrap();
    for missing in [Some(1), Some(2), Some(0), None] {
        let id = ledger.start("fixture", None).unwrap();
        ledger
            .finish_with_usage_gaps(id, Outcome::Cancelled, missing)
            .unwrap();
    }
    drop(ledger);
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .env("CATD_DB", &db)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let status = run(&["status"]);
    assert!(status.contains("Usage unavailable for 3 additional response(s)"));
    let events: Value = serde_json::from_str(&run(&["events", "--json"])).unwrap();
    assert_eq!(events[5]["unreported_calls"], 0);
    assert!(events[7].get("unreported_calls").is_none());
}

#[test]
fn rejected_sqlite_uris_leave_sources_and_directories_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input");
    std::fs::write(&source, b"").unwrap();
    for (uri, from_env) in [
        ("file:input", false),
        ("file:%69nput?mode=rwc", true),
        ("file:sub/db", false),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
        cmd.current_dir(dir.path());
        if from_env {
            cmd.env("CATD_DB", uri);
        } else {
            cmd.args(["--db", uri]);
        }
        let out = cmd
            .args(["ask", "read", "--file", "input", "--model", "fixture"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("SQLite URI"));
        assert_eq!(std::fs::metadata(&source).unwrap().len(), 0);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    assert!(catdolphin::Ledger::open(format!("file:{}", source.display())).is_err());
    assert_eq!(std::fs::metadata(source).unwrap().len(), 0);
}

#[test]
fn parse_diagnostics_distinguish_subcommands_from_option_values() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("errors.log");
    for (args, expect_error) in [
        (vec!["events", "--limit"], true),
        (
            vec!["--db", "ask", "--json", "events", "--limit", "bad"],
            true,
        ),
        (
            vec![
                "--db",
                "events",
                "ask",
                "read",
                "--file",
                "errors.log",
                "--propose",
                "--verbatim",
            ],
            false,
        ),
        (vec!["--unknown", "ask"], false),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .args(args)
            .stderr(std::fs::File::create(&log).unwrap())
            .output()
            .unwrap();
        assert!(!result.status.success());
        let text = std::fs::read_to_string(&log).unwrap();
        if expect_error {
            assert!(text.contains("--limit"), "{text}");
        } else {
            assert!(text.is_empty(), "{text}");
        }
    }
}
