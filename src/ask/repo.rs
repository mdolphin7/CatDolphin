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
    let rows = search_at(root, term, &base).await?;
    Ok((base, rows))
}

async fn search_at(root: &Path, term: &str, base: &str) -> Result<Vec<Row>> {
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
        base,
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
    Ok(rows)
}

#[derive(Serialize)]
struct Candidate {
    file: String,
    definition_line: usize,
    test: String,
    import_line: usize,
    assertion_line: usize,
}

pub(crate) fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Only link visible lexical evidence. Never use a link as permission to execute a test.
fn candidates(rows: &[Row], name: &str) -> (Vec<Candidate>, bool) {
    let mut links = Vec::new();
    if !identifier(name) {
        return (links, false);
    }
    let definition = format!("def {name}(");
    let suffix = format!(" import {name}");
    let assertions = [
        format!("assert {name}("),
        format!("self.assertEqual({name}("),
    ];
    // Git groups hits by file. Only consider assertions after the import in that file.
    for group in rows.chunk_by(|a, b| a.path == b.path) {
        let test = &group[0].path;
        let leaf = test.rsplit('/').next().unwrap_or_default();
        if !leaf.ends_with(".py") || !(leaf.starts_with("test_") || leaf.ends_with("_test.py")) {
            continue;
        }
        for import in group {
            let Some(module) = import
                .excerpt
                .trim_end()
                .strip_prefix("from ")
                .and_then(|s| s.strip_suffix(&suffix))
            else {
                continue;
            };
            if !module.split('.').all(identifier) {
                continue;
            }
            let Some(call) = group.iter().find(|row| {
                row.line > import.line
                    && assertions
                        .iter()
                        .any(|start| row.excerpt.trim_start().starts_with(start))
            }) else {
                continue;
            };
            let stem = module.replace('.', "/");
            let paths = [
                format!("{stem}.py"),
                format!("src/{stem}.py"),
                format!("{stem}/__init__.py"),
                format!("src/{stem}/__init__.py"),
            ];
            for row in rows.iter().filter(|r| {
                r.path != *test && paths.contains(&r.path) && r.excerpt.starts_with(&definition)
            }) {
                if links.len() == 32 {
                    return (links, true);
                }
                links.push(Candidate {
                    file: row.path.clone(),
                    definition_line: row.line,
                    test: test.clone(),
                    import_line: import.line,
                    assertion_line: call.line,
                });
            }
        }
    }
    (links, false)
}

// Called only after the operator plan has pinned both paths and the commit.
pub(crate) async fn confirm_pair(
    root: &Path,
    base: &str,
    symbol: &str,
    file: &str,
    test: &str,
) -> Result<()> {
    let rows = search_at(root, symbol, base).await?;
    let (links, truncated) = candidates(&rows, symbol);
    if !truncated && matches!(links.as_slice(), [pair] if pair.file == file && pair.test == test) {
        return Ok(());
    }
    Err("expected one candidate matching the approved paths".into())
}

fn lookup(root: &Path, term: &str) -> Result<(String, Vec<Row>)> {
    if term.trim().is_empty() || term.len() > 256 || term.chars().any(char::is_control) {
        return Err("invalid search focus".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), search(root, term))
            .await
            .map_err(|_| "repository search timed out")?
    })
}

pub(crate) fn locate(root: &Path, term: &str) -> Result<()> {
    let (base, rows) = lookup(root, term)?;
    let (links, truncated) = candidates(&rows, term);
    crate::publish_json(&json!({
        "base":base, "retrieved":rows, "candidates":links, "candidates_truncated":truncated,
    }))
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
    let (base, mut rows) = lookup(root, term)?;
    let (links, truncated) = candidates(&rows, term);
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
                "retrieved": rows, "candidates":links, "candidates_truncated":truncated,
            }))?;
            Ok(Some(()))
        });
    finish_run(ledger, id, result)?.ok_or_else(|| "interrupted".into())
}

#[cfg(test)]
mod tests {
    use super::{Row, candidates, focus};

    fn row(path: &str, line: usize, text: &str) -> Row {
        Row {
            path: path.into(),
            line,
            excerpt: text.into(),
            matched: true,
            cited: false,
        }
    }

    #[test]
    fn pairs_require_a_direct_import_and_a_later_assertion_in_the_same_test() {
        let mut rows = vec![
            row("old/calc.py", 1, "def bill_total(x):"),
            row("src/pkg/calc.py", 5, "def bill_total(x):"),
            row("src/pkg/calc.py", 6, "    def bill_total(x):"),
            row("pkg/calc.py", 1, "def bill_total_extra(x):"),
            row("tests/test_old.py", 3, "    assert bill_total(7) == 10"),
            row("tests/test_old.py", 4, "from pkg.calc import bill_total"),
            row("tests/calc_test.py", 1, "from pkg.calc import bill_total"),
            row("tests/calc_test.py", 2, "    # assert bill_total(7) == 10"),
            row(
                "tests/calc_test.py",
                3,
                "    assert bill_total_extra(7) == 10",
            ),
        ];
        assert!(candidates(&rows, "bill_total").0.is_empty());
        rows.push(row(
            "tests/calc_test.py",
            4,
            "    self.assertEqual(bill_total(7), 10)",
        ));
        let (pairs, truncated) = candidates(&rows, "bill_total");
        assert!(!truncated);
        assert_eq!(pairs.len(), 1);
        let pair = &pairs[0];
        assert_eq!(pair.file, "src/pkg/calc.py");
        assert_eq!(pair.test, "tests/calc_test.py");
        assert_eq!(
            (pair.definition_line, pair.import_line, pair.assertion_line),
            (5, 1, 4)
        );
        rows.push(row("pkg/calc.py", 7, "def bill_total(x):"));
        assert_eq!(candidates(&rows, "bill_total").0.len(), 2);
        assert!(candidates(&rows, "bill_total(").0.is_empty());
    }

    #[test]
    fn package_initializers_and_modules_remain_distinct_candidates() {
        let mut rows = vec![
            row("test_calc.py", 1, "from pkg.calc import bill_total"),
            row("test_calc.py", 2, "assert bill_total(1) == 1"),
        ];
        let paths = [
            "pkg/calc/__init__.py",
            "src/pkg/calc/__init__.py",
            "pkg/calc.py",
            "src/pkg/calc.py",
        ];
        for path in paths {
            rows.push(row(path, 3, "def bill_total(x):"));
        }
        let (pairs, truncated) = candidates(&rows, "bill_total");
        assert!(!truncated);
        assert_eq!(
            pairs.iter().map(|p| p.file.as_str()).collect::<Vec<_>>(),
            paths
        );
    }

    #[test]
    fn ambiguous_candidates_are_bounded_and_explicit() {
        let mut rows = vec![row("lib.py", 1, "def convert(x):")];
        for i in 0..33 {
            let path = format!("test_{i}.py");
            rows.push(row(&path, 1, "from lib import convert"));
            rows.push(row(&path, 2, "assert convert(1) == 2"));
        }
        let (pairs, truncated) = candidates(&rows, "convert");
        assert_eq!(pairs.len(), 32);
        assert!(truncated);
        assert!(!candidates(&rows[..65], "convert").1);
    }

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
