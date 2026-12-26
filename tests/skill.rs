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

fn cli(
    dir: &std::path::Path,
    field: &str,
    action: &str,
    evaluation: Option<&str>,
    project: &str,
    input: &str,
) -> Option<serde_json::Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(dir)
        .env("CATD_DB", "db")
        .args(["skill", action, field, "--project", project, "--json"])
        .args(evaluation.map(|id| format!("--evaluation={id}")))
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
}

#[test]
fn cli_scores_the_documented_trial_and_requires_explicit_promotion() {
    let dir = tempfile::tempdir().unwrap();
    let run = |action: &str, input: &str| cli(dir.path(), "n", action, None, ".", input);
    let training = r#"[{"source":"n=1","line":1,"answer":"1"},{"source":"n=2","line":1,"answer":"2"},{"source":"n=3","line":1,"answer":"3"}]"#;
    run("learn", training).unwrap();
    let trial = r#"{
        "training":[{"source":"n: 4","line":1,"answer":"4"},{"source":"n: 5","line":1,"answer":"5"},{"source":"n: 6","line":1,"answer":"6"}],
        "held_out":[{"source":"n=7","line":1,"answer":"7"},{"source":"other=1\nn: 8","line":2,"answer":"8"}],
        "negative":["n: 9\nn=10","old_n: 11"]
    }"#;
    let result = run("evaluate", trial).unwrap();
    let id = result["evaluation_id"].as_str().unwrap();
    assert_eq!(id.len(), 64);
    let score = serde_json::json!({"evaluation_id":id,"separator":": ","total":4,"active_correct":3,"candidate_correct":4,"eligible":true});
    let boundary = trial.to_owned() + &" ".repeat(256 * 1024 - trial.len());
    for input in [trial, boundary.as_str()] {
        assert_eq!(run("evaluate", input).unwrap(), score);
    }
    assert!(run("evaluate", "{").is_none());
    assert!(run("evaluate", &(boundary + " ")).is_none());
    assert_eq!(run("run", "n=8").unwrap()["hit"]["answer"], "8");
    assert!(run("run", "n: 8").unwrap()["hit"].is_null());
    assert!(run("rollback", "").is_none());
    assert!(run("promote", "").is_none());
    assert!(cli(dir.path(), "n", "run", Some(id), ".", "").is_none());
    let promote = |input: &str| cli(dir.path(), "n", "promote", Some(id), ".", input);
    assert!(promote(&trial.replace("old_n", "other_n")).is_none());
    assert_eq!(promote(trial).unwrap()["promoted"], true);
    assert!(promote(trial).is_none());
    assert_eq!(run("run", "n: 9").unwrap()["hit"]["answer"], "9");
    assert_eq!(run("run", "n=9").unwrap()["hit"]["answer"], "9");
    assert!(run("run", "n=9\nn: 9").unwrap()["hit"].is_null());
    run("rollback", "").unwrap();
    assert!(run("run", "n: 9").unwrap()["hit"].is_null());
    assert_eq!(run("run", "n=9").unwrap()["hit"]["answer"], "9");
    assert!(run("rollback", "").is_none());
}

#[test]
fn cli_reloads_the_format_without_reusing_answers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("other")).unwrap();
    let invoke = |action: &str, project: &str, input: &str| {
        cli(dir.path(), "limit", action, None, project, input)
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
    assert!(invoke("rollback", ".", "").is_none());
    let changed = training.replace(" = ", ": ");
    for _ in 0..2 {
        invoke("learn", ".", &changed).unwrap();
    }
    assert!(invoke("rollback", "other", "").is_none());
    assert_eq!(
        invoke("run", ".", "limit: 4").unwrap()["hit"]["answer"],
        "4"
    );
    assert!(invoke("learn", ".", &training.replace("limit = 24", "limit = 99")).is_none());
    assert_eq!(invoke("rollback", ".", "").unwrap()["restored"], true);
    assert_eq!(
        invoke("run", ".", "limit = 4").unwrap()["hit"]["answer"],
        "4"
    );
    assert!(invoke("rollback", ".", "").is_none());
    invoke("learn", ".", &changed).unwrap();
    assert_eq!(invoke("forget", ".", "").unwrap()["deleted"], true);
    assert!(invoke("rollback", ".", "").is_none());
    assert!(invoke("run", ".", "limit = 30").is_none());
}

#[test]
fn concurrent_updates_keep_the_other_writers_rule_as_predecessor() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ledger");
    let skill = SettingSkill::new(dir.path(), "limit").unwrap();
    let mut db = Ledger::open(&db_path).unwrap();
    skill.learn(&mut db, &examples("=")).unwrap();
    let writers = [" = ", ": "].map(|sep| (Ledger::open(&db_path).unwrap(), sep));
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (mut writer, sep) in writers {
            let (barrier, skill) = (&barrier, &skill);
            scope.spawn(move || {
                barrier.wait();
                skill.learn(&mut writer, &examples(sep)).unwrap();
            });
        }
    });
    let matches = |db: &Ledger, input: &str| skill.apply(db, input).unwrap().is_some();
    let colon = matches(&db, "limit: 5");
    assert_ne!(colon, matches(&db, "limit = 5"));
    skill.rollback(&mut db).unwrap();
    assert_ne!(colon, matches(&db, "limit: 5"));
    assert_eq!(colon, matches(&db, "limit = 5"));
    assert!(skill.rollback(&mut db).is_err());
}

