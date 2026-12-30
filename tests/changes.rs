use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", root.join("absent"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "--template=", "-q"]);
    dir
}
fn commit(r: &Path) -> String {
    git(r, &["add", "-f", "."]);
    git(
        r,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "snapshot",
        ],
    );
    git(r, &["rev-parse", "HEAD"]).trim().into()
}
fn changes(root: &Path, base: &str) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("unused"))
        .args(["changes", "--repo", "."])
        .arg(format!("--base={base}"))
        .output()
        .unwrap();
    assert!(!root.join("unused").exists());
    out
}
fn preview(root: &Path, base: &str) -> Value {
    let out = changes(root, base);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn changed_lines_are_anchored_to_both_commits() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join("policy.rs"), "const SECONDS: u32 = 15;\n").unwrap();
    fs::write(
        r.join("user code.rs"),
        "// distant\n// near\nSECONDS * 1000\n// near\n// distant\n",
    )
    .unwrap();
    fs::write(r.join("old.py"), "value = 1").unwrap();
    let base = commit(r);
    fs::rename(r.join("old.py"), r.join("new.py")).unwrap();
    fs::write(r.join("policy.rs"), "const MILLIS: u32 = 15000;\n").unwrap();
    fs::write(
        r.join("user code.rs"),
        "// distant\n// near\nMILLIS * 1000\n// near\n// distant\n",
    )
    .unwrap();
    let head = commit(r);
    fs::write(r.join("policy.rs"), "dirty").unwrap();
    fs::write(r.join("other.py"), "untracked").unwrap();
    let status = git(r, &["status", "--porcelain"]);
    let result = preview(r, &base);
    assert_eq!(result["base"], base);
    assert_eq!(result["head"], head);
    let files = result["files"].as_array().unwrap();
    assert_eq!(files.len(), 4);
    assert_eq!(files[0]["kind"], "A");
    assert_eq!(files[0]["after"][0]["text"], "value = 1");
    assert_eq!(files[1]["kind"], "D");
    assert_eq!(files[1]["before"][0]["text"], "value = 1");
    assert_eq!(files[2]["kind"], "M");
    assert_eq!(files[3]["before"].as_array().unwrap().len(), 3);
    for file in files {
        for (side, id) in [("before", &base), ("after", &head)] {
            let rows = file[side].as_array().unwrap();
            if rows.is_empty() {
                continue;
            }
            let source = git(
                r,
                &["show", &format!("{id}:{}", file["path"].as_str().unwrap())],
            );
            for row in rows {
                let line = row["line"].as_u64().unwrap() as usize;
                assert_eq!(
                    row["text"],
                    source.split_inclusive('\n').nth(line - 1).unwrap()
                );
                assert_eq!(row["changed"], file["path"] != "user code.rs" || line == 3);
            }
        }
    }
    assert_eq!(git(r, &["status", "--porcelain"]), status);
    assert_eq!(preview(r, &head)["files"], serde_json::json!([]));
}

#[test]
fn filters_non_source_inputs_and_never_invokes_diff_drivers() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join(".gitattributes"), "*.py diff=custom\n").unwrap();
    fs::write(r.join("src.py"), "old\n").unwrap();
    let base = commit(r);
    for path in [
        ".hidden.py",
        ".secret/any.rs",
        "tests/a.py",
        "test_x.py",
        "a_test.go",
        "foo.spec.ts",
        "UnitTest.java",
        "private.py",
        "holdout/check.py",
        "independent/task.rs",
        "ignore.txt",
    ] {
        let f = r.join(path);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, "OMIT").unwrap();
    }
    fs::write(r.join("binary.py"), b"OMIT\x00").unwrap();
    fs::write(r.join("other.rs"), b"OMIT\xff").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("OMIT", r.join("link.py")).unwrap();
    fs::write(r.join("src.py"), "@@ -1,5 +2,2 @@\n+++ marker\n").unwrap();
    commit(r);
    for key in [
        "diff.external",
        "diff.custom.textconv",
        "diff.custom.command",
    ] {
        git(r, &["config", key, "echo OMIT > driver-ran"]);
    }
    let result = preview(r, &base);
    assert_eq!(result["files"].as_array().unwrap().len(), 1);
    assert_eq!(result["files"][0]["after"][1]["text"], "+++ marker\n");
    assert!(!result.to_string().contains("OMIT"));
    assert!(!r.join("driver-ran").exists());
}

