//! A bounded terminal session. Only explicit follow-ups reuse a search term.
use super::{
    Focus, Language, Ledger, Lookup, LookupOptions, Query, Result, answer, focus, head, search,
};
use crate::ask::{Answer, Documents, snapshot};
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
    #[arg(long, required_unless_present = "file", conflicts_with = "file")]
    repo: Option<PathBuf>,
    /// Repeat for two to four UTF-8 documents captured once per session.
    #[arg(long, required_unless_present = "repo", conflicts_with_all = ["changes_since", "expect_head"])]
    file: Vec<PathBuf>,
    /// Require one selected document row per question and a literal answer from it.
    #[arg(long, requires = "file", conflicts_with = "repo")]
    extract: bool,
    /// Read exactly 2-8 extraction questions from piped stdin and deliver one JSON report.
    #[arg(long, requires = "extract", conflicts_with = "repo", value_parser = clap::value_parser!(u8).range(2..=8))]
    batch: Option<u8>,
    /// Review only changes from this full base commit. Preview both IDs with catd changes first.
    #[arg(long, requires = "expect_head")]
    changes_since: Option<String>,
    /// Require the exact reviewed HEAD for change questions.
    #[arg(long, requires = "changes_since")]
    expect_head: Option<String>,
    /// Trusted local OpenAI-compatible model.
    #[arg(long)]
    model: String,
    #[arg(long, default_value = "11434")]
    port: NonZeroU16,
}

// A blocking stdin read must not hold up runtime shutdown on Ctrl+C.
async fn read_line() -> Result<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new().spawn(move || {
        let mut line = String::new();
        let read = io::stdin().lock().take(4098).read_line(&mut line);
        let _ = tx.send(read.map(|_| line));
    })?;
    let mut line = rx.await??;
    if line.is_empty() {
        return Ok(None);
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    if line.len() > 4096 || line.chars().any(char::is_control) {
        return Err("expected one question of at most 4096 bytes".into());
    }
    Ok(Some(line))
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

fn turn<'a>(
    question: &'a str,
    previous: Option<&'a (String, bool)>,
) -> Result<(Focus<'a>, Option<String>, bool)> {
    let trimmed = question.trim();
    if !trimmed.starts_with('/') {
        return Ok((select(question)?, Some(question.to_owned()), false));
    }
    if let Some(name) = trimmed.strip_prefix("/trace ") {
        let name = name.trim_start();
        if name.len() > 256 || !super::identifier(name) {
            return Err("expected one Python identifier after /trace".into());
        }
        return Ok((Focus::Literal(name), None, true));
    }
    let rest = trimmed
        .strip_prefix("/follow ")
        .ok_or("use /trace SYMBOL, /follow QUESTION, /clear or /quit")?;
    let (term, strict) = previous.ok_or("ask a question before using /follow")?;
    Ok((
        Focus::Literal(term),
        Some(format!("{term} {}", rest.trim_start())),
        *strict,
    ))
}

fn questions(
    rt: &tokio::runtime::Runtime,
    interactive: bool,
) -> impl Iterator<Item = Result<String>> {
    (0..32)
        .map_while(move |_| {
            if interactive {
                crate::output::warn("catd> ".into());
            }
            let read = rt.block_on(async {
                tokio::select! {
                    biased;
                    signal = tokio::signal::ctrl_c() => {signal?; Err("interrupted".into())},
                    line = read_line() => line,
                }
            });
            let line = match read.transpose()? {
                Ok(line) => line,
                Err(err) => return Some(Err(err)),
            };
            (line.trim() != "/quit").then_some(Ok(line))
        })
        .filter(|item| !matches!(item, Ok(line) if line.trim().is_empty()))
}

fn batch_question_error(
    error: Box<dyn std::error::Error>,
    id: i64,
    position: usize,
) -> Box<dyn std::error::Error> {
    if error.is::<crate::ask::SourceOnStderr>() {
        return error;
    }
    format!("batch {id} question {position}: {error}").into()
}

fn selected_question(rest: &str) -> Result<(&str, &str)> {
    let (numbers, prompt) = rest.split_once(' ').ok_or("expected /rows 1,2 QUESTION")?;
    if prompt.trim_start().starts_with('/') {
        return Err("expected a question after the row selection".into());
    }
    Ok((numbers, prompt))
}

