//! Sequential reviewed tasks. Only the parent owns delivery of the combined report.
use super::{
    Edit, Repair, Result,
    plan::Integration,
    workspace::{self, Check, Project},
};
use catdolphin::{Ledger, Outcome};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const INTERRUPTED: &str = "repair batch interrupted. Discard any report output";

pub(super) fn execute(ledger: &mut Ledger, mut tasks: Vec<(String, Repair)>) -> Result<()> {
    if tasks[0].1.verify_pair {
        let [(_, a), (_, b)] = tasks.as_mut_slice() else {
            return Err("pair verification requires exactly two reviewed tasks".into());
        };
        if a.integration.is_none() {
            a.shared_modules.sort_unstable();
            b.shared_modules.sort_unstable();
            if a.preflight_integration {
                return Err(
                    "--preflight-integration requires a cross-file integration plan".into(),
                );
            } else if a.file != b.file
                || a.symbol == b.symbol
                || a.shared_modules != b.shared_modules
            {
                return Err(
                    "expected distinct functions in one file with identical shared paths".into(),
                );
            }
        }
    }
    // A single runtime worker keeps Ctrl-C observable during blocking SQLite writes.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let spec = &tasks[0].1;
    let history = spec
        .record_experience
        .then(|| catdolphin::RepairHistory::new(&spec.repo))
        .transpose()?;
    if let Some(history) = &history {
        history.summary(ledger)?;
    }
    let parent = ledger.start("repair_batch", None)?;
    let mut interrupt = rt.spawn(tokio::signal::ctrl_c());
    let mut review = String::new();
    let result = rt.block_on(run(ledger, parent, &tasks, &mut interrupt, &mut review));
    // Only a delivered, uninterrupted report can enter history.
    let outcome = result.as_ref().copied().unwrap_or(Outcome::Failed);
    if let Some(history) = history
        && result.is_ok()
        && outcome != Outcome::Cancelled
    {
        match history.finish_if(ledger, parent, tasks.len(), outcome, || {
            !interrupt.is_finished()
        }) {
            Ok(true) => (),
            Ok(false) => {
                ledger.finish(parent, Outcome::Cancelled)?;
                return Err(INTERRUPTED.into());
            }
            Err(error) => {
                ledger.finish(parent, Outcome::Failed)?;
                return Err(error.into());
            }
        }
    } else if ledger.finish_cancellable(parent, outcome, || interrupt.is_finished())?
        == Outcome::Cancelled
    {
        return Err(INTERRUPTED.into());
    }
    match result? {
        Outcome::Succeeded => {
            if spec.review_patch {
                crate::output::warn(review);
            }
            Ok(())
        }
        Outcome::Failed if spec.verify_pair => Err("repair pair did not pass".into()),
        Outcome::Failed => Err("one or more repairs failed".into()),
        Outcome::Cancelled => Err(INTERRUPTED.into()),
    }
}

// Keep the exact individually verified source and suite identities in memory only.
pub(super) struct Replay<'a> {
    pub visible: (Project<'a>, Check),
    pub hidden: (Project<'a>, Check),
    pub expected: String,
    pub line: usize,
}

impl Replay<'_> {
    // Regenerate context on top of the other individually verified snapshot.
    fn rebase(&mut self, other: &str) -> Result<(String, String, usize)> {
        let replacement = self
            .expected
            .lines()
            .nth(self.line - 1)
            .ok_or("missing verified line")?;
        self.visible.0.source = other.into();
        self.hidden.0.source = other.into();
        self.visible
            .0
            .proposal(Edit {
                line: self.line,
                replacement: replacement.trim_start().into(),
            })
            .map_err(|_| "cannot replay pair".into())
    }
}