#[test]
fn invalid_revisions_and_budgets_publish_nothing() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join("app.py"), "original\n").unwrap();
    let base = commit(r);
    let blob = git(r, &["rev-parse", "HEAD:app.py"]);
    git(
        r,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "tag",
            "-am",
            "fixture",
            "sample",
        ],
    );
    let tag = git(r, &["rev-parse", "sample"]);
    for id in [
        "HEAD",
        "--help",
        &base[..12],
        &base.to_uppercase(),
        blob.trim(),
        tag.trim(),
        &"f".repeat(base.len()),
    ] {
        let out = changes(r, id);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    for data in ["x".repeat(481), "x\n".repeat(513), "y".repeat(65537)] {
        fs::write(r.join("app.py"), data).unwrap();
        commit(r);
        let out = changes(r, &base);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    fs::write(r.join("app.py"), "original\n").unwrap();
    for i in 0..17 {
        fs::write(r.join(format!("m{i}.rs")), "new\n").unwrap();
    }
    commit(r);
    let out = changes(r, &base);
    assert!(!out.status.success() && out.stdout.is_empty());
}

#[test]
fn line_endings_empty_files_and_repeated_context_are_exact() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join("lines.ts"), "first\nsame\nsecond\nsame\nlast").unwrap();
    let base = commit(r);
    fs::write(r.join("empty.ts"), "").unwrap();
    fs::write(
        r.join("lines.ts"),
        "first\nsame\ninserted\nsecond\nsame\nlast\n",
    )
    .unwrap();
    commit(r);
    let result = preview(r, &base);
    let file = &result["files"][1];
    assert_eq!(result["files"][0]["kind"], "A");
    assert_eq!(result["files"][0]["after"], serde_json::json!([]));
    assert_eq!(file["before"][1]["text"], "last");
    assert_eq!(file["after"][1]["text"], "inserted\n");
    assert_eq!(file["after"][4]["text"], "last\n");
    assert_eq!(file["after"][4]["changed"], true);
}

#[test]
fn refuses_an_encoded_receipt_over_budget() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join("data.go"), "before\n").unwrap();
    let base = commit(r);
    fs::write(
        r.join("data.go"),
        format!("{}\n", "a".repeat(100)).repeat(500),
    )
    .unwrap();
    commit(r);
    let out = changes(r, &base);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("preview too large"));
}

