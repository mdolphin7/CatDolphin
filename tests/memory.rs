use catdolphin::{Ledger, MemoryKey, Outcome};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn explicit_notes_survive_restarts_and_forget_is_scoped() {
    let dir = tempfile::tempdir().unwrap();
    for project in ["one", "two"] {
        fs::create_dir(dir.path().join(project)).unwrap();
    }
    let call = |action: &str, project: &str, input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .env("CATD_DB", "db")
            .args(["--json", "memory", action, "style", "--project", project])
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
        out.status
            .success()
            .then(|| String::from_utf8(out.stdout).unwrap())
    };
    assert!(call("get", "one", "").is_none());
    assert!(call("forget", "one", "").unwrap().contains("false"));
    for invalid in ["  ", "one\ntwo", &"x".repeat(257)] {
        assert!(call("put", "one", invalid).is_none());
    }
    assert!(
        call("put", "one", "private-a\r\n")
            .unwrap()
            .contains("stored")
    );
    assert!(call("get", "one/.", "").unwrap().contains("private-a"));
    assert!(call("get", "two", "").is_none());
    call("put", "two", "private-b").unwrap();
    call("put", "one", "海豚").unwrap();
    assert_eq!(call("get", "one", "").unwrap().trim(), r#"{"note":"海豚"}"#);
    assert!(call("forget", "one", "").unwrap().contains("true"));
    assert!(call("get", "one", "").is_none());
    assert!(call("get", "two", "").unwrap().contains("private-b"));
}

#[test]
fn note_migration_keeps_usage_history_and_schema_checks() {
    for legacy in [1, 2] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger");
        let key = MemoryKey::new(dir.path(), "style").unwrap();
        let mut old = Ledger::open(&path).unwrap();
        let id = old.start("sample", None).unwrap();
        if legacy == 2 {
            old.record_missing(id, "first".into(), "fixture".into())
                .unwrap();
        }
        let mut other = Ledger::open(&path).unwrap();
        other.remember(&key, "private-note").unwrap();
        old.record_missing(id, "next".into(), "fixture".into())
            .unwrap();
        old.finish(id, Outcome::Succeeded).unwrap();
        drop((old, other));
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.status().unwrap().totals.unreported_calls, legacy);
        assert_eq!(
            ledger.recall(&key).unwrap().as_deref(),
            Some("private-note")
        );
        assert!(
            !serde_json::to_string(&ledger.events(0, 100).unwrap())
                .unwrap()
                .contains("private-note")
        );
        drop(ledger);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("DROP TABLE notes")
            .unwrap();
        assert!(Ledger::open(&path).is_err());
    }
}