async fn verify_pair(
    [mut a, mut b]: [Box<Replay<'_>>; 2],
    integration: Option<(&Integration, String)>,
) -> Result<Option<String>> {
    if let Some((pair, patch)) = integration {
        let passed = a
            .visible
            .0
            .cross_file(b.visible.0, pair, &patch, [a.expected, b.expected])
            .await?;
        return Ok(passed.then_some(patch));
    }
    if a.line == b.line || !a.visible.0.same_snapshot(&b.visible.0) {
        return Err("inconsistent pair snapshots".into());
    }
    let original_source = std::mem::take(&mut a.visible.0.source);
    let first = a.rebase(&b.expected)?;
    let second = b.rebase(&a.expected)?;
    if first.1 != second.1 {
        return Err("pair order mismatch".into());
    }
    for (task, (patch, expected, line)) in [(&mut a, &first), (&mut b, &second)] {
        for (suite, original) in [&mut task.visible, &mut task.hidden] {
            if !suite.accepts(original, (patch, expected, *line)).await? {
                return Ok(None);
            }
        }
    }
    a.visible.0.source = original_source;
    a.visible
        .0
        .combined_patch(&first.1, [a.line, b.line])
        .await
        .map(Some)
}

// Each verified patch replaces one line. Shared unchanged context alone is harmless.
fn overlaps(edits: &[(&str, &str, usize)]) -> Vec<serde_json::Value> {
    let mut warnings = Vec::new();
    for (i, &(name, file, line)) in edits.iter().enumerate() {
        for &(other, path, target) in &edits[i + 1..] {
            if !file.eq_ignore_ascii_case(path) {
                continue;
            }
            let kind = match line.abs_diff(target) {
                0 => "same_line",
                1..=workspace::PATCH_CONTEXT => "changed_context",
                _ => continue,
            };
            warnings.push(json!({"tasks": [name, other], "kind": kind}));
        }
    }
    warnings
}

fn task_budget(seconds: u64, preflight: bool, index: usize, elapsed: Duration) -> Duration {
    let limit = Duration::from_secs(seconds);
    if preflight && index == 0 {
        limit.saturating_sub(elapsed)
    } else {
        limit
    }
}

async fn run(
    ledger: &mut Ledger,
    parent: i64,
    tasks: &[(String, Repair)],
    mut interrupt: &mut tokio::task::JoinHandle<std::io::Result<()>>,
    review: &mut String,
) -> Result<Outcome> {
    let started = Instant::now();
    let first = &tasks[0].1;
    if first.preflight_integration {
        tokio::select! {
            biased;
            signal = &mut interrupt => {
                signal??;
                return Ok(Outcome::Cancelled);
            }
            result = timeout(Duration::from_secs(first.timeout_secs), workspace::preflight(tasks)) => {
                result.map_err(|_| "integration preflight timed out")?
                    .map_err(|_| "integration inputs unavailable at reviewed HEAD")?;
            }
        }
    }
    let mut ids = Vec::new();
    let mut results = Vec::new();
    let mut cancelled = false;
    let mut failed = 0;
    let mut compacted = 0;
    for (name, spec) in tasks {
        let model = spec.model.as_deref().ok_or("missing model")?;
        let start = Instant::now();
        let id = ledger.start("repair", Some(parent))?;
        let budget = task_budget(
            spec.timeout_secs,
            first.preflight_integration,
            ids.len(),
            started.elapsed(),
        );
        let mut progress = super::Progress::default();
        let result = tokio::select! {
            biased;
            signal = &mut interrupt => {
                if let Err(error) = signal.map_err(std::io::Error::from).and_then(|s| s) {
                    let settled = progress.pending.settle(ledger, id, model);
                    ledger.finish(id, Outcome::Failed)?;
                    settled?;
                    return Err(error.into());
                }
                Ok(None)
            },
            value = timeout(budget, spec.solve(ledger, id, &mut progress, true)) => {
                value.unwrap_or_else(|_| {
                    progress.reason = "timeout";
                    Err("repair timed out".into())
                }).map(Some)
            }
        };
        let (outcome, receipt, reason) = match result {
            Ok(Some(receipt)) => (Outcome::Succeeded, Some(receipt), None),
            Ok(None) => {
                cancelled = true;
                (Outcome::Cancelled, None, None)
            }
            Err(_) => {
                failed += 1;
                (Outcome::Failed, None, Some(progress.reason))
            }
        };
        if let Err(error) = progress.pending.settle(ledger, id, model) {
            ledger.finish(id, Outcome::Failed)?;
            return Err(error);
        }
        ledger.finish(id, outcome)?;
        ids.push(id);
        compacted += progress.compacted;
        results.push((
            name,
            start.elapsed().as_millis(),
            receipt,
            reason,
            progress.outcomes,
        ));
        if cancelled {
            break;
        }
    }
    let status = ledger.status_for_runs(&ids)?;
    if !status.runs.iter().map(|r| r.id).eq(ids.iter().copied()) || status.active != 0 {
        return Err("incomplete batch ledger".into());
    }
    let edits: Vec<_> = results
        .iter()
        .filter_map(|(name, _, receipt, _, _)| {
            let patch = receipt.as_ref()?;
            Some((name.as_str(), patch.file.as_str(), patch.changed_line))
        })
        .collect();
    let patch_overlaps = overlaps(&edits);
    let mut retries = 0;
    let mut items = Vec::new();
    let spec = &tasks[0].1;
    let mut integration_test = spec.integration.as_ref().map(|pair| (pair, String::new()));
    let mut replays = Vec::new();
    for (run, (name, elapsed, mut receipt, reason, outcomes)) in
        status.runs.into_iter().zip(results)
    {
        let u = &run.usage;
        if let Some(ref patch) = receipt
            && (u.unreported_calls != 0 || u.calls != u64::from(patch.attempts))
        {
            return Err("inconsistent batch usage".into());
        }
        let calls = u.calls + u.unreported_calls;
        if calls != outcomes.len() as u64 {
            return Err("inconsistent batch attempt count".into());
        }
        if let Some(ref mut r) = receipt {
            if spec.review_patch && !spec.verify_pair {
                review.push_str(&super::preview(
                    &format!("Independent repair {name}"),
                    &r.patch,
                ));
            }
            if let Some((_, patch)) = &mut integration_test {
                patch.push_str(&r.patch);
            }
            if let Some(replay) = r.replay.take() {
                replays.push(replay);
            }
        }
        let extra = calls.saturating_sub(1);
        retries += extra;
        items.push(
            json!({"name":name,"run_id":run.id,"state":run.state,"elapsed_ms":elapsed,
                          "failure_reason":reason,"attempt_outcomes":outcomes,"retries":extra,"usage":u,"receipt":receipt}),
        );
    }
    let base = spec.expect_head.as_deref().ok_or("missing plan revision")?;
    let mut combined_patch = None;
    let mut integration = "skipped";
    if spec.verify_pair && failed == 0 && !cancelled {
        let pair = replays.try_into().map_err(|_| "missing pair snapshots")?;
        let remaining =
            Duration::from_secs(2 * spec.timeout_secs).saturating_sub(started.elapsed());
        integration = tokio::select! {
            biased;
            signal = &mut interrupt => {
                signal??;
                return Ok(Outcome::Cancelled);
            }
            result = timeout(remaining, verify_pair(pair, integration_test)) => match result {
                Ok(Ok(Some(patch))) => { combined_patch = Some(patch); "passed" },
                Ok(Ok(None)) => "failed",
                Ok(Err(_)) => "error",
                Err(_) => "timeout",
            }
        };
    }
    // Earlier receipts may have gone stale while a later task ran.
    tokio::select! {
        biased;
        signal = &mut interrupt, if !cancelled => {
            signal??;
            return Ok(Outcome::Cancelled);
        }
        checked = timeout(Duration::from_secs(10), workspace::check_head(&spec.repo, base)) => {
            checked.map_err(|_| "batch revision check timed out")??;
        }
    }
    let succeeded = ids.len() - failed - usize::from(cancelled);
    let mut report = json!({
        "run_id":parent,"base":base,"tasks":items,"elapsed_ms":started.elapsed().as_millis(),
        "succeeded":succeeded,"failed":failed,"cancelled":usize::from(cancelled),
        "patch_overlaps":patch_overlaps,
        "skipped":tasks.len()-ids.len(),"retries":retries,"usage":status.totals,
    });
    if spec.compact_repeats {
        report["compacted_retries"] = json!(compacted);
    }
    if spec.verify_pair {
        report["integration"] = json!(integration);
    }
    if let Some(patch) = combined_patch {
        if interrupt.is_finished() {
            interrupt.await??;
            return Ok(Outcome::Cancelled);
        }
        if spec.review_patch {
            *review = super::preview("Jointly verified pair", &patch);
        }
        report["combined_patch"] = json!(patch);
    }
    // Preserve the diagnostic receipt for a child already cancelled during inference.
    // For other reports the listener remains armed during blocked writes.
    let mut bytes = serde_json::to_vec(&report)?;
    bytes.push(b'\n');
    let signal = interrupt.abort_handle();
    let delivered =
        crate::output::publish_cancellable(bytes, (), move || !cancelled && signal.is_finished());
    if !cancelled && interrupt.is_finished() {
        interrupt.await??;
        return Ok(Outcome::Cancelled);
    }
    delivered?;
    Ok(if cancelled {
        Outcome::Cancelled
    } else if failed != 0 || (spec.verify_pair && integration != "passed") {
        Outcome::Failed
    } else {
        Outcome::Succeeded
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_first_task_pays_for_preflight() {
        let elapsed = Duration::from_millis(750);
        assert_eq!(task_budget(1, true, 0, elapsed), Duration::from_millis(250));
        assert_eq!(task_budget(1, true, 1, elapsed), Duration::from_secs(1));
        assert_eq!(task_budget(1, false, 0, elapsed), Duration::from_secs(1));
        assert_eq!(
            task_budget(1, true, 0, Duration::from_secs(2)),
            Duration::ZERO
        );
    }

    #[test]
    fn only_changes_inside_another_hunk_warn_in_selection_order() {
        let edits = [
            ("one", "src/a.py", 5),
            ("two", "src/A.py", 2),
            ("three", "src/a.py", 5),
            ("far", "src/a.py", 9),
            ("other", "src/b.py", 5),
        ];
        assert_eq!(
            overlaps(&edits),
            vec![
                json!({"tasks":["one", "two"], "kind":"changed_context"}),
                json!({"tasks":["one", "three"], "kind":"same_line"}),
                json!({"tasks":["two", "three"], "kind":"changed_context"}),
            ]
        );
    }
}
