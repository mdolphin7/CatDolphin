use catdolphin::{Ledger, Status};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

fn reply(action: Value) -> String {
    json!({"choices":[{"message":{"content":action.to_string()}}],"usage":{"prompt_tokens":21,"completion_tokens":4,"prompt_tokens_details":{"cached_tokens":7}}}).to_string()
}

fn accept(listener: &TcpListener) -> std::net::TcpStream {
    // A repair may run sandboxed baseline checks before requesting a reply.
    let start = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_secs(30) =>
            {
                thread::sleep(Duration::from_millis(5))
            }
            Err(e) => panic!("missing model request: {e}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
}

fn serve(
    replies: Vec<String>,
    path: std::path::PathBuf,
    changed: Option<&'static str>,
) -> (u16, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let mut stream = accept(&listener);
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut size = None;
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    size = Some(n.trim().parse::<usize>().unwrap())
                }
            }
            let mut data = vec![0; size.unwrap()];
            reader.read_exact(&mut data).unwrap();
            requests.push(serde_json::from_slice::<Value>(&data).unwrap());
            if requests.len() == 2
                && let Some(contents) = changed
            {
                fs::write(&path, contents).unwrap();
            }
            if let Some(frame) = reply.strip_prefix("stall-after:") {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{frame}").unwrap();
                stream.flush().unwrap();
                thread::sleep(Duration::from_millis(1250));
                continue;
            }
            if reply == "stall" {
                thread::sleep(Duration::from_millis(1250));
                continue;
            }
            let status = if reply == "redirect" {
                "302 Found\r\nLocation: http://127.0.0.1:1/"
            } else {
                "200 OK"
            };
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",reply.len(),reply).unwrap();
        }
        requests
    });
    (port, server)
}

// Each fixture runs a real CLI process against an ephemeral loopback listener.
fn simulate(file: &str, replies: Vec<String>, args: &[&str]) -> (Output, Status, Vec<Value>) {
    simulate_change(file, replies, args, None)
}

fn simulate_change(
    file: &str,
    replies: Vec<String>,
    args: &[&str],
    changed: Option<&'static str>,
) -> (Output, Status, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    let db = dir.path().join("ledger");
    fs::write(dir.path().join("note.txt"), file).unwrap();
    let (port, server) = serve(replies, path, changed);
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(dir.path())
        .env("CATD_DB", &db)
        .args([
            "ask",
            "What is the limit?",
            "--file",
            "note.txt",
            "--model",
            "fixture",
            "--port",
            &port.to_string(),
        ])
        .args(args)
        .output()
        .unwrap();
    let requests = server.join().unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("note.txt")).unwrap(),
        changed.unwrap_or(file)
    );
    (out, Ledger::open(db).unwrap().status().unwrap(), requests)
}
#[test]
fn evidence_is_copied_from_observed_source_only() {
    let file = "private unrelated text\nlimit = 42\n";
    let (out, s, requests) = simulate(
        file,
        vec![
            reply(json!({"action":"find","needle":"limit ="})),
            reply(json!({"action":"answer","text":"42","lines":[2]})),
        ],
        &["--json"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        answer["evidence"],
        json!([{"line":2,"excerpt":"limit = 42"}])
    );
    assert_eq!(answer["steps"], 2);
    assert_eq!(answer["unreported_calls"], 0);
    assert!(!requests[0].to_string().contains("limit = 42"));
    assert!(!requests[1].to_string().contains("private unrelated text"));
    assert!(requests[1].to_string().contains("limit = 42"));
    assert_eq!(
        (
            s.totals.calls,
            s.totals.input,
            s.totals.cached,
            s.totals.output
        ),
        (2, 42, 14, 8)
    );
    assert_eq!(s.runs[0].state, "succeeded");
}
#[test]
fn no_unseen_line_or_unapproved_action() {
    for action in [
        json!({"action":"answer","text":"unsourced","lines":[1]}),
        json!({"action":"read","start":1,"path":"other"}),
        json!({"action":"read","start":0}),
        json!({"action":"find","needle":" "}),
        json!({"action":"write"}),
    ] {
        let (out, s, _) = simulate("a", vec![reply(action)], &[]);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert_eq!(s.runs[0].state, "failed");
        assert_eq!(s.totals.calls, 1);
    }
}
#[test]
fn budgets_and_protocol_errors_close_the_run() {
    for (body, expected) in [
        (reply(json!({"action":"read","start":1})), "step budget"),
        ("redirect".into(), "HTTP 302"),
        ("stall".into(), "time budget"),
        ("x".repeat(65537), "too large"),
        ("private error".into(), "invalid completion"),
    ] {
        let (out, s, _) = simulate(
            "hello",
            vec![body],
            &["--max-steps", "1", "--timeout-secs", "1"],
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(expected), "{err}");
        assert_eq!(s.totals.calls + s.totals.unreported_calls, 1);
        assert_eq!(
            s.totals.unreported_calls,
            u64::from(expected != "step budget")
        );
        assert!(!err.contains("private error"));
        assert!(!out.status.success());
        assert_eq!(s.active, 0);
        assert_eq!(s.runs[0].state, "failed");
    }
}
#[test]
fn missing_usage_and_text_controls() {
    let mut first: Value =
        serde_json::from_str(&reply(json!({"action":"read","start":1}))).unwrap();
    first["usage"] = Value::Null;
    let (out, s, _) = simulate(
        "a\tb",
        vec![
            first.to_string(),
            reply(json!({"action":"answer","text":"a\nb","lines":[1]})),
        ],
        &[],
    );
    assert!(out.status.success());
    assert_eq!(s.totals.calls, 1);
    assert_eq!(s.totals.unreported_calls, 1);
    assert_eq!(s.runs[0].usage.unreported_calls, 1);
    assert_eq!(s.totals.unpriced_calls, 1);
    assert_eq!(s.totals.input, 21);
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "a b\nL1  a b\n");
}
#[test]
fn invalid_source_never_opens_a_run() {
    for value in [String::new(), "x".repeat(262145)] {
        let (out, s, _) = simulate(&value, vec![], &[]);
        assert!(!out.status.success());
        assert!(s.runs.is_empty());
    }
}

#[test]
fn malformed_choice_preserves_reported_cost_inputs() {
    let body = json!({"choices":[{"message":{"content":null}}],"usage":{"prompt_tokens":123,"completion_tokens":4}});
    let (out, s, _) = simulate("a", vec![body.to_string()], &[]);
    assert!(!out.status.success());
    assert_eq!(s.totals.input, 123);
    assert_eq!(s.runs[0].state, "failed");
}

#[test]
fn long_unicode_lines_keep_the_search_match_and_excerpts_are_bounded() {
    let file = format!("{}needle{}", "猫".repeat(900), "🐬".repeat(900));
    let (out, _, _) = simulate(
        &file,
        vec![
            reply(json!({"action":"find","needle":"needle"})),
            reply(json!({"action":"answer","text":"match","lines":[1]})),
        ],
        &["--json"],
    );
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    let excerpt = answer["evidence"][0]["excerpt"].as_str().unwrap();
    assert_eq!(excerpt.chars().count(), 512);
    assert!(excerpt.starts_with("needle"));
}

#[test]
fn read_does_not_disclose_a_ninth_line() {
    let (out, _, requests) = simulate(
        "a\nb\nc\nd\ne\nf\ng\nh\nPRIVATE",
        vec![
            reply(json!({"action":"read","start":1})),
            reply(json!({"action":"answer","text":"guess","lines":[9]})),
        ],
        &[],
    );
    assert!(!out.status.success());
    assert!(!requests[1].to_string().contains("PRIVATE"));
}

#[cfg(unix)]
#[test]
fn interrupt_in_flight_marks_the_run_cancelled() {
    interrupt_lookup(false);
}

#[cfg(unix)]
#[test]
fn interrupt_teaching_cancels_both_runs() {
    interrupt_lookup(true);
}

#[cfg(unix)]
fn interrupt_lookup(teach: bool) {
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger");
    fs::write(dir.path().join("note.txt"), "sample").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_catd"));
    if teach {
        command
            .args(["teach", "limit", "--project", "."])
            .stdin(Stdio::piped());
    } else {
        command.args([
            "ask",
            "question",
            "--file",
            "note.txt",
            "--timeout-secs",
            "5",
        ]);
    }
    let mut child = command
        .current_dir(dir.path())
        .env("CATD_DB", &db)
        .args(["--model", "fixture", "--port", &port])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if teach {
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &["limit = 1", "limit = 2", "limit = 3"],
        )
        .unwrap();
    }
    // Keep the connection open and interrupt only after the model request starts.
    let mut stream = accept(&listener);
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut method = [0; 4];
    stream.read_exact(&mut method).unwrap();
    assert_eq!(&method, b"POST");
    assert!(
        Command::new("kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("interrupted"));
    let status = Ledger::open(db).unwrap().status().unwrap();
    assert_eq!(status.active, 0);
    assert_eq!(status.runs.len(), if teach { 2 } else { 1 });
    assert!(status.runs.iter().all(|r| r.state == "cancelled"));
    assert_eq!(status.totals.calls, 0);
    assert_eq!(status.totals.unreported_calls, 1);
    assert_eq!(status.runs.last().unwrap().usage.unreported_calls, 1);
}

#[test]
fn incomplete_choices_cannot_finish_a_run_even_with_valid_json() {
    let mut read: Value = serde_json::from_str(&reply(json!({"action":"read","start":1}))).unwrap();
    read["choices"][0]["finish_reason"] = json!("stop");
    let mut answer: Value =
        serde_json::from_str(&reply(json!({"action":"answer","text":"42","lines":[1]}))).unwrap();
    for reason in [json!("length"), json!("content_filter"), Value::Null] {
        answer["choices"][0]["finish_reason"] = reason;
        let (out, status, _) = simulate(
            "limit = 42",
            vec![read.to_string(), answer.to_string()],
            &["--json"],
        );
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("incomplete model choice"));
        assert_eq!(status.totals.calls, 2);
        assert_eq!(status.runs[0].state, "failed");
    }
}

#[test]
fn failed_action_keeps_missing_usage_after_reopening() {
    let body = json!({"choices":[{"message":{"content":"invalid"}}]});
    let (out, status, _) = simulate("sample", vec![body.to_string()], &[]);
    assert!(!out.status.success());
    assert_eq!(status.runs[0].state, "failed");
    assert_eq!(status.runs_without_usage, 1);
    assert_eq!(status.totals.unreported_calls, 1);
    assert_eq!(status.totals.calls, 0);
    assert_eq!(status.totals.unpriced_calls, 0);
}

#[test]
fn partial_usage_does_not_discard_a_valid_answer_or_invent_zero_counts() {
    let mut read: Value = serde_json::from_str(&reply(json!({"action":"read","start":1}))).unwrap();
    read["usage"] = json!({"prompt_tokens":0,"completion_tokens":0});
    let mut answer: Value =
        serde_json::from_str(&reply(json!({"action":"answer","text":"42","lines":[1]}))).unwrap();
    for partial in [
        json!({}),
        json!({"prompt_tokens":21}),
        json!({"completion_tokens":4,"prompt_tokens":null}),
    ] {
        answer["usage"] = partial;
        let (out, status, _) = simulate(
            "limit = 42",
            vec![read.to_string(), answer.to_string()],
            &["--json"],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(result["unreported_calls"], 1);
        assert_eq!(status.totals.unreported_calls, 1);
        assert_eq!(status.totals.calls, 1);
        assert_eq!((status.totals.input, status.totals.output), (0, 0));
    }
}

fn stream_reply(action: Value, reason: &str) -> String {
    let mut body = String::new();
    let text = action.to_string();
    for piece in [&text[..1], &text[1..]] {
        let frame = json!({"choices":[{"index":0,"delta":{"content":piece},"finish_reason":null}]});
        body.push_str(&format!("data: {frame}\n\n"));
    }
    let stop = json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]});
    let usage = json!({"choices":[],"usage":{"prompt_tokens":9,"completion_tokens":4}});
    format!("{body}data: {stop}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
}

