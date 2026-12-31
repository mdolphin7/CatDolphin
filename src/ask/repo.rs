//! Search an immutable tree. Model responses never become paths or commands.
mod callers;
mod chat;
pub(crate) use chat::Chat;
mod changes;
mod infer;
mod integers;
mod rules;
use super::{Query, Result, Source, finish_run};
use crate::process::capture;
use catdolphin::Ledger;
pub(super) use changes::ask_changes;
pub(crate) use changes::changes;
pub(crate) use integers::IntegerMode;
pub(crate) use rules::{Rule, check_constants};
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
    #[serde(skip)]
    simple_prefix: bool,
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

const SEARCH_BYTES: usize = 65536;
const SOURCE_PATHS: &[&str] = &[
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
];

#[derive(Serialize)]
struct Lookup {
    base: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    inferred_focus: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison: Option<[Side; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    integer_comparison: Option<integers::Comparison>,
    retrieved: Vec<Row>,
    candidates: Vec<Candidate>,
    candidates_truncated: bool,
    #[serde(skip)]
    single_imports_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    caller_trace: Option<callers::Trace>,
}

async fn head(root: &Path) -> Result<String> {
    if !root.join(".git").exists() {
        return Err("expected a trusted Git root".into());
    }
    let mut git = Command::new("git");
    git.stdin(Stdio::null())
        .args(["rev-parse", "--verify", "HEAD^{commit}"]);
    Ok(capture(&mut git, root, 128).await?.trim().to_owned())
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Language {
    Python,
    Js,
}

#[derive(Default, clap::Args)]
#[group(id = "lookup_options", multiple = true)]
pub(crate) struct LookupOptions {
    /// Infer a function from adjacent words. Defaults to Python. Use =js for JavaScript and TypeScript.
    #[arg(long, value_enum, num_args = 0..=1, require_equals = true, default_missing_value = "python", requires = "repo")]
    infer_focus: Option<Language>,
    /// Require a whole ASCII identifier instead of a substring.
    #[arg(long, requires = "repo", conflicts_with = "callers")]
    whole_identifier: bool,
    /// Compare two explicit whole identifiers. Requires separate citations in answers.
    #[arg(long, requires = "repo", conflicts_with_all = ["callers", "infer_focus"])]
    also_focus: Option<String>,
    /// Follow direct Python return wrappers to their callers and tests.
    #[arg(long, requires = "repo")]
    callers: bool,
    /// Require HEAD to match this full commit ID for repository lookup.
    #[arg(long, requires = "repo")]
    lookup_head: Option<String>,
}

#[derive(Clone, Copy)]
enum Focus<'a> {
    Literal(&'a str),
    Question(&'a str, Language),
}

async fn search(
    root: &Path,
    focus: Focus<'_>,
    options: &LookupOptions,
    compare_integers: Option<IntegerMode>,
) -> Result<Lookup> {
    let base = head(root).await?;
    if options
        .lookup_head
        .as_ref()
        .is_some_and(|expected| *expected != base)
    {
        return Err("HEAD differs from the reviewed commit".into());
    }
    let mut remaining = SEARCH_BYTES;
    let inferred;
    let term = match focus {
        Focus::Literal(term) => term,
        Focus::Question(question, language) => {
            inferred = infer::select(root, &base, question, language, &mut remaining).await?;
            &inferred
        }
    };
    let second = options.also_focus.as_deref();
    let terms = [term, second.unwrap_or(term)];
    let pattern = if second.is_some() {
        Pattern::Whole(&terms)
    } else if options.whole_identifier {
        Pattern::Whole(&terms[..1])
    } else {
        Pattern::Literal(term)
    };
    let mut rows = grep_at(root, pattern, &base, &mut remaining).await?;
    let comparison = if let Some(other) = second {
        Some([side(&rows, term, other)?, side(&rows, other, term)?])
    } else {
        None
    };
    if matches!(focus, Focus::Question(_, Language::Js))
        && !rows.iter().any(|row| infer::js_definition(row, term))
    {
        return Err("no matching JS or TS declaration, supply --focus".into());
    }
    let (candidates, candidates_truncated) = candidates(&rows, term);
    // Grouped direct hints share the export cap but do not participate in caller chains.
    // Recheck the original cap only on overflow, before follow adds more rows.
    let single_imports_truncated =
        options.callers && candidates_truncated && candidates_in(&rows, term, None, false).1;
    let caller_trace = if options.callers {
        Some(callers::follow(root, &base, term, &mut rows, &mut remaining).await?)
    } else {
        None
    };
    let integer_comparison = if let Some(mode) = compare_integers {
        let sides = comparison
            .as_ref()
            .ok_or("integer comparison requires --also-focus")?;
        Some(integers::compare(root, &base, &rows, sides, &mut remaining, mode).await?)
    } else {
        None
    };
    Ok(Lookup {
        base,
        inferred_focus: matches!(focus, Focus::Question(..)).then(|| term.to_owned()),
        comparison,
        integer_comparison,
        retrieved: rows,
        candidates,
        candidates_truncated,
        single_imports_truncated,
        caller_trace,
    })
}

async fn search_at(root: &Path, term: &str, base: &str, remaining: &mut usize) -> Result<Vec<Row>> {
    grep_at(root, Pattern::Literal(term), base, remaining).await
}

// In the C locale these ranges cover ASCII punctuation except $ and _.
const DELIMITER: &str = "[[:space:]!-#%-/:-@[-^`{-~]";

fn whole_match(text: &str, term: &str) -> bool {
    text.split(|c: char| {
        c.is_ascii_whitespace()
            || c == '\x0b'
            || (c.is_ascii_punctuation() && !matches!(c, '$' | '_'))
    })
    .any(|word| word == term)
}

#[derive(Serialize)]
struct Side {
    identifier: String,
    evidence: Vec<usize>,
}

// Only exclusive hits count. A directly attached return can carry the value
// even when the identifier itself occurs only in the function header.
fn side(rows: &[Row], term: &str, other: &str) -> Result<Side> {
    let mut evidence = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if !row.matched || !whole_match(&row.excerpt, term) || whole_match(&row.excerpt, other) {
            continue;
        }
        evidence.push(index + 1);
        let header = row.excerpt.trim_end();
        let function = if row.path.ends_with(".py") {
            header.ends_with(':') && infer::definition(header) == Some(term)
        } else {
            header.ends_with('{') && infer::js_definition(row, term)
        };
        if function
            && let Some(next) = rows.get(index + 1)
            && next.path == row.path
            && next.line == row.line + 1
            && !next.matched
            && next.excerpt.starts_with([' ', '\t'])
            && next.excerpt.trim_start().starts_with("return ")
        {
            evidence.push(index + 2);
        }
    }
    if evidence.is_empty() {
        return Err("each identifier needs a separate matching line".into());
    }
    Ok(Side {
        identifier: term.to_owned(),
        evidence,
    })
}

#[derive(Clone, Copy)]
enum Pattern<'a> {
    Literal(&'a str),
    Whole(&'a [&'a str]),
    Rules(&'a [&'a str]),
}