fn uncited_rows(answer: &Answer, selection: Option<&[usize]>) -> Vec<usize> {
    selection
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|index| {
            !answer
                .evidence
                .iter()
                .any(|e| e.origin.as_ref().and_then(|o| o.index) == Some(*index))
        })
        .collect()
}

fn document_receipt(answer: &Answer, selection: Option<&[usize]>) -> Result<serde_json::Value> {
    let mut receipt = serde_json::to_value(answer)?;
    if let Some(rows) = selection {
        receipt["selected_rows"] = serde_json::to_value(rows)?;
        receipt["observed_rows"] = serde_json::to_value(&answer.observed_rows)?;
        receipt["uncited_rows"] = serde_json::to_value(uncited_rows(answer, selection))?;
    }
    Ok(receipt)
}

fn display_documents(
    answer: &Answer,
    ledger: &Ledger,
    json: bool,
    selection: Option<&[usize]>,
) -> Result<()> {
    let usage = ledger.status_for_runs(&[answer.run_id])?.totals;
    if json {
        let mut receipt = document_receipt(answer, selection)?;
        receipt["usage"] = serde_json::to_value(usage)?;
        return crate::publish_json(&receipt);
    }
    let mut text = format!("{}\n", answer.text.escape_debug());
    for item in &answer.evidence {
        let origin = item.origin.as_ref().ok_or("missing file number")?;
        text.push_str("  ");
        if let Some(index) = origin.index {
            text.push_str(&format!("[{index}] "));
        }
        text.push_str(&format!(
            "File {}:{} | {:?}\n",
            origin.file, item.line, item.excerpt
        ));
    }
    if let Some(rows) = selection {
        text.push_str(&format!(
            "Observed rows: {:?} of {rows:?} selected\n",
            answer.observed_rows
        ));
    }
    let uncited = uncited_rows(answer, selection);
    if !uncited.is_empty() {
        text.push_str(&format!("Selected rows not cited: {uncited:?}\n"));
    }
    text.push_str(&crate::output::usage_line(answer.run_id, &usage));
    crate::output::publish(text.into_bytes(), ())?;
    Ok(())
}

// Only run IDs and citation coordinates survive a turn. Never replay them to the model.
#[derive(Default)]
struct DocumentSummary {
    runs: Vec<i64>,
    cited: crate::ask::document_preview::Citations,
}

impl DocumentSummary {
    fn record(&mut self, answer: &Answer) {
        self.runs.push(answer.run_id);
        for item in &answer.evidence {
            if let Some(origin) = &item.origin {
                let runs = self.cited.entry((origin.file, item.line)).or_default();
                if runs.last() != Some(&answer.run_id) {
                    runs.push(answer.run_id);
                }
            }
        }
    }

    fn publish(&self, docs: &Documents<'_>, ledger: &Ledger) -> Result<()> {
        if self.runs.len() < 2 {
            return Ok(());
        }
        let status = ledger.status_for_runs(&self.runs)?;
        if status.runs.len() != self.runs.len() || status.active != 0 {
            return Err("incomplete document session accounting".into());
        }
        let answered = status
            .runs
            .iter()
            .filter(|r| r.state == "succeeded")
            .count();
        let usage = status.totals;
        let mut text = format!(
            "Document session | {answered}/{} answered | {} reported tokens | {} calls | {} missing usage reports\n",
            self.runs.len(),
            usage.input + usage.output,
            usage.calls + usage.unreported_calls,
            usage.unreported_calls
        );
        for file in 1..=docs.files.len() {
            let lines: Vec<_> = self
                .cited
                .range((file, 0)..=(file, usize::MAX))
                .map(|(&(_, line), _)| line)
                .collect();
            text.push_str(&format!("  File {file} cited lines: {lines:?}\n"));
        }
        docs.check_outputs()?;
        crate::output::publish(text.into_bytes(), ())?;
        Ok(())
    }
}

impl Chat {
    pub(crate) fn sources(&self) -> &[PathBuf] {
        &self.file
    }

    pub(crate) fn check_outputs(&self) -> Result<()> {
        if self.repo.is_none() && !(2..=4).contains(&self.file.len()) {
            return Err("provide two to four --file arguments for document chat".into());
        }
        self.file
            .iter()
            .try_for_each(|path| snapshot::check_path(path))
    }

