use catdolphin::{
    Ledger, MemoryKey,
    skill::{Example, SettingSkill},
};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn examples(sep: &str) -> [Example; 3] {
    ["3", "11", "24"].map(|n| Example {
        source: format!("old_limit = 9\nlimit{sep}{n}"),
        line: 2,
        answer: n.into(),
    })
}

#[test]
fn validation_prevents_regression_and_namespaces_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    let mut db = Ledger::open(":memory:").unwrap();
    let note = MemoryKey::new(project, "limit").unwrap();
    db.remember(&note, "private").unwrap();
    assert!(SettingSkill::new(project, "bad key").is_err());
    let rule = SettingSkill::new(project, "limit").unwrap();
    assert!(rule.apply(&db, "limit = 3").is_err());
    for sep in ["=", ": ", " = "] {
        rule.learn(&mut db, &examples(sep)).unwrap();
    }
    let mut bad = examples("=");
    bad[2].line = 1;
    assert!(rule.learn(&mut db, &bad).is_err());
    bad[1].answer = "3".into();
    assert!(rule.learn(&mut db, &bad).is_err());
    assert!(rule.learn(&mut db, &examples(" -> ")).is_err());
    for input in [
        "limit = 20\nlimit = 4",
        "limit = 1\nlimit = text",
        "limit: 40",
        "old_limit = 42",
        "limit = 99 # changed",
        "limit = 2\n limit=3",
        "limit = 1234567",
    ] {
        assert!(rule.apply(&db, input).unwrap().is_none());
    }
    assert!(rule.apply(&db, &"x".repeat(65537)).is_err());
    let hit = rule
        .apply(&db, "old_limit = 12\r\nlimit = 25\r\n")
        .unwrap()
        .unwrap();
    assert_eq!((hit.line, hit.excerpt, hit.answer), (2, "limit = 25", "25"));
    assert!(rule.forget(&mut db).unwrap());
    assert_eq!(db.recall(&note).unwrap().as_deref(), Some("private"));
}

#[test]
fn cli_reloads_the_format_without_reusing_answers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("other")).unwrap();
    let invoke = |action: &str, project: &str, input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .env("CATD_DB", "db")
            .args(["skill", action, "limit", "--project", project, "--json"])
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
            .then(|| serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap())
    };
    let training = r#"[{"source":"limit = 3","line":1,"answer":"3"},{"source":"limit = 11","line":1,"answer":"11"},{"source":"limit = 24","line":1,"answer":"24"}]"#;
    assert!(invoke("learn", ".", "[]").is_none());
    assert_eq!(invoke("learn", ".", training).unwrap()["learned"], true);
    assert!(invoke("run", "other", "limit = 30").is_none());
    let result = invoke("run", ".", &("other\n".repeat(10) + "limit = 300")).unwrap();
    assert_eq!(
        result["hit"],
        serde_json::json!({"line":11,"excerpt":"limit = 300","answer":"300"})
    );
    assert!(invoke("run", ".", "limit: 4").unwrap()["hit"].is_null());
    assert_eq!(invoke("forget", ".", "").unwrap()["deleted"], true);
    assert!(invoke("run", ".", "limit = 30").is_none());
}
