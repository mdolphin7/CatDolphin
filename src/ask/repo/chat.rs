//! A bounded terminal session. Only explicit follow-ups reuse a search term.
use super::{Focus, Language, Ledger, LookupOptions, Query, Result, answer, focus, head, search};
use std::{
    io::{self, BufRead, IsTerminal, Read},
    num::NonZeroU16,
    path::PathBuf,
    time::Duration,
};
use tokio::time::timeout;

#[derive(clap::Args)]
pub(crate) struct Chat {
    /// Trusted synthetic Git root. Only committed source is searched.
    #[arg(long)]
    repo: PathBuf,
    /// Trusted local OpenAI-compatible model.
    #[arg(long)]
    model: String,
    #[arg(long, default_value = "11434")]
    port: NonZeroU16,
}

// A blocking stdin read must not hold up runtime shutdown on Ctrl+C.
async fn read_line() -> Result<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new().spawn(move || {
        let mut line = String::new();
        let read = io::stdin().lock().take(4098).read_line(&mut line);
        let _ = tx.send(read.map(|_| line));
    })?;
    tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => {signal?; Err("interrupted".into())},
        line = rx => Ok(line??),
    }
}

fn select(question: &str) -> Result<Focus<'_>> {
    if question.contains('`') {
        if question.matches('`').count() == 2
            && let Some(term) = focus(question)
            && !term.trim().is_empty()
            && term.len() <= 256
        {
            return Ok(Focus::Literal(term));
        }
        return Err("quote exactly one nonempty search term".into());
    }
    let mut names = question
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| focus(word).is_some());
    match names.next() {
        Some(name) if name.len() <= 256 && names.all(|other| other == name) => {
            Ok(Focus::Literal(name))
        }
        Some(_) => Err("choose one search term using backticks".into()),
        None => Ok(Focus::Question(question, Language::Python)),
    }
}

fn turn<'a>(question: &'a str, previous: Option<&'a str>) -> Result<(Focus<'a>, String)> {
    let trimmed = question.trim();
    if !trimmed.starts_with('/') {
        return Ok((select(question)?, question.to_owned()));
    }
    let rest = trimmed
        .strip_prefix("/follow ")
        .ok_or("use /follow QUESTION, /clear or /quit")?;
    let term = previous.ok_or("ask a question before using /follow")?;
    Ok((
        Focus::Literal(term),
        format!("{term} {}", rest.trim_start()),
    ))
}

impl Chat {
    pub(crate) fn execute(self, ledger: &mut Ledger, json: bool) -> Result<()> {
        if !crate::model::valid_name(&self.model) {
            return Err("invalid model name".into());
        }
        let root = self.repo.canonicalize()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let limit = Duration::from_secs(10);
        let base = rt.block_on(async { timeout(limit, head(&root)).await })??;
        let interactive = !json && io::stdin().is_terminal();
        if interactive {
            crate::output::warn(format!(
                "Read-only at {base}. 32 lines. /follow QUESTION reuses the last search term. /clear forgets it. /quit exits.\n"
            ));
        }
        let options = LookupOptions {
            lookup_head: Some(base),
            ..Default::default()
        };
        let mut topic: Option<String> = None;
        for _ in 0..32 {
            if interactive {
                crate::output::warn("catd> ".into());
            }
            let line = rt.block_on(read_line())?;
            let question = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(&line);
            if question.len() > 4096 || question.chars().any(char::is_control) {
                return Err("expected one question of at most 4096 bytes".into());
            }
            if line.is_empty() || question.trim() == "/quit" {
                break;
            }
            if question.trim().is_empty() {
                continue;
            }
            let previous = topic.take();
            if question.trim() == "/clear" {
                continue;
            }
            let (selection, prompt) = match turn(question, previous.as_deref()) {
                Err(error) if interactive => {
                    crate::output::warn(format!("{error}\n"));
                    continue;
                }
                other => other?,
            };
            let query = Query {
                question: prompt,
                model: self.model.clone(),
                port: self.port,
                compare: false,
                verbatim: false,
                propose: false,
                check_json: false,
                stream: false,
                max_steps: 6,
                max_output_tokens: Some(1024),
                timeout_secs: 45,
            };
            query.validate()?;
            let result = rt.block_on(async {
                tokio::select! {
                    biased;
                    signal = tokio::signal::ctrl_c() => { signal?; Err("interrupted".into()) },
                    found = timeout(limit, search(&root, selection, &options, None)) => found?,
                }
            });
            let result = match result {
                Err(e) if e.is::<super::infer::NoFocus>() => {
                    if !interactive {
                        return Err("cannot infer a unique Python name, restart with a literal in backticks".into());
                    }
                    crate::output::warn(
                        "Cannot infer a unique Python name. Retry with a literal in backticks.\n"
                            .into(),
                    );
                    continue;
                }
                other => other?,
            };
            let next = match selection {
                Focus::Literal(term) => Some(term.to_owned()),
                Focus::Question(..) => result.inferred_focus.clone(),
            };
            answer(
                &root,
                &options,
                false,
                query,
                ledger,
                result,
                |receipt, ledger, id| display(receipt, ledger, id, json),
            )?;
            topic = next;
        }
        Ok(())
    }
}

fn display(mut receipt: serde_json::Value, ledger: &Ledger, id: i64, json: bool) -> Result<()> {
    let usage = ledger.status_for_runs(&[id])?.totals;
    if json {
        receipt["usage"] = serde_json::to_value(usage)?;
        return crate::publish_json(&receipt);
    }
    let mut text = format!(
        "{}\n",
        receipt["text"]
            .as_str()
            .ok_or("missing answer")?
            .escape_debug()
    );
    for row in receipt["retrieved"].as_array().ok_or("missing evidence")? {
        if row["cited"] == true {
            let path = row["path"].as_str().ok_or("missing path")?;
            text.push_str(&format!("  {}:{}\n", path.escape_debug(), row["line"]));
        }
    }
    text.push_str(&format!(
        "Run {id} | {} reported tokens | {} calls | {} missing usage reports\n",
        usage.input + usage.output,
        usage.calls + usage.unreported_calls,
        usage.unreported_calls
    ));
    crate::output::publish(text.into_bytes(), ())?;
    Ok(())
}