#[test]
fn change_questions_require_two_explicit_pins() {
    let dir = repo();
    let r = dir.path();
    fs::write(r.join("app.py"), "first\n").unwrap();
    let base = commit(r);
    fs::write(r.join("app.py"), "second\n").unwrap();
    let head = commit(r);
    let ask = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(r)
            .env("CATD_DB", r.join("ledger"))
            .args([
                "ask",
                "what changed?",
                "--repo",
                ".",
                "--model",
                "fixture",
                "--port",
                "1",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    for args in [
        vec!["--changes-since", &base],
        vec!["--expect-head", &head],
        vec![
            "--changes-since",
            &base,
            "--expect-head",
            &head,
            "--callers",
        ],
        vec![
            "--changes-since",
            &base,
            "--expect-head",
            &head,
            "--focus",
            "second",
        ],
    ] {
        let out = ask(&args);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(!r.join("ledger").exists());
    }
    let stale = ask(&["--changes-since", &base, "--expect-head", &base]);
    assert!(!stale.status.success() && stale.stdout.is_empty());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("HEAD differs"));
    let db = catdolphin::Ledger::open(r.join("ledger")).unwrap();
    assert!(db.status().unwrap().runs.is_empty());
}

#[test]
fn constant_rules_detect_drift_and_report_only_the_selected_settings() {
    let dir = repo();
    let root = dir.path();
    fs::write(root.join("server.py"), "LIMIT = 16\nPRIVATE = 123456\n").unwrap();
    fs::write(
        root.join("app.ts"),
        "export const jobs = 16;\nexport const min = 2;\n",
    )
    .unwrap();
    let first = commit(root);
    let run = |base: &str| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", "unused")
            .args([
                "check-constants",
                "--repo",
                ".",
                "--lookup-head",
                base,
                "--rule",
                "jobs:le:LIMIT",
                "--rule",
                "min:lt:jobs",
            ])
            .output()
            .unwrap()
    };
    fs::write(root.join("server.py"), "LIMIT = 8\n").unwrap();
    let out = run(&first);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains("PRIVATE"));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["satisfied"], 2);
    assert_eq!(report["settings"]["LIMIT"]["value"], 16);
    let second = commit(root);
    let stale = run(&first);
    assert!(!stale.status.success() && stale.stdout.is_empty());
    let out = run(&second);
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["violated"], 1);
    assert_eq!(report["satisfied"], 1);
    fs::write(root.join("server.py"), "LIMIT = 4 + 4\n").unwrap();
    let out = run(&commit(root));
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["unknown"], 1);
    assert_eq!(report["satisfied"], 1);
    assert!(!root.join("unused").exists());
}

#[test]
fn rule_history_separates_swapped_violations_and_unknowns() {
    let dir = repo();
    let root = dir.path();
    fs::write(root.join("limits.py"), "LIMIT = 10\nOTHER = 120\n").unwrap();
    let client = root.join("client.ts");
    fs::write(&client, "export const a = 5;\nexport const b = 15;\n").unwrap();
    let base = commit(root);
    fs::write(&client, "export const a = 15;\nexport const b = 5;\n").unwrap();
    let tip = commit(root);
    let run = |since: &str| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", "unused")
            .args([
                "check-constants",
                "--repo",
                ".",
                "--lookup-head",
                &tip,
                "--since",
                since,
            ])
            .args([
                "--rule",
                "a:lt:LIMIT",
                "--rule",
                "b:lt:LIMIT",
                "--rule",
                "a:eq:LIMIT",
                "--rule",
                "LIMIT:eq:MISSING",
                "--rule",
                "a:le:OTHER",
            ])
            .output()
            .unwrap()
    };
    let out = run(&base);
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        report["counts"],
        serde_json::json!({"introduced":1,"resolved":1,"persistent":1,"unknown":1,"stable":1})
    );
    assert_eq!(report["changed"], serde_json::json!(["a", "b"]));
    assert_eq!(report["results"][0]["transition"], "introduced");
    assert_eq!(report["results"][1]["transition"], "resolved");
    for invalid in [&tip[..], "HEAD^", &base[..12]] {
        let out = run(invalid);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    assert!(!root.join("unused").exists());
}

#[test]
fn checkpoints_distinguish_current_compliance_from_sampled_history() {
    let dir = repo();
    let root = dir.path();
    let pins = ["8", "12", "10"].map(|jobs| {
        fs::write(
            root.join("limits.py"),
            format!("LIMIT = 10\nJOBS = {jobs}\n"),
        )
        .unwrap();
        commit(root)
    });
    let run = |checkpoint: &str| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", "unused")
            .args([
                "check-constants",
                "--repo",
                ".",
                "--lookup-head",
                &pins[2],
                "--since",
                &pins[0],
                "--checkpoint",
                checkpoint,
                "--rule",
                "JOBS:le:LIMIT",
            ])
            .output()
            .unwrap()
    };
    let out = run(&pins[1]);
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["head_passed"], true);
    assert_eq!(report["passed"], false);
    assert_eq!(
        report["results"][0]["transitions"],
        serde_json::json!(["introduced", "resolved"])
    );
    assert_eq!(report["samples"][1]["settings"]["JOBS"]["value"], 12);
    let duplicate = run(&pins[0]);
    assert!(!duplicate.status.success() && duplicate.stdout.is_empty());
    assert!(!root.join("unused").exists());
}