async fn grep_at(
    root: &Path,
    pattern: Pattern<'_>,
    base: &str,
    remaining: &mut usize,
) -> Result<Vec<Row>> {
    grep_filtered(root, pattern, base, remaining, |_| true).await
}

async fn grep_filtered(
    root: &Path,
    pattern: Pattern<'_>,
    base: &str,
    remaining: &mut usize,
    include: fn(&str) -> bool,
) -> Result<Vec<Row>> {
    let context = !matches!(pattern, Pattern::Rules(_));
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
        if context { "-C3" } else { "-C0" },
    ]);
    match pattern {
        Pattern::Whole(terms) | Pattern::Rules(terms) => {
            grep.arg("-E");
            for name in terms {
                if name.len() > 256 || !identifier(name) {
                    return Err("expected an ASCII identifier of at most 256 bytes".into());
                }
                grep.arg("-e")
                    .arg(format!("(^|{DELIMITER}){name}({DELIMITER}|$)"));
            }
        }
        Pattern::Literal(term) => {
            grep.args(["-F", "-e", term]);
        }
    }
    grep.args([base, "--"]).args(SOURCE_PATHS);
    let raw = if context {
        capture(&mut grep, root, *remaining).await
    } else {
        crate::process::grep_output(&mut grep, root, *remaining).await
    }
    .map_err(|_| "no matches or search failed, narrow the focus and check the repository")?;
    *remaining -= raw.len();
    let mut rows = Vec::new();
    // Parse NUL-delimited fields before looking for line breaks in source text.
    let mut rest = raw.as_str();
    let prefix = format!("{base}:");
    let mut previous = None;
    let mut simple_prefix = false;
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
        // Excluded rows consume the Git byte budget, but never become excerpts.
        if !include(path) {
            continue;
        }
        // Remember gaps before dropping blank context. A strict caller question
        // cannot establish lexical context from a grep window mid-file.
        let line: usize = number.parse()?;
        simple_prefix = (line == 1 || (simple_prefix && previous == Some((path, line - 1))))
            && !text.contains(['\'', '"', '\\']);
        previous = Some((path, line));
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
            line,
            simple_prefix,
            excerpt: text.trim_end_matches('\r').into(),
            matched: match pattern {
                Pattern::Literal(term) => text.contains(term),
                Pattern::Whole(terms) | Pattern::Rules(terms) => {
                    terms.iter().any(|name| whole_match(text, name))
                }
            },
            cited: false,
        });
    }
    if context && !rows.iter().any(|r| r.matched) {
        return Err("no eligible matches".into());
    }
    Ok(rows)
}