#[test]
fn streaming_tools_use_one_budget_across_turns() {
    let replies = vec![
        stream_reply(json!({"action":"read","start":1}), "stop"),
        stream_reply(json!({"action":"answer","text":"猫","lines":[1]}), "stop"),
    ];
    let (out, s, requests) = simulate(
        "猫",
        replies,
        &["--json", "--stream", "--max-output-tokens", "8"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["text"], "猫");
    assert_eq!(requests[0]["stream_options"]["include_usage"], true);
    assert_eq!(requests[0]["stream"], true);
    assert_eq!(requests[0]["max_tokens"], 8);
    assert_eq!(requests[1]["max_tokens"], 4);
    assert_eq!(
        (s.totals.calls, s.totals.input, s.totals.output),
        (2, 18, 8)
    );
}

#[test]
fn late_stream_error_keeps_decoded_usage_without_dispatching_an_action() {
    let stream = stream_reply(json!({"action":"read","start":1}), "stop");
    for suffix in [
        "data: broken\n\n",
        "data: {\"choices\":[{\"index\":1}]}\n\n",
    ] {
        let (out, status, requests) = simulate(
            "sample",
            vec![stream.replace("data: [DONE]\n\n", suffix)],
            &["--stream"],
        );
        assert!(!out.status.success() && out.stdout.is_empty());
        assert_eq!(requests.len(), 1);
        assert_eq!(status.runs[0].state, "failed");
        let u = status.totals;
        assert_eq!(
            (u.calls, u.input, u.output, u.unreported_calls),
            (1, 9, 4, 0)
        );
    }
    let (out, status, _) = simulate("sample", vec!["data: broken\n\n".into()], &["--stream"]);
    assert!(!out.status.success());
    assert_eq!(
        (status.totals.calls, status.totals.unreported_calls),
        (0, 1)
    );
}

#[test]
fn streaming_rejects_truncation_and_ambiguous_frames() {
    let action = json!({"action":"read","start":1});
    let stream = stream_reply(action.clone(), "stop");
    for (body, err) in [
        (stream.replace("data: [DONE]\n\n", ""), "stream ended"),
        (stream_reply(action, "length"), "incomplete model choice"),
        (
            stream.replace("\"index\":0", "\"index\":1"),
            "unexpected stream choice",
        ),
        (
            stream.replace(
                "data: [DONE]",
                "data: {\"choices\":[],\"usage\":{}}\n\ndata: [DONE]",
            ),
            "invalid provider usage",
        ),
        (
            stream.replace(
                "data: [DONE]",
                "data: {\"choices\":[],\"usage\":{}}\n\ndata: broken",
            ),
            "invalid provider usage",
        ),
        (
            "data: private-error\n\n".to_string(),
            "invalid stream event",
        ),
    ] {
        let (out, s, _) = simulate("sample", vec![body], &["--stream", "--max-steps", "1"]);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(err),
            "{:?}",
            out.stderr
        );
        assert_eq!(s.runs[0].state, "failed");
        if err == "invalid provider usage" {
            assert_eq!(s.totals.invalid_calls, 1);
            assert_eq!(s.totals.unreported_calls, 1);
            assert_eq!((s.totals.calls, s.totals.input, s.totals.output), (0, 0, 0));
        }
        if err == "incomplete model choice" || err == "stream ended" {
            assert_eq!(s.totals.output, 4);
        }
    }
}

#[test]
fn budget_exhaustion_never_dispatches_another_call() {
    let read = reply(json!({"action":"read","start":1}));
    let mut missing: Value = serde_json::from_str(&read).unwrap();
    missing["usage"] = Value::Null;
    for (body, cap, err, used) in [
        (read.clone(), "4", "budget exhausted", 4),
        (read, "3", "exceeded requested", 4),
        (missing.to_string(), "200", "budget exhausted", 0),
    ] {
        let (out, s, requests) = simulate("file", vec![body], &["--max-output-tokens", cap]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains(err));
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["stream"], false);
        assert!(requests[0].get("stream_options").is_none());
        assert_eq!(s.totals.output, used);
        assert_eq!(s.totals.calls + s.totals.unreported_calls, 1);
        assert_eq!(s.runs[0].state, "failed");
    }
}

fn propose(start: usize, end: usize, lines: &[&str]) -> String {
    reply(
        json!({"action":"replace","start":start,"end":end,"replacement":lines,"text":"Update limit"}),
    )
}

#[test]
fn proposals_use_exact_original_lines_and_never_write() {
    let replies = vec![
        reply(json!({"action":"read","start":2})),
        propose(2, 3, &["limit = 42"]),
    ];
    let file = "header\r\nlimit = 40\r\n\r\nend";
    let (out, s, _) = simulate(file, replies.clone(), &["--propose", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        result["evidence"],
        json!([{"line":2,"excerpt":"limit = 40"},{"line":3,"excerpt":""}])
    );
    assert_eq!(result["replacement"], json!(["limit = 42"]));
    assert_eq!(s.runs[0].label, "propose");
    let (out, _, _) = simulate(file, replies.clone(), &["--propose"]);
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("- L2  limit = 40\n- L3  \n+ limit = 42")
    );
    let (out, s, _) = simulate_change(file, replies, &["--propose"], Some("an independent edit"));
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("file changed"));
    assert_eq!(s.runs[0].state, "failed");
}

#[test]
fn proposals_reject_partial_or_unseen_source_and_invalid_replacements() {
    let find = reply(json!({"action":"find","needle":"limit"}));
    let file = format!("limit\nhidden\nlimit{}", "🐬".repeat(4096));
    for invalid in [
        propose(0, 1, &["x"]),
        propose(2, 1, &["x"]),
        propose(1, 2, &["x"]),
        propose(3, 3, &["x"]),
        propose(1, 1, &["limit"]),
        propose(1, 1, &["a\nb"]),
        propose(1, 1, &[]),
        reply(json!({"action":"answer","text":"ok","lines":[1]})),
    ] {
        let (out, s, _) = simulate(&file, vec![find.clone(), invalid], &["--propose"]);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert_eq!(s.runs[0].state, "failed");
    }
    let (out, _, _) = simulate(&file, vec![find, propose(1, 1, &["x"])], &[]);
    assert!(!out.status.success());
}