    fn query(&self, question: String) -> Result<Query> {
        let query = Query {
            question,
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
        Ok(query)
    }

    fn batch_entry(&self, docs: &Documents<'_>, line: &str) -> Result<(usize, Query)> {
        let rest = line
            .trim()
            .strip_prefix("/rows ")
            .ok_or("expected /rows NUMBER QUESTION")?;
        let (numbers, prompt) = selected_question(rest.trim_start())?;
        Ok((docs.extraction_index(numbers)?, self.query(prompt.into())?))
    }

    async fn read_batch(&self, docs: &Documents<'_>, count: u8) -> Result<Vec<(usize, Query)>> {
        let mut plan = Vec::new();
        for position in 1..=count {
            let read_question = async || -> Result<String> {
                read_line()
                    .await
                    .map_err(|e| format!("batch question {position}: {e}"))?
                    .ok_or_else(|| format!("missing batch question {position} of {count}").into())
            };
            let mut line = read_question().await?;
            if position == 1
                && let Some(expected) = line.strip_prefix("/snapshots ")
            {
                // An earlier file can shift global rows even if it has no selected evidence.
                if expected != docs.hashes.join(" ") {
                    return Err("document snapshots differ from the reviewed batch, check files and row numbers".into());
                }
                line = read_question().await?;
            }
            let entry = self
                .batch_entry(docs, &line)
                .map_err(|e| format!("batch question {position}: {e}"))?;
            plan.push(entry);
        }
        if read_line()
            .await
            .map_err(|e| format!("checking EOF after batch question {count}: {e}"))?
            .is_some()
        {
            return Err("extra input after extraction batch".into());
        }
        Ok(plan)
    }

    fn extract_batch(&self, ledger: &mut Ledger, count: u8) -> Result<()> {
        use serde_json::json;
        if io::stdin().is_terminal() || !self.extract || self.repo.is_some() {
            return Err("supply an explicit extraction batch on piped stdin".into());
        }
        let docs = Documents::open(&self.file)?;
        // Keep cancellation observable between independent turns and during delivery.
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let mut interrupt = Box::pin(tokio::signal::ctrl_c());
        let plan = rt.block_on(async {
            tokio::select! {
                biased;
                signal = &mut interrupt => { signal?; Err("extraction batch interrupted".into()) },
                input = timeout(Duration::from_secs(10), self.read_batch(&docs, count)) => {
                    input.map_err(|_| "batch input timed out, close stdin after the last question")?
                }
            }
        })?;
        docs.check_outputs()?;
        let interrupt = rt.spawn(interrupt);
        let id = ledger.start("extraction_batch", None)?;
        let mut batch = crate::ask::DocumentBatch { id, interrupt };
        let result: Result<()> = (|| {
            let mut answers = Vec::new();
            let mut ids = Vec::new();
            for (position, (index, query)) in plan.into_iter().enumerate() {
                batch.check()?;
                docs.check_outputs()?;
                docs.ask(
                    query,
                    Some(&[index]),
                    true,
                    Some(&mut batch),
                    ledger,
                    |answer, _| {
                        ids.push(answer.run_id);
                        answers.push(document_receipt(answer, Some(&[index]))?);
                        Ok(())
                    },
                )
                .map_err(|e| batch_question_error(e, id, position + 1))?;
            }
            let status = ledger.status_for_runs(&ids)?;
            if status.runs.len() != usize::from(count) || !status.runs.iter().map(|r| r.id).eq(ids)
            {
                return Err("incomplete extraction batch".into());
            }
            for (answer, run) in answers.iter_mut().zip(status.runs) {
                if run.parent != Some(id) || run.state != "succeeded" {
                    return Err("inconsistent extraction batch".into());
                }
                answer["usage"] = json!(run.usage);
            }
            let report = json!({"run_id":id,"answers":answers,"usage":status.totals});
            docs.check_outputs()?;
            batch.check()?;
            let mut bytes = serde_json::to_vec(&report)?;
            bytes.push(b'\n');
            let signal = batch.interrupt.abort_handle();
            crate::output::publish_cancellable(bytes, (), move || signal.is_finished()).map_err(
                |e| format!("batch {id} delivery failed: {e}. Discard incomplete output"),
            )?;
            Ok(())
        })();
        batch.finish(ledger, result)
    }

    pub(crate) fn execute(self, ledger: &mut Ledger, json: bool) -> Result<()> {
        if !crate::model::valid_name(&self.model) {
            return Err("invalid model name".into());
        }
        if let Some(count) = self.batch {
            return self.extract_batch(ledger, count);
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let interactive = !json && io::stdin().is_terminal();
        let Some(repo) = &self.repo else {
            let docs = Documents::open(&self.file)?;
            if interactive {
                crate::output::warn(format!(
                    "{} file snapshots in argument order. Local /find TEXT, /links 1,2 or /rows 1,2 for a source brief. Focus one question with /rows 1,2 QUESTION. 32 lines. /quit exits.\n",
                    self.file.len()
                ));
            }
            let mut summary = DocumentSummary::default();
            for question in questions(&rt, interactive) {
                let question = question?;
                docs.check_outputs()?;
                if let Some(numbers) = question.trim().strip_prefix("/links ") {
                    docs.links(numbers.trim_start(), json)?;
                    continue;
                }
                if let Some(needle) = question.trim().strip_prefix("/find ") {
                    docs.find(needle.trim_start(), json)?;
                    continue;
                }
                let selection = question.trim().strip_prefix("/rows ").map(str::trim_start);
                let (selection, prompt) = match selection {
                    Some(numbers) if !numbers.contains(' ') => {
                        docs.brief(numbers, &summary.cited, json)?;
                        continue;
                    }
                    Some(rest) => {
                        let (numbers, prompt) = selected_question(rest)?;
                        (
                            Some(crate::ask::source::row_numbers(numbers, docs.total)?),
                            prompt,
                        )
                    }
                    None if question.trim_start().starts_with('/') => {
                        return Err(
                            "use /find TEXT, /links 1,2, /rows 1,2 QUESTION or /quit".into()
                        );
                    }
                    None => (None, question.as_str()),
                };
                if let Err(error) = docs.ask(
                    self.query(prompt.into())?,
                    selection.as_deref(),
                    self.extract,
                    None,
                    ledger,
                    |answer, ledger| {
                        display_documents(answer, ledger, json, selection.as_deref())?;
                        summary.record(answer);
                        Ok(())
                    },
                ) {
                    let Some(failure) = error.downcast_ref::<crate::model::TurnFailure>() else {
                        return Err(error);
                    };
                    docs.check_outputs()?;
                    let status = ledger.status_for_runs(&[failure.id])?;
                    if !matches!(status.runs.as_slice(), [run] if run.state == "failed") {
                        return Err(error);
                    }
                    let usage = crate::output::usage_line(failure.id, &status.totals);
                    if !interactive || !io::stdout().is_terminal() {
                        return Err(format!("{failure}\n{}", usage.trim_end()).into());
                    }
                    summary.runs.push(failure.id);
                    let message = format!(
                        "Question failed: {failure}. No automatic retry. Use /rows again to restrict the next question.\n{usage}"
                    );
                    crate::output::publish(message.into_bytes(), ())?;
                }
            }
            return if json {
                Ok(())
            } else {
                summary.publish(&docs, ledger)
            };
        };
        let root = repo.canonicalize()?;
        let limit = Duration::from_secs(10);
        let base = rt.block_on(async { timeout(limit, head(&root)).await })??;
        let review = match (&self.changes_since, &self.expect_head) {
            (None, None) => None,
            (Some(from), Some(to)) if *to == base => {
                let mut budget = super::SEARCH_BYTES;
                rt.block_on(async {
                    timeout(
                        limit,
                        super::changes::validate_base(&root, from, to, &mut budget),
                    )
                    .await
                })??;
                Some((from, to))
            }
            _ => return Err("expected both reviewed commits and a matching HEAD".into()),
        };
        if interactive {
            let scope = match review {
                Some((from, to)) => {
                    format!(
                        "Model scope: changes from {from} to {to}. Local only: /diff [SYMBOL], /rows PAIRS for integers, /keys PAIRS or /lookup SYMBOL at HEAD. Ask about selected evidence: /rows 1,2 QUESTION."
                    )
                }
                None => format!(
                    "Read-only at {base}. /trace SYMBOL shows Python callers. /follow QUESTION reuses the last search term. /clear forgets it."
                ),
            };
            crate::output::warn(format!("{scope} 32 lines. /quit exits.\n"));
        }
        let mut options = LookupOptions {
            lookup_head: Some(base.clone()),
            ..Default::default()
        };
        let recover = |error: Box<dyn std::error::Error>, ledger: &Ledger| -> Result<()> {
            let Some(missing) = error.downcast_ref::<super::MissingCitation>() else {
                return Err(error);
            };
            if !interactive || !io::stdout().is_terminal() || !super::still_current(&root, &base)? {
                return Err(error);
            }
            let usage = ledger.status_for_runs(&[missing.id])?.totals;
            let message = format!(
                "Answer withheld. Required: {missing}.\n{}",
                crate::output::usage_line(missing.id, &usage)
            );
            crate::output::publish(message.into_bytes(), ())?;
            Ok(())
        };
        let mut shown = Vec::new();
        let mut topic = None;
        for line in questions(&rt, interactive) {
            let line = line?;
            let question = line.as_str();
            let publish = |receipt, ledger: &Ledger, id| display(receipt, ledger, id, json, "");
            if let Some((from, to)) = review {
                if let Some(numbers) = question.trim().strip_prefix("/keys ") {
                    super::changes::show_keys(&root, from, to, numbers.trim_start(), json)?;
                    continue;
                }
                let filter = question.trim().strip_prefix("/diff ").map(str::trim_start);
                if question.trim() == "/diff" || filter.is_some() {
                    shown = super::changes::show_diff(&root, from, to, filter, json)?;
                    continue;
                }
                if let Some(symbol) = question.trim().strip_prefix("/lookup ") {
                    super::changes::show_lookup(&root, to, symbol.trim_start(), json, &shown)?;
                    continue;
                }
                let (selection, question) =
                    match question.trim().strip_prefix("/rows ").map(str::trim_start) {
                        Some(numbers) if !numbers.contains(' ') => {
                            super::changes::show_values(&root, from, to, numbers, json)?;
                            continue;
                        }
                        Some(rest) => {
                            let (numbers, prompt) = selected_question(rest)?;
                            (Some(numbers), prompt)
                        }
                        None if question.trim_start().starts_with('/') => {
                            return Err(
                            "use /diff, /keys PAIRS, /lookup SYMBOL, /rows 1,2 QUESTION or /quit"
                                .into(),
                        );
                        }
                        None => (None, question),
                    };
                super::ask_changes(
                    &root,
                    from,
                    to,
                    selection,
                    self.query(question.into())?,
                    ledger,
                    |receipt, ledger, id, summary| display(receipt, ledger, id, json, summary),
                )
                .or_else(|error| recover(error, ledger))?;
                continue;
            }
            let previous = topic.take();
            if question.trim() == "/clear" {
                continue;
            }
            let (selection, prompt, strict) = match turn(question, previous.as_ref()) {
                Err(error) if interactive => {
                    crate::output::warn(format!("{error}\n"));
                    continue;
                }
                other => other?,
            };
            options.callers = strict;
            let query = prompt.map(|q| self.query(q)).transpose()?;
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
            if let Some(query) = query {
                answer(&root, &options, strict, query, ledger, result, publish)
                    .or_else(|error| recover(error, ledger))?;
            } else {
                show_trace(&root, &result, json)?;
            }
            topic = next.map(|name| (name, strict));
        }
        Ok(())
    }
}

fn show_trace(root: &std::path::Path, result: &Lookup, json: bool) -> Result<()> {
    use std::fmt::Write;
    let [start, end] = result.chain()?;
    let source = &result.retrieved[start];
    let test = &result.retrieved[end];
    if !super::still_current(root, &result.base)? {
        return Err("interrupted".into());
    }
    if json {
        return crate::publish_json(result);
    }
    let mut text = format!(
        "Visible Python chain at {}\n{}:{} | {}\n",
        result.base,
        source.path.escape_debug(),
        source.line,
        source.excerpt.trim().escape_debug()
    );
    for (caller, file, line) in result.caller_trace.as_ref().ok_or("missing trace")?.links() {
        writeln!(text, "  -> {caller} at {}:{line}", file.escape_debug())?;
    }
    writeln!(
        text,
        "  -> {}:{} | {}",
        test.path.escape_debug(),
        test.line,
        test.excerpt.trim().escape_debug()
    )?;
    // Direct hints are separate from the strict downstream citation endpoints.
    if result.candidates_truncated {
        writeln!(text, "Direct test candidates truncated.")?;
    }
    for link in &result.candidates {
        if link.file == source.path && link.definition_line + 1 == source.line {
            writeln!(
                text,
                "Direct test candidate: {}:{} (import at line {})",
                link.test.escape_debug(),
                link.assertion_line,
                link.import_line
            )?;
        }
    }
    crate::output::publish(text.into_bytes(), ())?;
    Ok(())
}

fn display(
    mut receipt: serde_json::Value,
    ledger: &Ledger,
    id: i64,
    json: bool,
    summary: &str,
) -> Result<()> {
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
    if let Some(rows) = receipt["evidence"].as_array() {
        for row in rows {
            let path = row["path"].as_str().ok_or("missing path")?;
            let side = row["side"].as_str().ok_or("missing side")?;
            text.push_str(&format!(
                "  [{}] {side} {}:{}",
                row["index"],
                path.escape_debug(),
                row["line"]
            ));
            if receipt.get("selected_rows").is_some() {
                let excerpt = row["text"].as_str().ok_or("missing citation text")?;
                text.push_str(&format!(" | {excerpt:?}"));
            }
            text.push('\n');
        }
        match receipt["selected_literal_order"].as_str() {
            Some("differs") => text.push_str("Warning: answer numbers differ from the selected assignment literals in /rows order.\n"),
            Some("matches") => text.push_str("Answer numbers match the selected assignment literals in /rows order.\n"),
            _ => {}
        }
        text.push_str(summary);
        text.push_str(&format!("Omitted files: {}\n", receipt["omitted"]));
    } else {
        for row in receipt["retrieved"].as_array().ok_or("missing evidence")? {
            if row["cited"] == true {
                let path = row["path"].as_str().ok_or("missing path")?;
                text.push_str(&format!("  {}:{}\n", path.escape_debug(), row["line"]));
            }
        }
    }
    text.push_str(&crate::output::usage_line(id, &usage));
    crate::output::publish(text.into_bytes(), ())?;
    Ok(())
}

#[test]
fn batch_cancellation_during_child_start_skips_inference() {
    use crate::ask::DocumentBatch;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger");
    let files = [dir.path().join("a"), dir.path().join("b")];
    for file in &files {
        std::fs::write(file, "synthetic").unwrap();
    }
    let docs = Documents::open(&files).unwrap();
    let chat = Chat {
        repo: None,
        file: files.to_vec(),
        extract: true,
        batch: Some(2),
        changes_since: None,
        expect_head: None,
        model: "fixture".into(),
        port: NonZeroU16::new(1).unwrap(),
    };
    let mut ledger = Ledger::open(&db).unwrap();
    let id = ledger.start("extraction_batch", None).unwrap();
    let lock = rusqlite::Connection::open(&db).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    // Complete the same interrupt task used by the solver before releasing the write lock.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let interrupt = rt.spawn(async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(())
    });
    let signal = interrupt.abort_handle();
    let mut batch = DocumentBatch { id, interrupt };
    let unlock = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while !signal.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(5));
        }
        lock.execute_batch("ROLLBACK").unwrap();
    });
    let result = docs.ask(
        chat.query("What?".into()).unwrap(),
        Some(&[1]),
        true,
        Some(&mut batch),
        &mut ledger,
        |_, _| panic!("cancelled answer published"),
    );
    unlock.join().unwrap();
    assert!(batch.finish(&mut ledger, result).is_err());
    let status = ledger.status().unwrap();
    assert_eq!(status.runs.len(), 2);
    assert!(status.runs.iter().all(|run| run.state == "cancelled"));
    assert_eq!(status.totals.calls + status.totals.unreported_calls, 0);
}

#[test]
fn batch_preserves_rejected_stderr_through_failed_cleanup() {
    use crate::ask::{DocumentBatch, SourceOnStderr};
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path().join("ledger")).unwrap();
    let id = ledger.start("extraction_batch", None).unwrap();
    let child = ledger.start("across", Some(id)).unwrap();
    // An active descendant prevents both finalization transactions from committing.
    let _active = ledger.start("fixture", Some(child)).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let batch = DocumentBatch {
        id,
        interrupt: rt.spawn(std::future::pending()),
    };
    let error = batch
        .finish_child(&mut ledger, child, Err(SourceOnStderr.into()))
        .unwrap_err();
    let result = Err(batch_question_error(error, id, 1));
    assert!(
        batch
            .finish(&mut ledger, result)
            .unwrap_err()
            .is::<SourceOnStderr>()
    );
    assert_eq!(ledger.status().unwrap().active, 3);
}