fn review_chat(root: &Path, db: &Path, base: &str, head: &str, json: bool, input: &[u8]) -> Output {
    use std::{io::Write, process::Stdio};
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
    cmd.env("CATD_DB", db).current_dir(root).args([
        "chat",
        "--repo",
        ".",
        "--model",
        "fixture",
        "--port",
        "1",
        "--changes-since",
        base,
        "--expect-head",
        head,
    ]);
    if json {
        cmd.arg("--json");
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn chat_diff_is_pinned_and_local_without_a_model() {
    let dir = repo();
    let root = dir.path();
    let ledger = tempfile::tempdir().unwrap();
    let db = ledger.path().join("ledger");
    fs::write(root.join("old.py"), "before = 1\n").unwrap();
    fs::write(root.join("client.py"), "MAX_WAIT = 30\nMAX_WAIT_MS = 100\n").unwrap();
    fs::write(
        root.join("test_client.py"),
        format!("MAX_WAIT = 999\nMAX_WAIT = {}", "9".repeat(600)),
    )
    .unwrap();
    let base = commit(root);
    fs::remove_file(root.join("old.py")).unwrap();
    fs::write(root.join("new.py"), "after = 2\n").unwrap();
    let head = commit(root);
    fs::write(root.join("client.py"), "MAX_WAIT = 7\n").unwrap();
    let invoke = |json, input: &[u8]| review_chat(root, &db, &base, &head, json, input);
    let out = invoke(false, b"/diff\n/quit\n");
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("before changed old.py:1") && text.contains("after changed new.py:1"));
    let out = invoke(true, b"/diff\n/quit\n");
    assert!(out.status.success());
    assert_eq!(out.stdout, changes(root, &base).stdout);
    let filtered = invoke(false, b"/diff before\n");
    assert!(filtered.status.success());
    let text = String::from_utf8(filtered.stdout).unwrap();
    assert!(text.contains("full diff.\n[2] before changed old.py:1") && !text.contains("new.py"));
    let added = invoke(true, b"/diff after\n");
    let view: Value = serde_json::from_slice(&added.stdout).unwrap();
    assert_eq!(view["matches"][0]["index"], 1);
    assert_eq!(view["matches"][0]["revision"], head);
    assert_eq!(view["matches"][0]["path"], "new.py");
    let invalid = invoke(false, b"/diff bad input\n");
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    let out = invoke(false, b"/lookup MAX_WAIT\n");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("Local matches for MAX_WAIT at {head}: 1\n  client.py:1 | \"MAX_WAIT = 30\"\n")
    );
    let out = invoke(true, b"/lookup MAX_WAIT\n");
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["matches"].as_array().unwrap().len(), 1);
    assert_eq!(result["matches"][0]["cited"], false);
    let invalid = invoke(false, b"/lookup MAX_WAIT other\n");
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert!(
        catdolphin::Ledger::open(db)
            .unwrap()
            .status()
            .unwrap()
            .runs
            .is_empty()
    );
}