#[test]
fn json_validation_can_correct_one_proposal_without_sending_other_lines() {
    let file = "{\n  \"private\": 42,\n  \"limit\": 40,\n}";
    let (out, s, requests) = simulate(
        file,
        vec![
            reply(json!({"action":"find","needle":"limit"})),
            propose(3, 3, &[r#"  "limit": 42,"#]),
            propose(3, 3, &[r#"  "limit": 42"#]),
        ],
        &[
            "--json",
            "--propose",
            "--check-json",
            "--max-output-tokens",
            "12",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["verification"], "json_syntax");
    assert_eq!(answer["steps"], 3);
    assert_eq!(answer["replacement"][0], r#"  "limit": 42"#);
    assert_eq!(requests[2]["max_tokens"], 4);
    assert!(!requests[2].to_string().contains("private"));
    assert_eq!(
        requests[2]
            .to_string()
            .matches("What is the limit?")
            .count(),
        1
    );
    let feedback: Value = serde_json::from_str(
        requests[2]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(feedback["line"].is_number());
    assert!(feedback["column"].is_number());
    assert_eq!(s.totals.output, 12);
}

#[test]
fn invalid_json_never_escapes_as_a_successful_proposal() {
    for (cap, expected) in [(8, 2), (200, 3)] {
        let mut replies = vec![
            reply(json!({"action":"read","start":1})),
            propose(1, 1, &["["]),
        ];
        if expected == 3 {
            replies.push(propose(1, 1, &["{"]));
        }
        let (out, s, requests) = simulate(
            "null",
            replies,
            &[
                "--propose",
                "--check-json",
                "--max-output-tokens",
                &cap.to_string(),
            ],
        );
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("failed JSON validation"));
        assert_eq!(s.runs[0].state, "failed");
        assert_eq!(requests.len(), expected);
    }
}

#[test]
fn invalid_provider_usage_is_visible_but_never_inflates_usage() {
    let action = json!({"action":"read","start":1});
    let mut body: Value = serde_json::from_str(&reply(action.clone())).unwrap();
    body["usage"]["prompt_tokens_details"]["cached_tokens"] = json!(99);
    let bad_stream =
        stream_reply(action, "stop").replace("\"prompt_tokens\":9", "\"prompt_tokens\":-1");
    let duplicate = |raw: String| {
        raw.replace(
            r#""prompt_tokens":"#,
            r#""prompt_tokens":-1,"prompt_tokens":"#,
        )
    };
    for (payload, args) in [
        (body.to_string(), vec![]),
        (bad_stream, vec!["--stream"]),
        (duplicate(reply(json!({"action":"read","start":1}))), vec![]),
        (
            duplicate(stream_reply(json!({"action":"read","start":1}), "stop")),
            vec!["--stream"],
        ),
    ] {
        let (out, status, requests) = simulate("test", vec![payload], &args);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("invalid provider usage"));
        assert_eq!(requests.len(), 1);
        assert_eq!(status.runs[0].state, "failed");
        let totals = status.totals;
        assert_eq!(
            (totals.calls, totals.unreported_calls, totals.invalid_calls),
            (0, 1, 1)
        );
        assert_eq!(
            (
                totals.input,
                totals.cached,
                totals.output,
                totals.unpriced_calls
            ),
            (0, 0, 0, 0)
        );
    }
}

#[test]
fn find_pages_skip_unmatched_lines_without_revealing_the_next_hit() {
    let text = format!("{}unrelated\nhit final", "hit\n".repeat(8));
    let first = reply(json!({"action":"find","needle":"hit"}));
    let last = reply(json!({"action":"answer","text":"final","lines":[10]}));
    let (out, _, requests) = simulate(
        &text,
        vec![
            first.clone(),
            reply(json!({"action":"find","needle":"hit","start":10})),
            last.clone(),
        ],
        &["--json"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let page = |i: usize| {
        let prompt = requests[i]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap();
        serde_json::from_str::<Value>(
            prompt
                .lines()
                .next()
                .unwrap()
                .strip_prefix("File data: ")
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(page(1)["matches"].as_array().unwrap().len(), 8);
    assert_eq!(page(1)["next_start"], 10);
    assert_eq!(page(1)["has_more"], true);
    assert!(!requests[1].to_string().contains("hit final"));
    assert_eq!(
        page(2)["matches"],
        json!([{"line":10,"excerpt":"hit final"}])
    );
    assert_eq!(page(2)["has_more"], false);
    assert!(page(2)["next_start"].is_null());
    let (out, _, _) = simulate(&text, vec![first, last], &[]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("citation was not observed"));
}

#[test]
fn a_search_miss_and_a_reference_stay_inside_one_budget() {
    let file = format!("limit = current\n{}current = 42", "padding\n".repeat(8));
    let miss = reply(json!({"action":"find","needle":"current limit"}));
    let read = reply(json!({"action":"read","start":1}));
    let find = reply(json!({"action":"find","needle":"current ="}));
    let answer = reply(json!({"action":"answer","text":"42","lines":[10]}));
    let (out, status, requests) = simulate(
        &file,
        vec![miss, read.clone(), find, answer.clone()],
        &["--json", "--max-steps", "4", "--max-output-tokens", "16"],
    );
    assert!(out.status.success());
    assert_eq!(status.totals.calls, 4);
    assert_eq!(requests[3]["max_tokens"], 4);
    let last = |i: usize| {
        requests[i]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap()
    };
    assert!(last(1).contains("No literal matches"));
    assert!(last(2).contains(r#""needle":"current =""#));
    assert!(!requests[2].to_string().contains("current = 42"));
    assert!(last(3).contains("current = 42"));
    let (out, _, _) = simulate(&file, vec![read.clone(), answer], &[]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("citation was not observed"));
    let (out, status, _) = simulate(&file, vec![read], &["--max-steps", "1"]);
    assert!(!out.status.success());
    assert_eq!(status.totals.calls, 1);
}

#[test]
fn first_search_retains_its_literal_when_the_page_is_ambiguous() {
    let text = format!("{}alpha\nbeta", "alpha beta\n".repeat(9));
    let search = json!({"action":"find","needle":"beta"});
    let (out, _, requests) = simulate(
        &text,
        vec![
            reply(search.clone()),
            reply(json!({"action":"find","needle":"beta","start":9})),
            reply(json!({"action":"answer","text":"beta","lines":[11]})),
        ],
        &[],
    );
    assert!(out.status.success());
    for request in &requests {
        assert_eq!(request.to_string().matches("What is the limit?").count(), 1);
    }
    let messages = &requests[1]["messages"];
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(
        serde_json::from_str::<Value>(messages[2]["content"].as_str().unwrap()).unwrap(),
        search
    );
    assert!(
        messages[3]["content"]
            .as_str()
            .unwrap()
            .contains(r#""next_start":9"#)
    );
}

#[test]
fn verbatim_requires_the_answer_in_the_cited_excerpt() {
    let read = reply(json!({"action":"read","start":1}));
    for (text, line, ok) in [
        ("Apache-2.0", 1, true),
        ("Apache-2.0", 2, false),
        ("GPLv3", 2, false),
        ("apache-2.0", 1, false),
    ] {
        let answer = reply(json!({"action":"answer","text":text,"lines":[line]}));
        let (out, status, _) = simulate(
            "license = Apache-2.0\ntempfile = 3",
            vec![read.clone(), answer],
            &["--verbatim", "--json"],
        );
        assert_eq!(out.status.success(), ok);
        assert_eq!(status.totals.calls, 2);
        if ok {
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(result["verification"], "literal_match");
        } else {
            assert!(out.stdout.is_empty());
            assert_eq!(status.runs[0].state, "failed");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("absent from the cited excerpts")
            );
        }
    }
}

#[test]
fn verbatim_rejects_text_beyond_the_returned_excerpt() {
    let source = format!("{}TAIL", "x".repeat(512));
    let (out, status, requests) = simulate(
        &source,
        vec![
            reply(json!({"action":"read","start":1})),
            reply(json!({"action":"answer","text":"TAIL","lines":[1]})),
        ],
        &["--verbatim"],
    );
    assert!(!requests[1].to_string().contains("TAIL"));
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert_eq!(status.totals.calls, 2);
    assert_eq!(status.runs[0].state, "failed");
}

#[test]
fn every_page_keeps_the_edit_contract() {
    for count in [1, 9] {
        let (out, _, requests) = simulate(
            &"a\n".repeat(count),
            vec![
                reply(json!({"action":"read","start":1})),
                propose(1, 1, &["b"]),
            ],
            &["--propose"],
        );
        assert!(out.status.success());
        let prompt = requests[1]["messages"][1]["content"].as_str().unwrap();
        assert!(prompt.contains(r#""action":"replace""#));
        let system = requests[1]["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("1–8 original lines"));
        assert!(system.contains("1–8 replacement lines"));
        assert!(system.contains("fully observed"));
    }
}

#[test]
fn verbatim_distinguishes_raw_tabs_from_terminal_output() {
    let source = "a\tb";
    let replies = vec![
        reply(json!({"action":"read","start":1})),
        reply(json!({"action":"answer","text":source,"lines":[1]})),
    ];
    let (out, _, _) = simulate(source, replies.clone(), &["--verbatim"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("Display sanitized"));
    assert!(text.contains("--json"));
    assert!(text.contains("a b"));
    assert!(!text.contains(source));
    let (out, _, _) = simulate(source, replies, &["--json", "--verbatim"]);
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["text"], source);
    assert_eq!(result["verification"], "literal_match");
}

#[test]
fn verbatim_preserves_significant_spaces_and_rejects_blank_answers() {
    for (text, accepted) in [("  value ", true), ("  value  ", false), ("  ", false)] {
        let (out, _, _) = simulate(
            "  value ",
            vec![
                reply(json!({"action":"read","start":1})),
                reply(json!({"action":"answer","text":text,"lines":[1]})),
            ],
            &["--json", "--verbatim"],
        );
        assert_eq!(out.status.success(), accepted);
        if accepted {
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(result["text"], text);
        } else {
            assert!(out.stdout.is_empty());
        }
    }
}

#[test]
fn streamed_edit_validation_spends_only_the_original_allowance() {
    let edit = |line: &str| {
        stream_reply(
            json!({"action":"replace","start":1,"end":1,"replacement":[line],"text":"fix"}),
            "stop",
        )
    };
    for cap in [8, 12] {
        let mut replies = vec![
            stream_reply(json!({"action":"read","start":1}), "stop"),
            edit("["),
        ];
        if cap == 12 {
            replies.push(edit("42"));
        }
        let (out, status, requests) = simulate(
            "0",
            replies,
            &[
                "--stream",
                "--propose",
                "--check-json",
                "--json",
                "--max-output-tokens",
                &cap.to_string(),
            ],
        );
        assert_eq!(status.totals.output, cap);
        assert_eq!(requests.last().unwrap()["max_tokens"], 4);
        if cap == 8 {
            assert!(!out.status.success());
            assert!(out.stdout.is_empty());
            assert_eq!(status.runs[0].state, "failed");
        } else {
            assert!(out.status.success());
            let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(answer["verification"], "json_syntax");
            assert_eq!(answer["replacement"], json!(["42"]));
        }
    }
}

#[test]
fn late_find_allows_a_checked_whole_line_edit_only_after_showing_the_whole_line() {
    for length in [300, 900, 4090] {
        let line = format!("{}needle", "猫".repeat(length));
        let (out, _, requests) = simulate(
            &line,
            vec![
                reply(json!({"action":"find","needle":"needle"})),
                propose(1, 1, &["updated"]),
            ],
            &["--propose", "--json"],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(answer["evidence"][0]["excerpt"], line);
        assert!(requests[1].to_string().contains(&line));
    }
}

#[test]
fn long_lines_share_the_page_budget_and_keep_a_cursor() {
    let text = format!("{}\n{}", "a".repeat(3000), "b".repeat(2000));
    let read = |start| reply(json!({"action":"read","start":start}));
    let (out, _, requests) = simulate(
        &text,
        vec![read(1), read(2), propose(1, 2, &["smaller"])],
        &["--propose", "--json"],
    );
    assert!(out.status.success());
    let first = requests[1]["messages"][1]["content"].as_str().unwrap();
    assert!(first.contains(r#""next_start":2"#));
    assert!(!first.contains(&"b".repeat(2000)));
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["evidence"][1]["excerpt"], "b".repeat(2000));
    use sha2::{Digest, Sha256};
    assert_eq!(
        result["source_sha256"],
        format!("{:x}", Sha256::digest(text.as_bytes()))
    );
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[test]
fn unsupported_repair_starts_no_run() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger");
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .env("CATD_DB", &db)
        .args(["repair", "fix", "--model", "fixture"])
        .output()
        .unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("requires a macOS or Linux test sandbox")
    );
    assert!(Ledger::open(db).unwrap().status().unwrap().runs.is_empty());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn repair_retries_in_the_sandbox_and_leaves_the_checkout_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("app.py");
    let test = root.join("test_app.py");
    fs::write(
        &file,
        "import os\nentries = len(os.listdir('.'))\ndef inc(x):\n    return(x - 1)\n",
    )
    .unwrap();
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(
        &test,
        r#"import os, sys, unittest, socket

from app import inc
inc(42)
class Case(unittest.TestCase):
    @classmethod
    def setUpClass(cls): inc(43)
    def test_inc(self):
        with self.subTest(value=2):
            self.assertEqual(inc(2),3)
    def test_isolation(self):
        with self.assertRaises(OSError):
            with open('probe', 'xb'):
                pass
        with self.assertRaises(OSError):
            with socket.create_connection(('127.0.0.1', HOST_PORT), timeout=1):
                pass
    def test_baseline_descriptor_is_closed(self):
        with self.assertRaises(OSError):
            os.lseek(0, 0, os.SEEK_SET)
        with self.assertRaises(OSError):
            os.write(0, b'x')
    def test_linux_namespaces(self):
        if sys.platform.startswith('linux'):
            import resource
            # Bubblewrap runs init as PID 1 and the verifier as its child.
            self.assertEqual(os.getppid(), 1)
            self.assertEqual(os.getcwd(), '/work')
            self.assertTrue(os.statvfs('.').f_flag & os.ST_RDONLY)
            self.assertEqual({name for _, name in socket.if_nameindex()}, {'lo'})
            self.assertEqual(resource.getrlimit(resource.RLIMIT_NPROC), (0, 0))
            self.assertEqual(resource.getrlimit(resource.RLIMIT_AS), (256 << 20,) * 2)
    def test_process_limit(self):
        if sys.platform.startswith('linux'):
            try:
                pid = os.fork()
            except BlockingIOError:
                return
            if pid == 0:
                os._exit(0)
            os.waitpid(pid, 0)
            self.fail('unexpected child process')
"#
        .replace("HOST_PORT", &host.local_addr().unwrap().port().to_string()),
    )
    .unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(root)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .status()
                .unwrap()
                .success()
        )
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::write(&file, "local edits").unwrap();
    // Reject paths outside the checkout before any model call.
    let db = root.join("baseline");
    let baseline = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", &db)
        .args([
            "repair",
            "fix",
            "--model",
            "fixture",
            "--file",
            "../app.py",
            "--test",
            "test_app.py",
        ])
        .output()
        .unwrap();
    assert!(!baseline.status.success() && baseline.stdout.is_empty());
    let status = Ledger::open(db).unwrap().status().unwrap();
    assert_eq!(status.runs[0].state, "failed");
    assert_eq!(status.totals.calls, 0);
    if !sandbox_available() {
        return;
    }
    // A verified patch must reach stdout before the run can succeed.
    for json in [true, false] {
        let (port, server) = serve(
            vec![reply(json!({"line":4,"replacement":"return(x + 1)"}))],
            file.clone(),
            None,
        );
        let db = root.join(format!("closed-output-{json}"));
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args(json.then_some("--json"))
            .args([
                "repair",
                "fix",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--file",
                "app.py",
                "--test",
                "test_app.py",
            ])
            .stdout(writer)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(server.join().unwrap().len(), 1);
        let status = Ledger::open(db).unwrap().status().unwrap();
        assert_eq!(status.runs[0].state, "failed");
        assert_eq!(status.totals.calls, 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), "local edits");
    }
    interrupt_repair(root);
    for (success, budget) in [(false, None), (false, Some(12)), (true, Some(16))] {
        let mut replies = vec![if success {
            "return 1 / (x - 42)"
        } else {
            "return 1 / (x - 43)"
        }];
        if success {
            replies.extend([
                "return x + entries - 2",
                "return x if x >= 42 else expression",
                "return(x + 1)",
            ]);
        } else {
            // This would pass the positive assertion if calls were allowed.
            replies.extend(["return abs(x) + 1", "return x + entries - 2"]);
        }
        let count = replies.len();
        let (port, server) = serve(
            replies
                .into_iter()
                .map(|r| reply(json!({"line":4,"replacement":r})))
                .collect(),
            file.clone(),
            None,
        );
        let db = root.join(format!("repair-{count}-{}", budget.unwrap_or_default()));
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args([
                "--json",
                "repair",
                "fix",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--file",
                "app.py",
                "--test",
                "test_app.py",
                "--attempts",
                if budget.is_some() { "4" } else { "3" },
            ])
            .args(budget.map(|n| format!("--max-output-tokens={n}")))
            .output()
            .unwrap();
        assert_eq!(
            out.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let requests = server.join().unwrap();
        for (i, request) in requests.iter().enumerate() {
            assert_eq!(request["max_tokens"], budget.map_or(512, |n| n - i * 4));
        }
        let status = Ledger::open(db).unwrap().status().unwrap();
        assert_eq!(status.totals.calls, count as u64);
        assert_eq!(
            status.runs[0].state,
            if success { "succeeded" } else { "failed" }
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "local edits");
        if success {
            assert!(requests[1].to_string().contains("Test discovery failed"));
            assert!(requests[2].to_string().contains("2 != 3"));
            assert!(
                requests[2]["messages"].as_array().unwrap().last().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains("self.assertEqual(inc(2),3) failed with")
            );
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(requests[3].to_string().contains("Exception during tests"));
            assert_eq!(result["attempts"], 4);
            assert_eq!(result["tests"], 5);
            assert!(
                result["patch"]
                    .as_str()
                    .unwrap()
                    .contains("+    return(x + 1)")
            );
        } else {
            let reason = if budget.is_some() {
                "output token budget exhausted"
            } else {
                "attempt budget"
            };
            assert!(String::from_utf8_lossy(&out.stderr).contains(reason));
            assert!(requests[1].to_string().contains("Test fixture failed"));
            let feedback = requests[2]["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(feedback["role"], "user");
            assert!(
                feedback["content"]
                    .as_str()
                    .unwrap()
                    .contains("Function calls are forbidden")
            );
            assert!(
                requests[0]
                    .to_string()
                    .contains("self.assertEqual(inc(2),3) failed with")
            );
            assert!(out.stdout.is_empty());
        }
    }
    // An existing error is not a repairable assertion failure.
    fs::write(
        &file,
        "def inc(x):\n    return x if x >= 42 else missing_name\n",
    )
    .unwrap();
    fs::write(root.join("json.py"), "def inc(x):\n    return x - 1\n").unwrap();
    git(&["add", "app.py", "json.py"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "broken baseline",
    ]);
    for (name, error) in [
        ("app.py", "baseline tests raised an exception"),
        ("json.py", "Module name conflicts"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("errors"))
            .args([
                "repair",
                "fix",
                "--model",
                "fixture",
                "--file",
                name,
                "--test",
                "test_app.py",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(error));
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn interrupt_repair(root: &std::path::Path) {
    use std::process::Stdio;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let db = root.join("cancelled");
    let child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", &db)
        .args([
            "repair",
            "fix",
            "--file",
            "app.py",
            "--test",
            "test_app.py",
            "--model",
            "fixture",
            "--port",
            &listener.local_addr().unwrap().port().to_string(),
            "--timeout-secs",
            "10",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _connection = accept(&listener);
    assert!(
        Command::new("kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    let status = Ledger::open(db).unwrap().status().unwrap();
    assert_eq!(status.active, 0);
    assert_eq!(
        (status.totals.calls, status.totals.unreported_calls),
        (0, 1)
    );
    assert_eq!(status.runs[0].state, "cancelled");
}

#[cfg(windows)]
#[test]
fn plain_ask_allows_an_exclusive_open_during_inference() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    fs::write(&path, "sample").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(dir.path())
        .env("CATD_DB", dir.path().join("db"))
        .args([
            "ask",
            "read",
            "--file",
            "note.txt",
            "--model",
            "fixture",
            "--port",
            &listener.local_addr().unwrap().port().to_string(),
            "--timeout-secs",
            "5",
        ])
        .spawn()
        .unwrap();
    let connection = accept(&listener);
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path);
    drop(connection);
    child.wait().unwrap();
    exclusive.unwrap();
}

#[cfg(unix)]
fn check_blocked_output(proposal: bool, kill: bool) {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    let db = dir.path().join("db");
    fs::write(&path, "limit = 40").unwrap();
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let (mut reader, writer) = std::io::pipe().unwrap();
    // Readiness is only a snapshot. Exhaust capacity through a different
    // writer before the CLI gets to write, preserving the original flags.
    let mut ready = [PollFd::new(&writer, PollFlags::OUT)];
    assert_eq!(poll(&mut ready, Some(&Timespec::default())).unwrap(), 1);
    let mut competing = writer.try_clone().unwrap();
    let flags = fcntl_getfl(&writer).unwrap();
    fcntl_setfl(&writer, flags | OFlags::NONBLOCK).unwrap();
    let mut filled = 0;
    for size in [4096, 1] {
        loop {
            match competing.write(&[0; 4096][..size]) {
                Ok(n) if n > 0 => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                other => panic!("unexpected pipe result {other:?}"),
            }
        }
    }
    fcntl_setfl(&writer, flags).unwrap();
    let retained = competing;
    let flags = fcntl_getfl(&retained).unwrap();
    assert!(!flags.contains(OFlags::NONBLOCK));
    let answer = if proposal {
        propose(1, 1, &["limit = 42"])
    } else {
        reply(json!({"action":"answer","text":"40","lines":[1]}))
    };
    let mut read: Value = serde_json::from_str(&reply(json!({"action":"read","start":1}))).unwrap();
    if !proposal {
        read["usage"] = Value::Null;
    }
    let (port, server) = serve(vec![read.to_string(), answer], path.clone(), None);
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(dir.path())
        .env("CATD_DB", &db)
        .args([
            "ask",
            "edit",
            "--file",
            "note.txt",
            "--model",
            "fixture",
            "--port",
            &port.to_string(),
            if proposal { "--propose" } else { "--verbatim" },
        ])
        .stderr(if proposal {
            std::process::Stdio::piped()
        } else {
            writer.try_clone().unwrap().into()
        })
        .stdout(writer)
        .spawn()
        .unwrap();
    assert_eq!(server.join().unwrap().len(), 2);
    let start = Instant::now();
    if kill {
        // Never take a competing lock during publication. Only open the
        // source for writing once the CLI is known to have exited.
        thread::sleep(Duration::from_millis(250));
        child.kill().unwrap();
    }
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(8) {
            child.kill().unwrap();
            panic!("CLI did not exit");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    let source = fs::OpenOptions::new().write(true).open(&path).unwrap();
    source.try_lock().unwrap();
    source.set_len(0).unwrap();
    assert_eq!(fcntl_getfl(&retained).unwrap(), flags);
    drop(retained);
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    assert_eq!(data.len(), filled);
    assert!(data.iter().all(|&byte| byte == 0));
    if !kill {
        if proposal {
            assert!(String::from_utf8_lossy(&output.stderr).contains("output stalled"));
        }
        assert_eq!(
            Ledger::open(db).unwrap().status().unwrap().runs[0].state,
            "failed"
        );
    }
}

#[cfg(unix)]
#[test]
fn blocked_proposal_times_out() {
    check_blocked_output(true, false);
}
#[cfg(unix)]
#[test]
fn blocked_answer_times_out() {
    check_blocked_output(false, false);
}
#[cfg(unix)]
#[test]
fn killed_cli_cannot_leave_a_writer() {
    check_blocked_output(true, true);
}

#[test]
fn multibyte_preview_survives_pipe_boundaries() {
    let line = "海".repeat(4096);
    let replies = vec![
        reply(json!({"action":"read","start":1})),
        propose(1, 1, &["新行"]),
    ];
    let (out, _, _) = simulate(&line, replies.clone(), &["--propose"]);
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().contains(&line));
    #[cfg(windows)]
    if let Ok(console) = fs::OpenOptions::new().write(true).open("CONOUT$") {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        fs::write(&path, line).unwrap();
        let (port, server) = serve(replies, path, None);
        let status = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .env("CATD_DB", dir.path().join("ledger"))
            .args([
                "ask",
                "change",
                "--file",
                "note.txt",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--propose",
            ])
            .stdout(console)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(server.join().unwrap().len(), 2);
    }
}

#[test]
fn append_redirection_cannot_modify_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input");
    let alias = dir.path().join("alias");
    let db = dir.path().join("ledger");
    fs::write(&file, "original\n").unwrap();
    fs::hard_link(&file, &alias).unwrap();
    for target in [&file, &alias] {
        for (question, propose, diagnostic, bad_db) in [
            ("read", false, false, false),
            ("edit", true, false, false),
            ("edit", true, true, false),
            (" ", false, true, false),
            ("edit", true, true, true),
        ] {
            let append = fs::OpenOptions::new().append(true).open(target).unwrap();
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
            cmd.env("CATD_DB", if bad_db { dir.path() } else { &db })
                .current_dir(dir.path())
                .args([
                    "ask", question, "--file", "input", "--model", "fixture", "--port", "1",
                ]);
            if propose {
                cmd.arg("--propose");
            }
            if diagnostic {
                cmd.stderr(append);
            } else {
                cmd.stdout(append);
            }
            let out = cmd.output().unwrap();
            assert!(!out.status.success());
            if !diagnostic {
                assert!(String::from_utf8_lossy(&out.stderr).contains("stdout aliases"));
            }
            assert_eq!(fs::read_to_string(&file).unwrap(), "original\n");
            assert!(!db.exists());
        }
    }
}

#[cfg(windows)]
#[test]
fn exclusive_stderr_cannot_append_a_lookup_error_to_the_source() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input");
    let alias = dir.path().join("alias");
    let db = dir.path().join("ledger");
    fs::write(&file, "original\n").unwrap();
    fs::hard_link(&file, &alias).unwrap();
    for target in [&file, &alias] {
        let stderr = fs::OpenOptions::new()
            .append(true)
            .share_mode(0)
            .open(target)
            .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .env("CATD_DB", &db)
            .current_dir(dir.path())
            .args([
                "ask", "read", "--file", "input", "--model", "fixture", "--port", "1",
            ])
            .stderr(stderr)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "original\n");
        assert!(!db.exists());
    }
}

#[test]
fn hard_linked_ledger_cannot_initialize_an_empty_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::write(&source, b"").unwrap();
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let alias = dir.path().join(format!("ledger{suffix}"));
        fs::hard_link(&source, &alias).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .env("CATD_DB", "ledger")
            .args(["ask", "read", "--file", "source", "--model", "fixture"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("ledger aliases"));
        assert_eq!(fs::metadata(&source).unwrap().len(), 0);
        fs::remove_file(alias).unwrap();
    }
}

#[test]
fn parse_errors_do_not_append_to_input_but_missing_sources_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::write(&source, "original").unwrap();
    for name in ["source", "missing"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
        cmd.current_dir(dir.path())
            .env("CATD_DB", "ledger")
            .stderr(fs::OpenOptions::new().append(true).open(&source).unwrap())
            .args(["ask", "read", "--file", name, "--model", "fixture"]);
        if name == "source" {
            cmd.args(["--propose", "--verbatim"]);
        }
        let out = cmd.output().unwrap();
        assert!(!out.status.success());
        let contents = fs::read_to_string(&source).unwrap();
        if name == "source" {
            assert_eq!(contents, "original");
        } else {
            assert!(contents.starts_with("originalcatd: "));
        }
        assert!(!dir.path().join("ledger").exists());
    }
}

#[cfg(unix)]
#[test]
fn dangling_ledger_symlink_cannot_touch_target_sidecars() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("input");
    fs::write(&source, "original").unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    std::os::unix::fs::symlink("nested/db", root.join("ledger")).unwrap();
    fs::hard_link(&source, root.join("nested/db-journal")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", "ledger")
        .args([
            "ask", "read", "--file", "input", "--model", "fixture", "--port", "1",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(fs::read(&source).unwrap(), b"original");
    assert!(!root.join("nested/db").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unresolved ledger"));
}

#[test]
fn help_cannot_append_to_an_ask_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input");
    fs::write(&source, "original").unwrap();
    fs::hard_link(&source, dir.path().join("alias")).unwrap();
    for args in [
        vec!["--file", "input", "--help"],
        vec!["-h", "--file=alias"],
        vec!["--file", "--help"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(dir.path())
            .arg("ask")
            .args(args)
            .stdout(fs::OpenOptions::new().append(true).open(&source).unwrap())
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(fs::read(&source).unwrap(), b"original");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .args(["ask", "--help"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("--file"));
    let help = dir.path().join("help.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(dir.path())
        .args(["ask", "--help", "--file=input"])
        .stdout(fs::File::create(&help).unwrap())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(fs::read_to_string(help).unwrap().contains("--file"));
}

#[cfg(any(unix, windows))]
#[test]
fn ledger_symlink_checks_sidecars_at_both_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = root.join("actual");
    let link = root.join("ledger");
    fs::write(&db, b"").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&db, &link).unwrap();
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_file(&db, &link) {
        use windows_sys::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD;
        if error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD as i32)
            && std::env::var_os("GITHUB_ACTIONS").is_none()
        {
            eprintln!("Skipping ledger symlink test because Windows denied symlink creation");
            return;
        }
        panic!("could not create ledger symlink: {error}");
    }
    let source = root.join("input");
    fs::write(&source, b"original").unwrap();
    for name in [
        "ledger-journal",
        "actual-journal",
        "ledger-wal",
        "actual-shm",
    ] {
        let alias = root.join(name);
        fs::hard_link(&source, &alias).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &link)
            .args([
                "ask", "read", "--file", "input", "--model", "fixture", "--port", "1",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("ledger aliases"));
        assert_eq!(fs::read(&source).unwrap(), b"original");
        assert_eq!(fs::metadata(&db).unwrap().len(), 0);
        fs::remove_file(alias).unwrap();
    }
}

#[test]
fn only_explicit_in_scope_memory_reaches_the_model_and_cannot_supply_evidence() {
    use catdolphin::MemoryKey;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("source");
    let db = root.join("ledger");
    fs::write(&path, "value = 42").unwrap();
    fs::create_dir(root.join("other")).unwrap();
    let mut ledger = Ledger::open(&db).unwrap();
    for (name, text) in [("style", "chosen-note"), ("secret", "not-selected")] {
        ledger
            .remember(&MemoryKey::new(root, name).unwrap(), text)
            .unwrap();
    }
    let run = |port: u16, extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args([
                "ask",
                "value?",
                "--verbatim",
                "--file",
                "source",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    for (select, answer) in [(false, "42"), (true, "42"), (true, "chosen-note")] {
        let (port, server) = serve(
            vec![
                reply(json!({"action":"read","start":1})),
                reply(json!({"action":"find","needle":"value ="})),
                reply(json!({"action":"answer","text":answer,"lines":[1]})),
            ],
            path.clone(),
            None,
        );
        let out = run(
            port,
            if select {
                &["--project", ".", "--memory", "style"]
            } else {
                &[]
            },
        );
        assert_eq!(out.status.success(), answer == "42");
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        for request in requests {
            let text = request.to_string();
            assert_eq!(text.matches("value?").count(), 1);
            assert_eq!(text.matches("chosen-note").count(), usize::from(select));
            assert!(!text.contains("not-selected"));
        }
    }
    for (project, key) in [("other", "style"), (".", "missing")] {
        assert!(
            !run(1, &["--project", project, "--memory", key])
                .status
                .success()
        );
    }
    #[cfg(unix)]
    {
        let other = root.join("other");
        ledger
            .remember(&MemoryKey::new(&other, "style").unwrap(), "other-note")
            .unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), &path).unwrap();
        fs::write(root.join("outside"), "unrelated").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let out = run(
            listener.local_addr().unwrap().port(),
            &[
                "--project",
                "other",
                "--memory",
                "style",
                "--timeout-secs",
                "1",
            ],
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("source outside memory project"));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    assert_eq!(ledger.status().unwrap().runs.len(), 3);
}

#[test]
fn teach_verifies_completed_lookups_before_replacing_a_skill() {
    use catdolphin::skill::SettingSkill;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = root.join("ledger");
    let skill = SettingSkill::new(root, "limit").unwrap();
    for (index, (sep, values)) in [
        (" = ", vec!["3", "11", "24"]),
        (": ", vec!["3", "11", "2"]),
        ("=", vec!["9"]),
    ]
    .into_iter()
    .enumerate()
    {
        let replies = values
            .iter()
            .flat_map(|v| {
                [
                    reply(json!({"action":"read","start":1})),
                    reply(json!({"action":"answer","text":v,"lines":[1]})),
                ]
            })
            .collect();
        let (port, server) = serve(replies, root.join("unused"), None);
        let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args([
                "teach",
                "limit",
                "--project",
                ".",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--json",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let sources = [3, 11, 24].map(|n| format!("limit{sep}{n}"));
        serde_json::to_writer(child.stdin.take().unwrap(), &sources).unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            out.status.success(),
            index == 0,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2 * values.len());
        let ledger = Ledger::open(&db).unwrap();
        let status = ledger.status().unwrap();
        assert_eq!(status.active, 0);
        assert_eq!(status.totals.calls, [6, 12, 14][index]);
        assert_eq!(
            status
                .runs
                .iter()
                .filter(|r| r.parent.is_none() && r.state == "succeeded")
                .count(),
            1
        );
        assert_eq!(
            skill.apply(&ledger, "limit = 100").unwrap().unwrap().answer,
            "100"
        );
        let events = serde_json::to_string(&ledger.events(0, 100).unwrap()).unwrap();
        for source in sources {
            assert!(!events.contains(&source));
        }
    }
}

#[test]
fn across_attributes_snapshot_lines_and_shares_one_allowance() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let inputs = [
        "skip\r\nroute = west",
        "west = green\n",
        "unrelated\n",
        "green = 72",
    ];
    for (i, data) in inputs.iter().enumerate() {
        fs::write(root.join(format!("private-{i}")), data).unwrap();
    }
    let (port, server) = serve(
        vec![
            reply(json!({"action":"find","needle":"route ="})),
            reply(json!({"action":"find","needle":"west ="})),
            reply(json!({"action":"find","needle":"green ="})),
            reply(json!({"action":"answer","text":"72","lines":[5,2,3]})),
        ],
        root.join("private-3"),
        Some("changed"),
    );
    let out = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("ledger"))
        .args([
            "ask",
            "Resolve route",
            "--across",
            "--verbatim",
            "--model",
            "fixture",
            "--port",
            &port.to_string(),
            "--max-output-tokens",
            "16",
            "--file",
            "private-0",
            "--file",
            "private-1",
            "--file",
            "private-2",
            "--file",
            "private-3",
        ])
        .output()
        .unwrap();
    let requests = server.join().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (i, r) in requests.iter().enumerate() {
        assert_eq!(r["max_tokens"], 16 - 4 * i);
        assert!(!r.to_string().contains("private-"));
        assert!(!r.to_string().contains("unrelated"));
    }
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["verification"], "literal_match");
    for (i, (file, line)) in [(4, 1), (1, 2), (2, 1)].into_iter().enumerate() {
        let data = inputs[file - 1];
        assert_eq!(
            result["evidence"][i],
            json!({"file":file,"line":line,
            "source_sha256":format!("{:x}",Sha256::digest(data)),"excerpt":data.lines().nth(line-1).unwrap()})
        );
    }
    let status = Ledger::open(root.join("ledger")).unwrap().status().unwrap();
    assert_eq!(
        (status.runs.len(), status.totals.calls, status.active),
        (1, 4, 0)
    );
    assert_eq!(status.runs[0].state, "succeeded");
}

#[test]
fn across_rejects_unseen_lines_and_exhausted_shared_budgets() {
    for exhausted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a"), "first\n".repeat(8)).unwrap();
        fs::write(root.join("b"), "secret").unwrap();
        let mut replies = vec![reply(json!({"action":"read","start":1}))];
        if !exhausted {
            replies.push(reply(json!({"action":"answer","text":"guess","lines":[9]})));
        }
        let (port, server) = serve(replies, root.join("a"), None);
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("ledger"))
            .args([
                "ask",
                "lookup",
                "--across",
                "--file",
                "a",
                "--file",
                "b",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--max-output-tokens",
                if exhausted { "4" } else { "8" },
            ])
            .output()
            .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
        let expected = if exhausted {
            "budget exhausted"
        } else {
            "citation was not observed"
        };
        assert!(String::from_utf8_lossy(&out.stderr).contains(expected));
        let requests = server.join().unwrap();
        assert!(!requests.iter().any(|r| r.to_string().contains("secret")));
        let status = Ledger::open(root.join("ledger")).unwrap().status().unwrap();
        assert_eq!(status.runs[0].state, "failed");
        assert_eq!(status.totals.calls as usize, requests.len());
    }
}

#[test]
fn comparison_checks_each_snapshot_in_isolation() {
    use sha2::{Digest, Sha256};
    let prefix = "x".repeat(512);
    for (left, text, line, expected) in [
        ("limit = 7", "limit = 17", 2, Some(false)),
        ("limit = 17", "limit = 17", 2, Some(true)),
        ("limit = 7", "7", 2, None),
        ("limit = 7", prefix.as_str(), 2, None),
        ("limit = 7", "right only", 1, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let second = if text == prefix {
            format!("right only\n{prefix}hidden")
        } else {
            "right only\nlimit = 17".to_owned()
        };
        fs::write(root.join("first"), format!("left only\n{left}")).unwrap();
        fs::write(root.join("second"), &second).unwrap();
        let replies = vec![
            reply(json!({"action":"read","start":1})),
            reply(json!({"action":"answer","text":left,"lines":[2]})),
            reply(json!({"action":"read","start":2})),
            reply(json!({"action":"answer","text":text,"lines":[line]})),
        ];
        let (port, server) = serve(replies, root.join("second"), Some("changed"));
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("db"))
            .args([
                "ask",
                "Find the limit line",
                "--compare",
                "--file",
                "first",
                "--file",
                "second",
                "--model",
                "mock",
                "--port",
                &port.to_string(),
                "--max-output-tokens",
                "8",
            ])
            .output()
            .unwrap();
        let requests = server.join().unwrap();
        for (i, r) in requests.iter().enumerate() {
            assert_eq!(r["max_tokens"], if i % 2 == 0 { 8 } else { 4 });
            assert!(
                !r.to_string()
                    .contains(if i < 2 { "right only" } else { "left only" })
            );
        }
        let ledger = Ledger::open(root.join("db")).unwrap();
        let status = ledger.status().unwrap();
        assert_eq!(
            (status.active, status.runs.len(), status.totals.calls),
            (0, 3, 4)
        );
        assert!(status.runs[1..].iter().all(|r| r.parent == Some(1)));
        assert_eq!(out.status.success(), expected.is_some());
        if let Some(same) = expected {
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(result["same_text"], same);
            assert_eq!(
                result["sources"][1]["source_sha256"],
                format!("{:x}", Sha256::digest(second))
            );
            assert_eq!(result["sources"][1]["evidence"][0]["excerpt"], "limit = 17");
            assert!(status.runs.iter().all(|r| r.state == "succeeded"));
        } else {
            assert!(out.stdout.is_empty());
            assert_eq!(status.runs[0].state, "failed");
            assert_eq!(status.runs[2].state, "failed");
        }
    }
}

#[test]
fn multi_file_modes_reject_invalid_selection_before_ledger_setup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a"), "first").unwrap();
    fs::write(root.join("b"), "second").unwrap();
    for args in [
        vec!["--across"],
        vec!["--across", "--file", "b", "--propose"],
        vec!["--across", "--file", "b", "--compare"],
        vec![
            "--across",
            "--file",
            "b",
            "--memory",
            "test",
            "--project",
            ".",
        ],
        vec!["--across", "--file", "b", "--db", "b"],
        vec![
            "--across", "--file", "b", "--file", "a", "--file", "b", "--file", "a",
        ],
        vec!["--compare"],
        vec!["--file", "b"],
        vec!["--compare", "--file", "b", "--propose"],
        vec![
            "--compare",
            "--file",
            "b",
            "--memory",
            "note",
            "--project",
            ".",
        ],
        vec!["--compare", "--file", "b", "--db", "b"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("db"))
            .args(["ask", "q", "--file", "a", "--model", "mock"])
            .args(args)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(!root.join("db").exists());
        assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "second");
    }
}

#[test]
fn repository_question_pins_committed_evidence_and_separates_context_from_citations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", root.join("absent"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--template=", "-q"]);
    git(&["config", "--local", "grep.column", "true"]);
    fs::create_dir(root.join(".hidden")).unwrap();
    fs::write(
        root.join(".hidden/x.py"),
        "page_count hidden\n".repeat(2048),
    )
    .unwrap();
    fs::create_dir_all(root.join("pkg/.hidden")).unwrap();
    fs::write(
        root.join("pkg/.hidden/x.py"),
        "page_count hidden\n".repeat(2048),
    )
    .unwrap();
    fs::write(
        root.join("pkg/.hidden.py"),
        "page_count hidden\n".repeat(2048),
    )
    .unwrap();
    fs::write(root.join("a caller.py"), "page_count(26)\n").unwrap();
    fs::write(
        root.join("b.py"),
        "def page_count(n):\n    if n > 0:\n        return n // 25\n",
    )
    .unwrap();
    fs::write(
        root.join("test_c.py"),
        "from b import page_count\nassert page_count(26) == 2",
    )
    .unwrap();
    fs::write(root.join("note.txt"), "page_count excluded").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("page_count", root.join("alias.py")).unwrap();
    git(&["add", "-f", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    fs::write(root.join("b.py"), "page_count dirty").unwrap();
    fs::write(root.join("d.py"), "page_count untracked").unwrap();
    let db = dir.path().join("ledger");
    let located = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", &db)
        .args(["locate", "page_count", "--repo", "."])
        .output()
        .unwrap();
    assert!(located.status.success() && !db.exists());
    let located: Value = serde_json::from_slice(&located.stdout).unwrap();
    assert_eq!(located["base"], head);
    assert_eq!(located["candidates_truncated"], false);
    assert_eq!(
        located["candidates"],
        json!([{
            "file":"b.py", "definition_line":1, "test":"test_c.py", "import_line":1,"assertion_line":2
        }])
    );
    assert!(
        located["retrieved"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["cited"] == false)
    );
    for (question, args) in [
        ("no identifiable term", vec![]),
        ("missing_symbol", vec![]),
        ("q", vec!["--focus", "bad\nterm"]),
        ("page_count", vec!["--propose"]),
        ("page_count", vec!["--file", "b.py"]),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args([
                "ask", question, "--repo", ".", "--model", "fixture", "--port", "1",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    assert!(Ledger::open(&db).unwrap().status().unwrap().runs.is_empty());
    for (question, extra, ok) in [
        ("为何 page_count 会漏页？", vec![], true),
        ("why?", vec!["--focus", "page_count"], false),
    ] {
        let first = if ok {
            json!({"action":"read","start":1})
        } else {
            json!({"action":"find","needle":"assert"})
        };
        let (port, server) = serve(
            vec![
                reply(first),
                reply(json!({"action":"answer","text":"floor division","lines":[4,6]})),
            ],
            root.join("b.py"),
            None,
        );
        let output = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", &db)
            .args([
                "ask",
                question,
                "--repo",
                ".",
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
            ])
            .args(extra)
            .output()
            .unwrap();
        let requests = server.join().unwrap();
        for marker in ["hidden", "dirty", "excluded", "untracked", "alias.py"] {
            assert!(!requests[1].to_string().contains(marker));
        }
        assert_eq!(
            output.status.success(),
            ok,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if ok {
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(result["base"], head);
            let rows = result["retrieved"].as_array().unwrap();
            assert!(
                requests[1]
                    .to_string()
                    .contains("b.py:3 |         return n // 25")
            );
            assert_eq!(rows.len(), 6);
            assert_eq!(result["candidates"], located["candidates"]);
            assert_eq!(rows[0]["path"], "a caller.py");
            assert_eq!(rows[0]["cited"], false);
            assert_eq!(rows[0]["matched"], true);
            assert_eq!(
                rows[3],
                json!({"path":"b.py","line":3,"excerpt":"        return n // 25","matched":false,"cited":true})
            );
            assert_eq!(rows[4]["cited"], false);
            assert_eq!(rows[5]["cited"], true);
        } else {
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("citation was not observed"));
        }
    }
    let status = Ledger::open(db).unwrap().status().unwrap();
    assert_eq!((status.active, status.totals.calls), (0, 4));
    assert_eq!(
        fs::read_to_string(root.join("b.py")).unwrap(),
        "page_count dirty"
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn sandbox_available() -> bool {
    // Local development may lack a sandbox. CI must exercise the real runner.
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        #[cfg(target_os = "macos")]
        if !std::path::Path::new(
            "/Library/Developer/CommandLineTools/Library/Frameworks/Python3.framework",
        )
        .exists()
        {
            return false;
        }
        #[cfg(target_os = "linux")]
        if !Command::new("/usr/bin/bwrap")
            .args([
                "--unshare-all",
                "--ro-bind",
                "/usr",
                "/usr",
                "--ro-bind-try",
                "/lib",
                "/lib",
                "--ro-bind-try",
                "/lib64",
                "/lib64",
                "--",
                "/usr/bin/python3",
                "-V",
            ])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return false;
        }
    }
    true
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn independent_tests_block_overfitting_without_exposing_the_suite() {
    if !sandbox_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "def next_hour(x):\n    return x + 1\n";
    let visible = "import unittest, os
from clock import next_hour
class Visible(unittest.TestCase):
    def test_wrap(self):
        self.assertEqual(len(os.listdir('.')),2)
        self.assertEqual(next_hour(23),0)
";
    let private = "import unittest, os
from clock import next_hour
class PrivateMarker(unittest.TestCase):
    def test_midday(self):
        self.assertEqual(len(os.listdir('.')),2)
        self.assertEqual(next_hour(12),13,'diagnostic-marker')
    def test_zero(self): self.assertEqual(next_hour(0),1)
";
    let drift = "import unittest
from clock import next_hour
class Dynamic(unittest.TestCase):
    def test_wrap(self): self.assertEqual(next_hour(23),0)
    if next_hour(23) == 0:
        def test_extra(self): pass
";
    for (path, text) in [
        ("clock.py", source),
        ("visible.py", visible),
        ("test_visible.py", visible),
        ("copy.py", visible),
        ("secret.py", private),
        ("drift.py", drift),
        ("broken.py", "raise ValueError('hidden-import-error')\n"),
    ] {
        fs::write(root.join(path), text).unwrap();
    }
    for args in [
        vec!["init", "-q", "--template="],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "clock",
        ],
    ] {
        assert!(
            Command::new("git")
                .current_dir(root)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(root.join("secret.py"), "uncommitted").unwrap();
    // The operator supplies a plan, never an inferred execution grant from locate.
    let base = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let plan = json!({"root":root.canonicalize().unwrap(),"base":String::from_utf8(base.stdout).unwrap().trim(),
        "tasks":[{"name":"rollover","goal":"fix hour wrap","symbol":"next_hour","file":"clock.py",
                  "test":"test_visible.py","holdout":"secret.py"}]});
    let (port, server) = serve(
        vec![reply(json!({"line":2,"replacement":"return (x + 1) % 24"}))],
        root.join("clock.py"),
        None,
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("planned"))
        .args([
            "--json",
            "repair",
            "rollover",
            "--plan-stdin",
            "--model",
            "fixture",
            "--port",
            &port.to_string(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(plan.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(receipt["base"], plan["base"]);
    assert_eq!(receipt["holdout_tests"], 2);
    let request = server.join().unwrap()[0].to_string();
    assert!(request.contains("fix hour wrap"));
    assert!(!request.contains("secret.py") && !request.contains("PrivateMarker"));
    // A task whose approved symbol is absent cannot call the model or block its sibling.
    let mut batch = plan.clone();
    let mut absent = plan["tasks"][0].clone();
    absent["name"] = json!("absent");
    absent["symbol"] = json!("not_present");
    batch["tasks"].as_array_mut().unwrap().push(absent);
    let (port, server) = serve(
        vec![reply(json!({"line":2,"replacement":"return (x + 1) % 24"}))],
        root.join("clock.py"),
        None,
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("batch"))
        .args([
            "repair",
            "absent",
            "--also",
            "rollover",
            "--plan-stdin",
            "--model",
            "fixture",
            "--port",
            &port.to_string(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(batch.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["failed"], 1);
    assert_eq!(report["succeeded"], 1);
    assert_eq!(report["usage"]["calls"], 1);
    assert_eq!(report["tasks"][0]["failure_reason"], "selection");
    assert!(report["tasks"][1]["failure_reason"].is_null());
    assert!(report["tasks"][0]["receipt"].is_null());
    assert_eq!(report["tasks"][1]["receipt"]["holdout_tests"], 2);
    assert_eq!(server.join().unwrap().len(), 1);
    let run = |db: &str, holdout: &str, port: u16, tokens: u32| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join(db))
            .args([
                "--json",
                "repair",
                "fix rollover",
                "--file",
                "clock.py",
                "--test",
                "visible.py",
                "--holdout",
                holdout,
                "--model",
                "fixture",
                "--port",
                &port.to_string(),
                "--attempts",
                "3",
                "--max-output-tokens",
                &tokens.to_string(),
            ])
            .output()
            .unwrap()
    };
    for bad in [
        "clock.py",
        "visible.py",
        "copy.py",
        "../secret.py",
        "absent.py",
        "broken.py",
    ] {
        let out = run("invalid", bad, 1, 8);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("hidden-import-error"));
    }
    assert_eq!(
        Ledger::open(root.join("invalid"))
            .unwrap()
            .status()
            .unwrap()
            .totals
            .calls,
        0
    );
    let (port, server) = serve(
        vec![reply(json!({"line":2,"replacement":"return (x + 1) % 24"}))],
        root.join("clock.py"),
        None,
    );
    let out = run("drift", "drift.py", port, 8);
    assert_eq!(server.join().unwrap().len(), 1);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("suite changed"));
    for (db, tokens) in [("exhausted", 4), ("recovered", 8), ("repeat", 12)] {
        let mut replies = vec![reply(
            json!({"line":2,"replacement":"return x if x != 23 else 0"}),
        )];
        if tokens == 12 {
            replies.push(reply(
                json!({"line":2,"replacement":"    return x if x != 23 else 0"}),
            ));
        }
        if tokens >= 8 {
            replies.push(reply(json!({"line":2,"replacement":"return (x + 1) % 24"})));
        }
        let (port, server) = serve(replies, root.join("clock.py"), None);
        let out = run(db, "secret.py", port, tokens);
        let requests = server.join().unwrap();
        for request in &requests {
            for marker in [
                "PrivateMarker",
                "secret.py",
                "diagnostic-marker",
                "next_hour(12)",
                "12 != 13",
            ] {
                assert!(!request.to_string().contains(marker));
            }
        }
        let status = Ledger::open(root.join(db)).unwrap().status().unwrap();
        assert_eq!(status.totals.output, u64::from(tokens));
        assert_eq!(status.active, 0);
        if tokens == 4 {
            assert!(!out.status.success() && out.stdout.is_empty());
            assert_eq!(status.runs[0].state, "failed");
            assert!(String::from_utf8_lossy(&out.stderr).contains("budget exhausted"));
        } else {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(requests.last().unwrap()["max_tokens"], 4);
            if tokens == 12 {
                assert!(
                    requests[2]
                        .to_string()
                        .contains("This patch already failed")
                );
            }
            assert!(
                requests[1]
                    .to_string()
                    .contains("Independent assertions failed")
            );
            let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(receipt["tests"], 1);
            assert_eq!(receipt["holdout_tests"], 2);
            assert_eq!(receipt["attempts"], tokens / 4);
            assert_eq!(receipt["candidate_checks"], 2);
            assert_eq!(receipt["holdout_checks"], 2);
            assert_eq!(status.totals.calls, u64::from(tokens / 4));
            assert!(
                receipt["patch"]
                    .as_str()
                    .unwrap()
                    .contains("+    return (x + 1) % 24")
            );
        }
        assert_eq!(fs::read_to_string(root.join("clock.py")).unwrap(), source);
        assert_eq!(
            fs::read_to_string(root.join("secret.py")).unwrap(),
            "uncommitted"
        );
    }
}

#[test]
fn caller_evidence_follows_imports_and_stops_at_cycles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(root)
                .env("GIT_CONFIG_GLOBAL", root.join("absent"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        )
    };
    git(&["init", "--template=", "-q"]);
    for (path, text) in [
        (
            "units.py",
            "from cart import total_price\ndef unit_cost(x):\n    return total_price(x)\n",
        ),
        (
            "quote.py",
            "from units import unit_cost\ndef price_for(x):\n    return unit_cost(x) * 4\n",
        ),
        (
            "cart.py",
            "from quote import price_for\ndef total_price(x):\n    return price_for(x) + 2\n",
        ),
        ("other.py", "def price_for(x):\n    return x\n"),
        (
            "fake.py",
            "from other import price_for\ndef unrelated(x):\n    return price_for(x)\n",
        ),
        (
            "test_fake.py",
            "from other import price_for\nassert price_for(1) == 1\n",
        ),
        (
            "test_cart.py",
            "from cart import total_price\nassert total_price(13) == 10\n",
        ),
    ] {
        fs::write(root.join(path), text).unwrap();
    }
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "trial",
    ]);
    fs::write(root.join("test_cart.py"), "dirty").unwrap();
    let locate = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("db"))
            .args(["locate", name, "--repo", ".", "--callers"])
            .output()
            .unwrap()
    };
    assert!(!locate("bad symbol").status.success());
    let out = locate("unit_cost");
    assert!(out.status.success() && !root.join("db").exists());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let trace = &report["caller_trace"];
    assert_eq!(trace["truncated"], false);
    assert_eq!(trace["edges"].as_array().unwrap().len(), 3);
    assert_eq!(
        trace["edges"][1],
        json!({"callee":"price_for","file":"quote.py","definition_line":2,"caller":"total_price","caller_file":"cart.py","import_line":1,"call_line":3})
    );
    assert_eq!(
        trace["tests"],
        json!([{"file":"cart.py","definition_line":2,"test":"test_cart.py","import_line":1,"assertion_line":2}])
    );
    assert_eq!(report["candidates"], json!([]));
    let rows = report["retrieved"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["excerpt"] == "assert total_price(13) == 10" && r["matched"] == false)
    );
    assert!(
        rows.iter()
            .all(|r| r["cited"] == false && !r["path"].as_str().unwrap().contains("fake"))
    );
    let unique: std::collections::HashSet<_> = rows
        .iter()
        .map(|r| (r["path"].as_str().unwrap(), r["line"].as_u64().unwrap()))
        .collect();
    assert_eq!(unique.len(), rows.len());

    // Retrieval alone never authorizes a citation, even for downstream links.
    let line = rows
        .iter()
        .position(|r| r["excerpt"] == "assert total_price(13) == 10")
        .unwrap()
        + 1;
    for (needle, ok) in [("assert total_price", true), ("def unit_cost", false)] {
        let (port, server) = serve(
            vec![
                reply(json!({"action":"find","needle":needle})),
                reply(json!({"action":"answer","text":"expected ten","lines":[line]})),
            ],
            root.join("units.py"),
            None,
        );
        let out = Command::new(env!("CARGO_BIN_EXE_catd"))
            .current_dir(root)
            .env("CATD_DB", root.join("db"))
            .args([
                "ask",
                "Check unit_cost",
                "--repo",
                ".",
                "--callers",
                "--model",
                "fixture",
                "--max-steps",
                "2",
                "--port",
                &port.to_string(),
            ])
            .output()
            .unwrap();
        let requests = server.join().unwrap();
        assert_eq!(
            requests[1].to_string().contains("assert total_price(13)"),
            ok
        );
        assert_eq!(out.status.success(), ok);
        if ok {
            let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(answer["caller_trace"], *trace);
            assert_eq!(answer["retrieved"][line - 1]["cited"], true);
        } else {
            assert!(out.stdout.is_empty());
        }
    }

    // Replace both wrappers with aliased calls. Their aliases never become
    // search terms or additional direct repair candidates.
    for (path, text) in [
        (
            "quote.py",
            "from units import unit_cost as per_unit\n\ndef price_for(x):\n    return per_unit(x) * 4\n",
        ),
        (
            "cart.py",
            "from quote import price_for as subtotal\ndef total_price(x):\n    return subtotal(x) + 2\n",
        ),
        ("noise.py", "def per_unit(x):\n    return x\n"),
        (
            "test_alias.py",
            "from units import unit_cost as amount\nassert amount(1) == 4\n",
        ),
    ] {
        fs::write(root.join(path), text).unwrap();
        git(&["add", path]);
    }
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "aliases",
    ]);
    fs::write(root.join("cart.py"), "uncommitted").unwrap();
    let out = locate("unit_cost");
    assert!(out.status.success());
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    let chain = &result["caller_trace"];
    assert_eq!(chain["edges"].as_array().unwrap().len(), 3);
    assert_eq!(chain["edges"][0]["alias"], "per_unit");
    assert_eq!(chain["edges"][0]["call_line"], 4);
    assert_eq!(chain["edges"][1]["alias"], "subtotal");
    assert!(chain["edges"][2].get("alias").is_none());
    assert_eq!(chain["tests"], trace["tests"]);
    assert_eq!(result["candidates"], json!([]));
    assert!(
        result["retrieved"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["path"] != "noise.py" && row["path"] != "fake.py")
    );
    let plain = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .args(["locate", "unit_cost", "--repo", "."])
        .output()
        .unwrap();
    assert!(plain.status.success());
    let plain: Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert!(plain.get("caller_trace").is_none());
    assert_eq!(plain["candidates"], json!([]));
    assert!(
        plain["retrieved"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["path"] != "test_cart.py")
    );
}

#[test]
fn stalled_stream_preserves_only_fully_decoded_usage() {
    for (report, expected) in [
        (
            r#"{"prompt_tokens":8,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":5}}"#,
            (1, 8, 2, 5, 0, 0),
        ),
        (
            r#"{"prompt_tokens":8,"completion_tokens":-1}"#,
            (0, 0, 0, 0, 1, 1),
        ),
        (r#"{"prompt_tokens":8}"#, (0, 0, 0, 0, 1, 0)),
    ] {
        let frame = format!("stall-after:data: {{\"choices\":[],\"usage\":{report}}}\n\n");
        let (out, status, requests) =
            simulate("fixture", vec![frame], &["--stream", "--timeout-secs", "1"]);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("time budget"));
        assert_eq!(requests.len(), 1);
        let u = status.totals;
        assert_eq!(
            (
                u.calls,
                u.input,
                u.output,
                u.cached,
                u.unreported_calls,
                u.invalid_calls
            ),
            expected
        );
    }
}

#[test]
fn chat_handles_literal_inferred_and_explicit_questions_without_history() {
    use std::process::Stdio;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("limits.py"), "def page_limit():\n    return 37\n").unwrap();
    for args in [
        vec!["init", "-q", "--template="],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", tmp.path().join("absent"))
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let db = tmp.path().join("ledger");
    let invoke = |input: &str, json: bool, answers: usize| {
        let replies = (0..answers)
            .flat_map(|_| {
                [
                    reply(json!({"action":"read","start":1})),
                    reply(json!({"action":"answer","text":"37","lines":[2]})),
                ]
            })
            .collect();
        let (port, server) = serve(replies, root.join("limits.py"), None);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
        cmd.env("CATD_DB", &db)
            .arg("chat")
            .arg("--repo")
            .arg(&root)
            .args(["--model", "fixture", "--port", &port.to_string()]);
        if json {
            cmd.arg("--json");
        }
        let mut child = cmd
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
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), answers * 2);
        assert!(
            requests
                .iter()
                .skip(2)
                .all(|r| !r.to_string().contains("first-marker"))
        );
        out
    };
    let out = invoke(
        "first-marker page_limit?\r\n\nWhat is the page limit?\n/quit\nignored\n",
        true,
        2,
    );
    assert!(out.status.success(), "{:?}", out.stderr);
    let lines = String::from_utf8(out.stdout).unwrap();
    assert_eq!(lines.lines().count(), 2);
    for (i, line) in lines.lines().enumerate() {
        let r: Value = serde_json::from_str(line).unwrap();
        assert_eq!(r["run_id"], i + 1);
        assert_eq!(r["usage"]["input"], 42);
        assert_eq!(r["usage"]["output"], 8);
        assert_eq!(r["retrieved"][1]["cited"], true);
    }
    let out = invoke("What is `page_limit`?", false, 1);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("limits.py:2") && text.contains("50 reported tokens"));
    let unmatched = invoke("What is the queue size?", false, 0);
    assert!(!unmatched.status.success() && unmatched.stdout.is_empty());
    let error = String::from_utf8(unmatched.stderr).unwrap();
    assert!(
        error.contains("backticks") && !error.contains("--focus"),
        "{error}"
    );
    let followed = invoke("page_limit?\n/follow Why?\n/clear\n/follow Why?\n", true, 2);
    assert!(!followed.status.success());
    assert_eq!(
        String::from_utf8(followed.stdout).unwrap().lines().count(),
        2
    );
    assert!(
        String::from_utf8(followed.stderr)
            .unwrap()
            .contains("ask a question before")
    );
    for question in [
        "page_limit zone_size",
        "`page_limit",
        "page_limit\0",
        &"x".repeat(4097),
    ] {
        assert!(!invoke(question, false, 0).status.success());
    }
    assert_eq!(Ledger::open(db).unwrap().status().unwrap().runs.len(), 5);
}

#[test]
fn document_chat_keeps_snapshot_and_reports_each_turn_separately() {
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("alert"), "active route").unwrap();
    fs::write(root.join("notes"), "closed\r\nBirch\x1b[2J").unwrap();
    for json in [false, true] {
        let read = reply(json!({"action":"read","start":1}));
        let (port, server) = serve(
            vec![
                read.clone(),
                reply(json!({"action":"answer","text":"first answer","lines":[1]})),
                read,
                reply(json!({"action":"answer","text":"Birch","lines":[3]})),
            ],
            root.join("notes"),
            Some("changed"),
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_catd"));
        cmd.current_dir(root).env("CATD_DB", root.join("db")).args([
            "chat",
            "--file",
            "alert",
            "--file",
            "notes",
            "--model",
            "mock",
            "--port",
            &port.to_string(),
        ]);
        if json {
            cmd.arg("--json");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"marker?\r\n\n/find Birch\n/links 3,1\n/rows 1,3 Owner?\n/quit\nignored\n")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let requests = server.join().unwrap();
        let second = serde_json::to_string(&requests[2..]).unwrap();
        for marker in ["marker?", "first answer", "changed"] {
            assert!(!second.contains(marker));
        }
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains('\x1b'));
        if json {
            let rows: Vec<Value> = text
                .lines()
                .map(|s| serde_json::from_str(s).unwrap())
                .collect();
            assert_eq!(rows.len(), 4);
            assert_eq!(rows[1]["matches"][0]["index"], 3);
            assert_eq!(rows[2]["rows"][0], rows[1]["matches"][0]);
            assert_eq!(rows[2]["links"], json!([{"from":3,"to":1,"shared":[]}]));
            assert_eq!(rows[3]["observed_rows"], json!([1, 3]));
            assert_eq!(rows[3]["uncited_rows"], json!([1]));
            assert_eq!(rows[3]["evidence"][0]["file"], 2);
            assert_eq!(rows[3]["evidence"][0]["line"], 2);
            assert_eq!(rows[3]["usage"]["calls"], 2);
        } else {
            assert!(text.contains("[3] File 2:2"));
            assert!(text.contains("[3] -> [1] shared: []"));
            assert!(text.contains("Observed rows: [1, 3] of [1, 3] selected"));
            assert!(text.contains("Selected rows not cited: [1]"));
            assert!(text.contains("File 2:2 | \"Birch"));
            assert_eq!(text.matches("50 reported tokens").count(), 2);
            assert!(text.contains("Document session | 2/2 answered | 100 reported tokens | 4 calls | 0 missing usage reports"));
            assert!(text.contains("File 1 cited lines: [1]"));
            assert!(text.contains("File 2 cited lines: [2]"));
        }
        fs::write(root.join("notes"), "closed\r\nBirch\x1b[2J").unwrap();
    }
}

#[test]
fn incomplete_document_turn_reports_only_its_usage_and_stops() {
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a"), "first").unwrap();
    fs::write(root.join("b"), "second").unwrap();
    let mut rejected: Value = serde_json::from_str(&reply(
        json!({"action":"answer","text":"hidden reply","lines":[1]}),
    ))
    .unwrap();
    rejected["choices"][0]["finish_reason"] = json!("length");
    let (port, server) = serve(
        vec![
            reply(json!({"action":"read","start":1})),
            rejected.to_string(),
        ],
        root.join("a"),
        None,
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("ledger"))
        .args([
            "chat",
            "--json",
            "--file",
            "a",
            "--file",
            "b",
            "--model",
            "mock",
            "--port",
            &port.to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"Question?\nIgnored?\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("incomplete model choice") && err.contains("50 reported tokens"));
    assert!(!err.contains("hidden reply"));
    assert_eq!(server.join().unwrap().len(), 2);
    let status = Ledger::open(root.join("ledger")).unwrap().status().unwrap();
    assert_eq!(status.runs.len(), 1);
    assert_eq!(status.runs[0].state, "failed");
}

fn document_turn(root: &std::path::Path, port: u16, options: &[&str], input: &[u8]) -> Output {
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_catd"))
        .current_dir(root)
        .env("CATD_DB", root.join("ledger"))
        .args([
            "chat",
            "--json",
            "--file",
            "a",
            "--file",
            "b",
            "--model",
            "mock",
            "--port",
            &port.to_string(),
        ])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn document_extraction_rejects_partial_time_but_keeps_usage() {
    for extract in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a"), "due 09:20").unwrap();
        fs::write(root.join("b"), "other").unwrap();
        let (port, server) = serve(
            vec![
                reply(json!({"action":"read","start":1})),
                reply(json!({"action":"answer","text":"09","lines":[1]})),
            ],
            root.join("a"),
            None,
        );
        let out = document_turn(
            root,
            port,
            if extract { &["--extract"] } else { &[] },
            b"/rows 1 Due time?\n",
        );
        assert_eq!(server.join().unwrap().len(), 2);
        let status = Ledger::open(root.join("ledger")).unwrap().status().unwrap();
        assert_eq!(status.active, 0);
        assert_eq!(status.runs.len(), 1);
        let run = &status.runs[0];
        assert_eq!(
            (run.usage.calls, run.usage.input, run.usage.output),
            (2, 42, 8)
        );
        if extract {
            assert!(!out.status.success() && out.stdout.is_empty());
            assert!(
                String::from_utf8(out.stderr)
                    .unwrap()
                    .contains("splits a number")
            );
            assert_eq!(run.state, "failed");
        } else {
            assert!(out.status.success());
            assert_eq!(
                serde_json::from_slice::<Value>(&out.stdout).unwrap()["text"],
                "09"
            );
            assert_eq!(run.state, "succeeded");
        }
    }
}

#[test]
fn document_extraction_checks_each_field_before_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a"), "service Birch\nnot_selected").unwrap();
    fs::write(root.join("b"), "owner Maple").unwrap();
    let read = reply(json!({"action":"read","start":1}));
    let (port, server) = serve(
        vec![
            read.clone(),
            reply(json!({"action":"answer","text":"Birch","lines":[1]})),
            read,
            reply(json!({"action":"answer","text":"Birch","lines":[3]})),
        ],
        root.join("b"),
        Some("owner Birch"),
    );
    let run = |input: &[u8]| document_turn(root, port, &["--extract"], input);
    for bad in ["Who?\n", "/rows 1,3 Who?\n"] {
        let out = run(bad.as_bytes());
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("one document row")
        );
    }
    let out = run(b"/rows 1 Service?\n/rows 3,1\n/rows 3 Who?\n");
    assert!(!out.status.success());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("absent from the cited excerpts")
    );
    let rows: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["verification"], "literal_match");
    assert_eq!(rows[0]["text"], "Birch");
    assert_eq!(rows[1]["brief"][0]["row"]["excerpt"], "owner Maple");
    assert_eq!(rows[1]["brief"][0]["cited_by"], json!([]));
    assert_eq!(rows[1]["brief"][1]["cited_by"], json!([rows[0]["run_id"]]));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(
        !serde_json::to_string(&requests[2..])
            .unwrap()
            .contains("Birch")
    );
    assert!(
        !serde_json::to_string(&requests)
            .unwrap()
            .contains("not_selected")
    );
    let status = Ledger::open(root.join("ledger")).unwrap().status().unwrap();
    assert_eq!(status.runs.len(), 2);
    assert_eq!(status.runs[1].state, "failed");
    assert_eq!(status.totals.calls, 4);
}

#[test]
fn document_batch_checks_all_rows_before_spending_and_delivers_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a"), "service Birch\n\n").unwrap();
    fs::write(root.join("b"), "owner Maple").unwrap();
    let flags = ["--extract", "--batch", "2"];
    for (tail, reason) in [
        ("", "missing batch question 2 of 2"),
        ("/quit\n", "batch question 2: expected /rows"),
        ("/rows 2 Blank?\n", "batch question 2: choose nonblank"),
        ("/rows 4 Missing?\n", "batch question 2: choose 1-8"),
        (
            "/rows 1,3 Both?\n",
            "batch question 2: expected one document row",
        ),
        (
            "/rows 3 Owner?\nextra\n",
            "extra input after extraction batch",
        ),
    ] {
        let input = format!("/rows 1 Service?\n{tail}");
        let out = document_turn(root, 1, &flags, input.as_bytes());
        assert!(!out.status.success() && out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains('?'));
    }
    let db = root.join("ledger");
    assert!(Ledger::open(&db).unwrap().status().unwrap().runs.is_empty());
    for (attempt, value) in ["invented", "Maple"].into_iter().enumerate() {
        let read = reply(json!({"action":"read","start":1}));
        let mut missing: Value = serde_json::from_str(&read).unwrap();
        missing.as_object_mut().unwrap().remove("usage");
        let mut zero: Value = serde_json::from_str(&read).unwrap();
        zero["usage"] = json!({"prompt_tokens":0,"completion_tokens":0});
        let (port, server) = serve(
            vec![
                missing.to_string(),
                reply(json!({"action":"answer","text":"Birch","lines":[1]})),
                zero.to_string(),
                reply(json!({"action":"answer","text":value,"lines":[3]})),
            ],
            root.join("b"),
            None,
        );
        let out = document_turn(root, port, &flags, b"/rows 1 Service?\r\n/rows 3 Owner?");
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 4);
        assert!(
            !serde_json::to_string(&requests[..2])
                .unwrap()
                .contains("Maple")
        );
        assert!(
            !serde_json::to_string(&requests[2..])
                .unwrap()
                .contains("Birch")
        );
        let status = Ledger::open(&db).unwrap().status().unwrap();
        assert_eq!(status.active, 0);
        let [parent, first, last] = &status.runs[attempt * 3..] else {
            panic!("missing batch runs")
        };
        assert_eq!(first.parent, Some(parent.id));
        assert_eq!(last.parent, Some(parent.id));
        assert_eq!(parent.usage.calls, 0);
        assert_eq!(parent.usage.unreported_calls, 0);
        assert_eq!((first.usage.calls, first.usage.unreported_calls), (1, 1));
        assert_eq!((last.usage.calls, last.usage.unreported_calls), (2, 0));
        if attempt == 0 {
            assert!(!out.status.success() && out.stdout.is_empty());
            let error = String::from_utf8(out.stderr).unwrap();
            assert!(error.contains(&format!("batch {} question 2: answer is absent", parent.id)));
            assert!(!error.contains("invented") && !error.contains("Owner?"));
            assert_eq!(parent.state, "failed");
            assert_eq!(last.state, "failed");
        } else {
            assert!(out.status.success());
            assert_eq!(parent.state, "succeeded");
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(report["run_id"], parent.id);
            let totals = Ledger::open(&db)
                .unwrap()
                .status_for_runs(&[first.id, last.id])
                .unwrap()
                .totals;
            assert_eq!(
                (
                    totals.calls,
                    totals.input,
                    totals.output,
                    totals.cached,
                    totals.unpriced_calls
                ),
                (3, 42, 8, 14, 3)
            );
            assert_eq!(report["usage"], json!(totals));
            assert_eq!(report["answers"][0]["usage"], json!(first.usage));
            assert_eq!(report["answers"][1]["usage"], json!(last.usage));
            assert_eq!(report["answers"][0]["text"], "Birch");
            assert_eq!(report["answers"][1]["text"], "Maple");
            assert_eq!(report["answers"][1]["observed_rows"], json!([3]));
            assert_eq!(report["answers"][1]["evidence"][0]["file"], 2);
        }
    }
}

#[test]
fn document_batch_checks_ordered_snapshots_before_any_run() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let first = "prefix\r\n";
    let second = "service Birch\nowner Maple";
    fs::write(root.join("a"), first).unwrap();
    fs::write(root.join("b"), second).unwrap();
    let a = format!("{:x}", Sha256::digest(first));
    let b = format!("{:x}", Sha256::digest(second));
    let flags = ["--extract", "--batch", "2"];
    let questions = "/rows 2 Service?\n/rows 3 Owner?\n";
    let header = format!("/snapshots {a} {b}\r\n");
    let plan = format!("{header}{questions}");
    for invalid in [
        a.clone(),
        format!("{b} {a}"),
        format!("{a} {a}"),
        format!("{a} {b} {a}"),
        format!("{a} {}", b.to_uppercase()),
        format!("{a} {}", &b[..63]),
    ] {
        let input = format!("/snapshots {invalid}\n{questions}");
        let out = document_turn(root, 1, &flags, input.as_bytes());
        assert!(!out.status.success() && out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains("snapshots differ") && !error.contains(&a));
    }
    let repeated = document_turn(root, 1, &flags, format!("{header}{plan}").as_bytes());
    assert!(!repeated.status.success() && repeated.stdout.is_empty());
    fs::write(root.join("a"), "inserted\nprefix\r\n").unwrap();
    let stale = document_turn(root, 1, &flags, plan.as_bytes());
    assert!(!stale.status.success() && stale.stdout.is_empty());
    assert!(
        String::from_utf8(stale.stderr)
            .unwrap()
            .contains("snapshots differ")
    );
    assert!(
        Ledger::open(root.join("ledger"))
            .unwrap()
            .status()
            .unwrap()
            .runs
            .is_empty()
    );
    fs::write(root.join("a"), first).unwrap();
    let read = reply(json!({"action":"read","start":1}));
    let (port, server) = serve(
        vec![
            read.clone(),
            reply(json!({"action":"answer","text":"Birch","lines":[2]})),
            read,
            reply(json!({"action":"answer","text":"Maple","lines":[3]})),
        ],
        root.join("b"),
        Some("changed after capture"),
    );
    let out = document_turn(root, port, &flags, plan.as_bytes());
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["answers"][1]["evidence"][0]["source_sha256"], b);
    let requests = serde_json::to_string(&server.join().unwrap()).unwrap();
    for marker in [&a[..], &b, "/snapshots", "changed after capture"] {
        assert!(!requests.contains(marker));
    }
}