#[derive(Serialize)]
pub(crate) struct Candidate {
    file: String,
    definition_line: usize,
    test: String,
    pub(crate) import_line: usize,
    assertion_line: usize,
    #[serde(skip)]
    ambiguous_module: bool,
}

pub(crate) fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Include Python 3.9 keywords for compatibility with the local verifier.
fn python_name(name: &str) -> bool {
    const KEYWORDS: &str = "False None True __peg_parser__ and as assert async await break class continue def del \
         elif else except finally for from global if import in is lambda nonlocal not or \
         pass raise return try while with yield";
    identifier(name) && !KEYWORDS.split_ascii_whitespace().any(|word| word == name)
}

fn python_binding(name: &str) -> bool {
    name != "__debug__" && python_name(name)
}

fn imported_paths(row: &Row, suffix: &str) -> Option<[String; 4]> {
    let module = row
        .excerpt
        .trim_end()
        .strip_prefix("from ")?
        .strip_suffix(suffix)?;
    module_paths(module)
}

// Only direct tests may import sibling names. Caller edges keep their exact binding.
fn grouped_import(row: &Row, name: &str) -> Option<[String; 4]> {
    let gap = [' ', '\t'];
    let (module, rest) = row
        .excerpt
        .strip_prefix("from")?
        .strip_prefix(gap)?
        .trim_start_matches(gap)
        .split_once(gap)?;
    let names = rest
        .trim_start_matches(gap)
        .strip_prefix("import")?
        .strip_prefix(gap)?;
    if !names.contains(',') || !module.split('.').all(python_name) {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    for item in names.split(',').map(|s| s.trim_matches(gap)) {
        if !python_binding(item) || !seen.insert(item) {
            return None;
        }
    }
    if !seen.contains(name) {
        return None;
    }
    module_paths(module)
}

pub(crate) fn module_paths(module: &str) -> Option<[String; 4]> {
    if !module.split('.').all(identifier) {
        return None;
    }
    let stem = module.replace('.', "/");
    Some([
        format!("{stem}.py"),
        format!("src/{stem}.py"),
        format!("{stem}/__init__.py"),
        format!("src/{stem}/__init__.py"),
    ])
}

// Only link visible lexical evidence. Never use a link as permission to execute a test.
fn candidates(rows: &[Row], name: &str) -> (Vec<Candidate>, bool) {
    candidates_in(rows, name, None, true)
}

fn candidates_in(
    rows: &[Row],
    name: &str,
    file: Option<&str>,
    grouped: bool,
) -> (Vec<Candidate>, bool) {
    let mut links = Vec::new();
    if !identifier(name) {
        return (links, false);
    }
    let definition = format!("def {name}(");
    let suffix = format!(" import {name}");
    let call_prefix = format!("{name}(");
    let assertion = |line: &str| {
        let line = line.trim_start();
        if let Some(expr) = line.strip_prefix("assert ") {
            return expr.starts_with(&call_prefix);
        }
        // Keep downstream caller searches and strict citation endpoints unchanged.
        if file.is_none()
            && let Some(args) = line
                .strip_prefix("self.assertTrue(")
                .or_else(|| line.strip_prefix("self.assertFalse("))
        {
            return args.trim_start().starts_with(&call_prefix)
                && args
                    .trim_end()
                    .strip_suffix(')')
                    .is_some_and(|inner| inner.trim_end().ends_with(')'));
        }
        let Some(args) = line.strip_prefix("self.assertEqual(").map(str::trim_start) else {
            return false;
        };
        args.starts_with(&call_prefix)
            || args.split_once(',').is_some_and(|(expected, actual)| {
                let literal = expected.trim_end();
                let digits = literal.strip_prefix(['-', '+']).unwrap_or(literal);
                !digits.is_empty()
                    && (digits == "0" || !digits.starts_with('0'))
                    && digits.bytes().all(|b| b.is_ascii_digit())
                    && actual.trim_start().starts_with(&call_prefix)
            })
    };
    // Git groups hits by file. Only consider assertions after the import in that file.
    for group in rows.chunk_by(|a, b| a.path == b.path) {
        let test = &group[0].path;
        let leaf = test.rsplit('/').next().unwrap_or_default();
        if !leaf.ends_with(".py") || !(leaf.starts_with("test_") || leaf.ends_with("_test.py")) {
            continue;
        }
        for import in group {
            let Some(paths) = imported_paths(import, &suffix).or_else(|| {
                if grouped {
                    grouped_import(import, name)
                } else {
                    None
                }
            }) else {
                continue;
            };
            let Some(call) = group
                .iter()
                .find(|row| row.line > import.line && assertion(&row.excerpt))
            else {
                continue;
            };
            for row in rows.iter().filter(|r| {
                file.is_none_or(|f| r.path == f)
                    && r.path != *test
                    && paths.contains(&r.path)
                    && r.excerpt.starts_with(&definition)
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
                    ambiguous_module: file.is_some()
                        && rows
                            .iter()
                            .any(|r| r.path != row.path && paths.contains(&r.path)),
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
    grouped: bool,
) -> Result<Candidate> {
    let mut remaining = SEARCH_BYTES;
    let rows = search_at(root, symbol, base, &mut remaining).await?;
    let (mut links, truncated) = candidates_in(&rows, symbol, None, grouped);
    if !truncated && matches!(links.as_slice(), [pair] if pair.file == file && pair.test == test) {
        return Ok(links.remove(0));
    }
    Err("expected one candidate matching the approved paths".into())
}

pub(crate) fn preview_pair(
    root: &Path,
    base: &str,
    symbol: &str,
    file: &str,
    test: &str,
) -> Result<Candidate> {
    let lookup = async {
        check_reviewed(root, base).await?;
        let candidate = confirm_pair(root, base, symbol, file, test, true).await?;
        check_reviewed(root, base).await?;
        Ok(candidate)
    };
    interruptible(async {
        tokio::time::timeout(Duration::from_secs(10), lookup)
            .await
            .map_err(|_| "task lookup timed out")?
    })?
    .ok_or_else(|| "task lookup interrupted".into())
}

fn lookup(
    root: &Path,
    literal: Option<&str>,
    question: &str,
    options: &LookupOptions,
    compare_integers: Option<IntegerMode>,
) -> Result<Lookup> {
    if let Some(other) = options.also_focus.as_deref()
        && literal.is_none_or(|term| term == other)
    {
        return Err(
            "--also-focus requires two distinct explicit identifiers (use --focus with ask)".into(),
        );
    }
    let selection = if let Some(language) = options.infer_focus {
        if question.trim().is_empty() || question.len() > 4096 {
            return Err("invalid question length".into());
        }
        if options.callers && matches!(language, Language::Js) {
            return Err("--callers requires Python inference".into());
        }
        if focus(question).is_some() || question.contains('`') {
            return Err("omit --infer-focus for an explicit symbol".into());
        }
        Focus::Question(question, language)
    } else {
        Focus::Literal(
            literal
                .or_else(|| focus(question))
                .ok_or("supply --focus with a symbol or error")?,
        )
    };
    if let Focus::Literal(term) = selection {
        if options.callers && !identifier(term) {
            return Err("--callers needs a Python symbol".into());
        }
        if term.trim().is_empty() || term.len() > 256 || term.chars().any(char::is_control) {
            return Err("invalid search focus".into());
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            search(root, selection, options, compare_integers),
        )
        .await
        .map_err(|_| "repository search timed out")?
    })
}

async fn check_reviewed(root: &Path, expected: &str) -> Result<()> {
    if tokio::time::timeout(Duration::from_secs(10), head(root)).await?? != expected {
        return Err("HEAD changed during review".into());
    }
    Ok(())
}

pub(crate) fn still_current(root: &Path, expected: &str) -> Result<bool> {
    Ok(interruptible(check_reviewed(root, expected))?.is_some())
}

fn interruptible<T>(check: impl Future<Output = Result<T>>) -> Result<Option<T>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        tokio::select! {
            biased;
            signal = tokio::signal::ctrl_c() => signal.map(|_| None).map_err(Into::into),
            checked = check => checked.map(Some),
        }
    })
}

pub(crate) fn locate(
    root: &Path,
    term: &str,
    options: &LookupOptions,
    compare_integers: Option<IntegerMode>,
) -> Result<()> {
    let result = lookup(root, Some(term), term, options, compare_integers)?;
    if let Some(expected) = &options.lookup_head
        && !still_current(root, expected)?
    {
        return Err("interrupted".into());
    }
    crate::publish_json(&result)
}

pub(super) fn ask(
    root: &Path,
    literal: Option<&str>,
    options: &LookupOptions,
    require_chain_citations: bool,
    query: Query,
    ledger: &mut Ledger,
) -> Result<()> {
    let result = lookup(root, literal, &query.question, options, None)?;
    answer(
        root,
        options,
        require_chain_citations,
        query,
        ledger,
        result,
        |receipt, _, _| crate::publish_json(&receipt),
    )
}

impl Lookup {
    fn chain(&self) -> Result<[usize; 2]> {
        self.caller_trace
            .as_ref()
            .filter(|_| !self.single_imports_truncated)
            .and_then(|trace| trace.endpoints(&self.retrieved))
            .ok_or_else(|| "expected one complete visible caller chain to a test assertion".into())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{reason}")]
struct MissingCitation {
    id: i64,
    reason: &'static str,
}

fn answer(
    root: &Path,
    options: &LookupOptions,
    require_chain_citations: bool,
    mut query: Query,
    ledger: &mut Ledger,
    mut result: Lookup,
    publish: impl FnOnce(serde_json::Value, &Ledger, i64) -> Result<()>,
) -> Result<()> {
    let required = require_chain_citations
        .then(|| result.chain())
        .transpose()?;
    let context = result
        .retrieved
        .iter()
        .map(|r| format!("{}:{} | {}", r.path, r.line, r.excerpt))
        .collect::<Vec<_>>()
        .join("\n");
    query.question.push_str(
        " Read from line 1. Cite supporting code and tests using the outer evidence numbers.",
    );
    let id = ledger.start("repo", None)?;
    let result = query
        .solve_checked(ledger, id, Source::new(&context, false), 512, async || {
            if let Some(expected) = &options.lookup_head {
                check_reviewed(root, expected).await?;
            }
            Ok(())
        })
        .and_then(|answer| {
            let Some(answer) = answer else {
                return Ok(None);
            };
            let cited = |line: usize| {
                answer.evidence.iter().any(|item| {
                    item.line == line
                        && context.lines().nth(line - 1) == Some(item.excerpt.as_str())
                })
            };
            if let Some(sides) = &result.comparison
                && !sides
                    .iter()
                    .all(|side| side.evidence.iter().copied().any(cited))
            {
                return Err("cite a complete observed line for each identifier".into());
            }
            if let Some(indices) = required {
                for index in indices {
                    if !cited(index + 1) {
                        return Err(MissingCitation {
                            id,
                            reason: "cite the complete source return and downstream assertion",
                        }
                        .into());
                    }
                }
            }
            for item in answer.evidence {
                result.retrieved[item.line - 1].cited = true;
            }
            let mut receipt = serde_json::to_value(result)?;
            receipt["run_id"] = json!(id);
            receipt["steps"] = json!(answer.steps);
            receipt["text"] = json!(answer.text);
            receipt["unreported_calls"] = json!(answer.unreported_calls);
            if let Some(expected) = &options.lookup_head
                && !still_current(root, expected)?
            {
                return Ok(None);
            }
            publish(receipt, ledger, id)?;
            Ok(Some(()))
        });
    finish_run(ledger, id, result)?.ok_or_else(|| "interrupted".into())
}

#[cfg(test)]
mod tests {
    use super::{Row, candidates, focus};

    #[test]
    fn git_and_report_agree_on_identifier_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("absent"))
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "--template=", "-q"]);
        let mut expected = Vec::new();
        for c in (' '..='~').chain(['\t', '\x0b', '\x0c', 'é', '中']) {
            let line = format!("{c}itemPrice{c}");
            std::fs::write(root.join(format!("{}.ts", c as u32)), &line).unwrap();
            if c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '$') {
                expected.push(line);
            }
        }
        git(&["add", "."]);
        let tree = git(&["write-tree"]);
        let mut remaining = super::SEARCH_BYTES;
        let rows = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::grep_at(
                root,
                super::Pattern::Whole(&["itemPrice"]),
                &tree,
                &mut remaining,
            ))
            .unwrap();
        assert_eq!(rows.len(), expected.len());
        assert!(
            rows.iter()
                .all(|r| r.matched && expected.contains(&r.excerpt))
        );
    }

    #[test]
    fn paired_evidence_excludes_shared_hits_and_unrelated_returns() {
        let mut rows = vec![
            row("a.py", 1, "def alpha():"),
            row("a.py", 2, "    return 5"),
            row("a.py", 3, "check(alpha, beta)"),
            row("a.py", 4, "beta = 7"),
        ];
        rows[1].matched = false;
        let first = |rows: &[Row]| super::side(rows, "alpha", "beta").unwrap().evidence;
        assert_eq!(first(&rows), [1, 2]);
        assert_eq!(super::side(&rows, "beta", "alpha").unwrap().evidence, [4]);
        assert!(super::side(&rows[..3], "beta", "alpha").is_err());
        rows[1].path = "other.py".into();
        assert_eq!(first(&rows), [1]);
        rows[1] = row("a.py", 3, "    return 5");
        rows[1].matched = false;
        assert_eq!(first(&rows), [1]);
    }

    fn row(path: &str, line: usize, text: &str) -> Row {
        Row {
            path: path.into(),
            line,
            excerpt: text.into(),
            simple_prefix: true,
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
    fn grouped_import_distinguishes_module_components_from_bindings() {
        let mut rows = [
            row("__debug__/rule.py", 1, "def ready(x):"),
            row("test_rule.py", 1, "from __debug__.rule import ready, LIMIT"),
            row("test_rule.py", 2, "assert ready(1)"),
        ];
        assert_eq!(candidates(&rows, "ready").0.len(), 1);
        rows[1].excerpt = "from __debug__.rule import ready, __debug__".into();
        assert!(candidates(&rows, "ready").0.is_empty());
        rows[0].path = "class/rule.py".into();
        rows[1].excerpt = "from class.rule import ready, LIMIT".into();
        assert!(candidates(&rows, "ready").0.is_empty());
    }

    #[test]
    fn grouped_imports_require_distinct_plain_names_and_direct_tests() {
        let mut rows = [
            row("rule.py", 1, "def ready(x):"),
            row("test_rule.py", 1, ""),
            row("test_rule.py", 2, "assert ready(1)"),
        ];
        for gap in ["\t", "  ", " \t "] {
            rows[1].excerpt = format!("from{gap}rule{gap}import{gap}ready, LIMIT");
            assert_eq!(candidates(&rows, "ready").0.len(), 1);
            rows[1].excerpt = format!("from rule import{gap}ready");
            assert!(candidates(&rows, "ready").0.is_empty());
        }
        for gap in ["", "\u{a0}"] {
            rows[1].excerpt = format!("from rule import{gap}LIMIT, ready");
            assert!(candidates(&rows, "ready").0.is_empty());
        }
        for names in [
            "ready, LIMIT",
            "A,ready, B",
            "LIMIT, ready",
            "ready,\tLIMIT",
        ] {
            rows[1].excerpt = format!("from rule import {names}");
            assert_eq!(candidates(&rows, "ready").0.len(), 1);
            assert!(
                super::candidates_in(&rows, "ready", Some("rule.py"), false)
                    .0
                    .is_empty()
            );
        }
        for names in [
            "ready_more, LIMIT",
            "other as ready, LIMIT",
            "ready, *",
            "ready, class",
            "ready,\u{a0}LIMIT",
            "ready,",
            "ready, ready",
            "(ready, LIMIT)",
        ] {
            rows[1].excerpt = format!("from rule import {names}");
            assert!(candidates(&rows, "ready").0.is_empty());
        }
    }

    #[test]
    fn predicate_assertions_link_only_direct_tests() {
        let mut rows = vec![
            row("rule.py", 1, "def ready(x):"),
            row("test_rule.py", 1, "from rule import ready"),
        ];
        for assertion in [
            "self.assertTrue(ready(7))",
            "  self.assertFalse( ready(0))",
            "self.assertTrue(ready(7) )",
            "self.assertFalse(ready(0)  ) ",
        ] {
            rows.push(row("test_rule.py", 2, assertion));
            assert_eq!(candidates(&rows, "ready").0.len(), 1);
            assert!(
                super::candidates_in(&rows, "ready", Some("rule.py"), false)
                    .0
                    .is_empty()
            );
            rows.pop();
        }
        for assertion in [
            "self.assertTrue(ready_more(7))",
            "self.assertFalse(other(ready(0)))",
            "self.assertTrue(ok, ready(1))",
            "# self.assertTrue(ready(1))",
            "self.assertTrue(ready(",
        ] {
            rows.push(row("test_rule.py", 2, assertion));
            assert!(candidates(&rows, "ready").0.is_empty());
            rows.pop();
        }
    }

    #[test]
    fn integer_first_assertions_preserve_ambiguity_and_require_a_direct_second_argument() {
        let mut rows = vec![
            row("calc.py", 1, "def total(x):"),
            row("test_a.py", 1, "from calc import total"),
            row("test_a.py", 2, "self.assertEqual(total(1), 0)"),
            row("test_b.py", 1, "from calc import total"),
        ];
        for text in [
            "self.assertEqual(0, total(1))",
            "  self.assertEqual( -12 ,total(2))",
            "self.assertEqual(+3, total(4))",
        ] {
            rows.push(row("test_b.py", 4, text));
            let (links, truncated) = candidates(&rows, "total");
            assert!(!truncated);
            assert_eq!(links.len(), 2);
            assert_eq!(links[1].assertion_line, 4);
            rows.pop();
        }
        for text in [
            "self.assertEqual(1, 1, total(2))",
            "self.assertEqual(0, wrap(total(2)))",
            "self.assertEqual(0, total_more(1))",
            "self.assertEqual(-, total(2))",
            "self.assertEqual(01, total(2))",
            "self.assertEqual(other(0, total(2)), 3)",
            "# self.assertEqual(0, total(2))",
        ] {
            rows.push(row("test_b.py", 4, text));
            assert_eq!(candidates(&rows, "total").0.len(), 1);
            rows.pop();
        }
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