#[test]
fn reviewed_tasks_list_and_locate_only_the_pinned_public_link() {
    use serde_json::json;
    use std::{io::Write, process::Stdio};
    let dir = repo();
    let root = dir.path();
    fs::write(root.join("units.py"), "def fee(n):\n    return n+1\n").unwrap();
    let suite = "from units import fee\nassert fee(2) == 4\n";
    fs::write(root.join("test_units.py"), suite).unwrap();
    let base = commit(root);
    let task = json!({"name":"shipping", "symbol":"fee", "goal":"hidden goal",
        "file":"units.py", "test":"test_units.py", "holdout":"hidden.py"});
    let mut plan = json!({"base":base,"root":root.canonicalize().unwrap(),"tasks":[task]});
    let run = |plan: &Value, args: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("unused"))
            .args(["list-tasks", "--repo", "."])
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
            .write_all(plan.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!root.join("unused").exists());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("hidden"));
        if out.status.success() {
            Some(serde_json::from_slice::<Value>(&out.stdout).unwrap())
        } else {
            assert!(out.stdout.is_empty());
            None
        }
    };
    let locate = &["--locate", "shipping"];
    assert_eq!(
        run(&plan, &[]).unwrap(),
        json!({"base":base,"integration":null,"tasks":[{"name":"shipping","symbol":"fee"}]})
    );
    fs::write(root.join("units.py"), "dirty").unwrap();
    assert_eq!(
        run(&plan, locate).unwrap(),
        json!({"base":base,"name":"shipping","symbol":"fee","integration":null,
        "candidate":{"file":"units.py","definition_line":1,"test":"test_units.py","import_line":1,"assertion_line":2}})
    );
    assert!(run(&plan, &["--locate", "fee"]).is_none());
    fs::write(root.join("units.py"), "def fee(n):\n    return n+1\n").unwrap();
    fs::write(root.join("test_extra.py"), suite).unwrap();
    let next = commit(root);
    assert!(run(&plan, &[]).is_none());
    plan["base"] = json!(next);
    assert!(run(&plan, locate).is_none());
    plan["tasks"][0]["holdout"] = json!("units.py");
    assert!(run(&plan, &[]).is_none());
}

#[test]
fn selected_key_links_are_local_and_revision_bound() {
    let dir = repo();
    let root = dir.path();
    let ledger = tempfile::tempdir().unwrap();
    let db = ledger.path().join("ledger");
    let snapshot = |a: &str, b: &str, c: &str, d: &str| {
        fs::write(
            root.join("a.py"),
            format!("def send(x):\n    return {{'{a}': x}}\n"),
        )
        .unwrap();
        fs::write(
            root.join("b.py"),
            format!("def map(x):\n    return {{'{c}': x['{b}']}}\n"),
        )
        .unwrap();
        fs::write(
            root.join("c.py"),
            format!("def read(x):\n    return x['{d}']\n"),
        )
        .unwrap();
        commit(root)
    };
    let base = snapshot("alpha", "alpha", "beta", "beta");
    let head = snapshot("route", "region", "label", "name");
    fs::write(root.join("a.py"), "dirty").unwrap();
    let invoke = |selection: &str, json| {
        review_chat(
            root,
            &db,
            &base,
            &head,
            json,
            format!("/keys {selection}\n").as_bytes(),
        )
    };
    let selection = "2,4,6,8,10,12";
    let out = invoke(selection, true);
    assert!(out.status.success());
    let view: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(view["base"], base);
    assert_eq!(view["head"], head);
    assert_eq!(view["evidence"].as_array().unwrap().len(), 6);
    assert_eq!(
        view["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["equal"].as_bool().unwrap())
            .collect::<Vec<_>>(),
        [true, true, false, false]
    );
    let text = String::from_utf8(invoke(selection, false).stdout).unwrap();
    for (index, side, path, expression) in [
        (2, "before", "a.py", "{'alpha': x}"),
        (4, "after", "a.py", "{'route': x}"),
        (6, "before", "b.py", "{'beta': x['alpha']}"),
        (8, "after", "b.py", "{'label': x['region']}"),
        (10, "before", "c.py", "x['beta']"),
        (12, "after", "c.py", "x['name']"),
    ] {
        let line = format!("[{index}] {side} {path}:2 | \"    return {expression}\\n\"");
        assert!(text.lines().any(|row| row == line), "missing {line}");
    }
    assert!(text.contains("after [4] route != [8] region"));
    assert!(text.contains("after [8] label != [12] name"));
    for invalid in [
        "2,4",
        "2,4,6,8,10",
        "1,4,10,12",
        "4,2,10,12",
        "2,8,10,12",
        "2,4,6,8",
        "2,4,2,4",
    ] {
        let bad = invoke(invalid, true);
        assert!(!bad.status.success() && bad.stdout.is_empty(), "{invalid}");
    }
    assert!(
        catdolphin::Ledger::open(db)
            .unwrap()
            .status()
            .unwrap()
            .runs
            .is_empty()
    );
}