#[test]
fn unfinished_children_prevent_skill_promotion() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(":memory:").unwrap();
    let skill = SettingSkill::new(dir.path(), "limit").unwrap();
    skill.learn(&mut ledger, &examples("=")).unwrap();
    let parent = ledger.start("teach", None).unwrap();
    ledger.start("ask", Some(parent)).unwrap();
    assert!(matches!(
        skill.learn_for(&mut ledger, &examples(": "), Some(parent)),
        Err(catdolphin::Error::ActiveChildren(_))
    ));
    assert!(skill.apply(&ledger, "limit=4").unwrap().is_some());
    assert_eq!(ledger.status().unwrap().active, 2);
}

#[test]
fn trial_requires_improvement_without_regression_and_keeps_the_saved_rule() {
    use catdolphin::skill::Trial;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("ledger");
    let mut db = Ledger::open(&path).unwrap();
    let skill = SettingSkill::new(root, "limit").unwrap();
    let case = |sep: &str, n: &str| Example {
        source: format!("other = 1\nlimit{sep}{n}"),
        line: 2,
        answer: n.into(),
    };
    let mut trial = Trial {
        training: examples(": "),
        held_out: vec![case("=", "12"), case(": ", "13")],
        negative: vec!["old_limit = 3".into(), "limit=4\nlimit: 4".into()],
    };
    assert!(skill.evaluate(&db, &trial).is_err());
    skill.learn(&mut db, &examples("=")).unwrap();
    let score = skill.evaluate(&db, &trial).unwrap();
    assert_eq!(
        (score.active_correct, score.candidate_correct, score.total),
        (3, 4, 4)
    );
    assert!(score.eligible);
    trial.negative.pop();
    trial.held_out.push(case(" = ", "14"));
    let partial = skill.evaluate(&db, &trial).unwrap();
    assert_eq!(
        (
            partial.active_correct,
            partial.candidate_correct,
            partial.total
        ),
        (2, 3, 4)
    );
    assert!(partial.eligible);
    trial.held_out.pop();
    trial.held_out.push(case(": ", "15"));
    trial.negative.push("limit: 88".into());
    assert!(!skill.evaluate(&db, &trial).unwrap().eligible);
    trial.negative.pop();
    trial.held_out.pop();
    trial.held_out[1] = case("=", "13");
    assert!(!skill.evaluate(&db, &trial).unwrap().eligible);
    trial.held_out[0] = case(": ", "12");
    trial.held_out[1] = case(": ", "13");
    assert!(!skill.evaluate(&db, &trial).unwrap().eligible);
    trial.held_out[0].line = 1;
    assert!(skill.evaluate(&db, &trial).is_err());
    trial.held_out[0] = case("=", "12");
    trial
        .negative
        .push(trial.training[0].source.replace('\n', "\r\n"));
    assert!(skill.evaluate(&db, &trial).is_err());
    trial.negative.clear();
    assert!(skill.evaluate(&db, &trial).is_err());
    drop(db);
    let db = Ledger::open(path).unwrap();
    assert!(skill.apply(&db, "limit: 17").unwrap().is_none());
    assert_eq!(skill.apply(&db, "limit=17").unwrap().unwrap().answer, "17");
    assert!(db.events(0, 1).unwrap().is_empty());
}

#[test]
fn promotion_is_project_scoped_and_serialized_against_the_evaluated_rule() {
    use catdolphin::skill::Trial;
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let path = dir.path().join("db");
    let mut db = Ledger::open(&path).unwrap();
    let skill = SettingSkill::new(dir.path(), "limit").unwrap();
    let foreign = SettingSkill::new(&other, "limit").unwrap();
    for s in [&skill, &foreign] {
        s.learn(&mut db, &examples("=")).unwrap();
    }
    let mut trial = Trial {
        training: examples(": "),
        held_out: ["limit=8", "limit: 8", "limit = 8"]
            .map(|src| Example {
                source: src.into(),
                line: 1,
                answer: "8".into(),
            })
            .into(),
        negative: vec!["limit: 9".into()],
    };
    let rejected = skill.evaluate(&db, &trial).unwrap();
    assert!(
        skill
            .promote(&mut db, &trial, &rejected.evaluation_id)
            .is_err()
    );
    trial.negative[0] = "old_limit: 9".into();
    let id = skill.evaluate(&db, &trial).unwrap().evaluation_id;
    assert!(foreign.promote(&mut db, &trial, &id).is_err());
    let gate = std::sync::Barrier::new(2);
    let writers = [Ledger::open(&path).unwrap(), Ledger::open(&path).unwrap()];
    std::thread::scope(|scope| {
        let jobs = writers.map(|mut writer| {
            let (gate, skill, trial, id) = (&gate, &skill, &trial, &id);
            scope.spawn(move || {
                gate.wait();
                skill.promote(&mut writer, trial, id).is_ok()
            })
        });
        let [a, b] = jobs.map(|j| j.join().unwrap());
        assert_ne!(a, b);
    });
    trial.training = examples(" = ");
    let next = skill.evaluate(&db, &trial).unwrap();
    assert_eq!((next.active_correct, next.candidate_correct), (3, 4));
    skill.promote(&mut db, &trial, &next.evaluation_id).unwrap();
    for sep in ["=", ": ", " = "] {
        assert!(
            skill
                .apply(&db, &format!("limit{sep}42"))
                .unwrap()
                .is_some()
        );
    }
    skill.learn(&mut db, &examples("=")).unwrap();
    skill.rollback(&mut db).unwrap();
    assert!(skill.apply(&db, "limit = 42").unwrap().is_none());
    assert!(skill.apply(&db, "limit: 42").unwrap().is_some());
    assert!(skill.rollback(&mut db).is_err());
    assert!(foreign.apply(&db, "limit: 42").unwrap().is_none());
    assert!(db.events(0, 1).unwrap().is_empty());
}
