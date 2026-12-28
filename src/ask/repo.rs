//! Search an immutable tree. Model responses never become paths or commands.
use super::{Query, Result, Source, finish_run};
use crate::process::capture;
use catdolphin::Ledger;
use serde::Serialize;
use serde_json::json;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

#[derive(Serialize)]
struct Row {
    path: String,
    line: usize,
    excerpt: String,
    matched: bool,
    cited: bool,
}

fn focus(question: &str) -> Option<&str> {
    if let Some((_, rest)) = question.split_once('`') {
        return rest.split_once('`').map(|(literal, _)| literal);
    }
    question
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find(|word| {
            word.contains('_')
                && !word.starts_with(|c: char| c.is_ascii_digit())
                && word.bytes().any(|b| b.is_ascii_alphanumeric())
        })
}

async fn search(root: &Path, term: &str) -> Result<(String, Vec<Row>)> {
    if !root.join(".git").exists() {
        return Err("expected a trusted Git root".into());
    }
    let mut git = Command::new("git");
    git.stdin(Stdio::null())
        .args(["rev-parse", "--verify", "HEAD^{commit}"]);
    let base = capture(&mut git, root, 128).await?.trim().to_owned();
    let mut grep = Command::new("git");
    grep.stdin(Stdio::null()).args([
        "--no-pager",
        "grep",
        "--no-color",
        "--no-column",
        "--no-textconv",
        "--full-name",
        "-n",
        "-z",
        "-I",
        "-F",
        "-C3",
        "-e",
        term,
        &base,
        "--",
        "*.rs",
        "*.py",
        "*.go",
        "*.js",
        "*.ts",
        "*.tsx",
        "*.java",
        "*.cs",
        "*.cpp",
        "*.h",
        ":(exclude,glob)**/.*",
        ":(exclude,glob)**/.*/**",
    ]);
    let raw = capture(&mut grep, root, 65536)
        .await
        .map_err(|_| "no matches or search failed, narrow the focus and check the repository")?;
    let mut rows = Vec::new();
    // Parse NUL-delimited fields before looking for line breaks in source text.
    let mut rest = raw.as_str();
    let prefix = format!("{base}:");
    while !rest.is_empty() {
        rest = rest.strip_prefix("--\n").unwrap_or(rest);
        let (name, fields) = rest.split_once('\0').ok_or("invalid Git path")?;
        let path = name
            .strip_prefix(&prefix)
            .ok_or("unexpected Git revision")?;
        let (number, fields) = fields.split_once('\0').ok_or("invalid Git line")?;
        let (text, tail) = fields
            .split_once('\n')
            .ok_or("missing Git record boundary")?;
        rest = tail;
        if path.split('/').any(|part| part.starts_with('.')) || text.trim().is_empty() {
            continue;
        }
        if path.chars().any(char::is_control)
            || text.contains('\0')
            || path.len() + text.len() > 480
        {
            return Err("unsupported path or long context line".into());
        }
        rows.push(Row {
            path: path.into(),
            line: number.parse()?,
            excerpt: text.trim_end_matches('\r').into(),
            matched: text.contains(term),
            cited: false,
        });
    }
    if !rows.iter().any(|r| r.matched) {
        return Err("no eligible matches".into());
    }
    Ok((base, rows))
}

pub(super) fn ask(
    root: &Path,
    literal: Option<&str>,
    mut query: Query,
    ledger: &mut Ledger,
) -> Result<()> {
    let term = literal
        .or_else(|| focus(&query.question))
        .ok_or("supply --focus with a symbol or error")?;
    if term.trim().is_empty() || term.len() > 256 || term.chars().any(char::is_control) {
        return Err("invalid search focus".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (base, mut rows) = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), search(root, term))
            .await
            .map_err(|_| "repository search timed out")?
    })?;
    drop(rt);
    let context = rows
        .iter()
        .map(|r| format!("{}:{} | {}", r.path, r.line, r.excerpt))
        .collect::<Vec<_>>()
        .join("\n");
    query.question.push_str(
        " Read from line 1. Cite supporting code and tests using the outer evidence numbers.",
    );
    let id = ledger.start("repo", None)?;
    let result = query
        .solve(ledger, id, Source::new(&context, false), 512)
        .and_then(|answer| {
            let Some(answer) = answer else {
                return Ok(None);
            };
            for item in answer.evidence {
                rows[item.line - 1].cited = true;
            }
            crate::publish_json(&json!({
                "run_id": id, "base": base, "steps": answer.steps,
                "text": answer.text, "unreported_calls": answer.unreported_calls,
                "retrieved": rows,
            }))?;
            Ok(Some(()))
        });
    finish_run(ledger, id, result)?.ok_or_else(|| "interrupted".into())
}

#[cfg(test)]
mod tests {
    use super::focus;

    #[test]
    fn infer_private_names_without_truncating_the_identifier() {
        for name in ["_helper", "__init__", "_page_count", "_2", "page_count"] {
            let question = format!("Why does {name}() fail?");
            assert_eq!(focus(&question), Some(name));
        }
        assert_eq!(focus("_ 2_bad ___"), None);
        assert_eq!(focus("page_count failed in `QueueFull`"), Some("QueueFull"));
    }
}
