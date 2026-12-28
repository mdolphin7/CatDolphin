//! Sequential reviewed tasks. Only the parent owns delivery of the combined report.
use super::{Repair, Result, workspace};
use catdolphin::{Ledger, Outcome};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::timeout;

pub(super) fn execute(ledger: &mut Ledger, tasks: Vec<(String, Repair)>) -> Result<()> {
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
    let result = rt.block_on(run(ledger, parent, &tasks, &mut interrupt));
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
                return Err("repair batch interrupted".into());
            }
            Err(error) => {
                ledger.finish(parent, Outcome::Failed)?;
                return Err(error.into());
            }
        }
    } else {
        ledger.finish(parent, outcome)?;
    }
    match result? {
        Outcome::Succeeded => Ok(()),
        Outcome::Failed => Err("one or more repairs failed".into()),
        Outcome::Cancelled => Err("repair batch interrupted".into()),
    }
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

async fn run(
    ledger: &mut Ledger,
    parent: i64,
    tasks: &[(String, Repair)],
    mut interrupt: &mut tokio::task::JoinHandle<std::io::Result<()>>,
) -> Result<Outcome> {
    let started = Instant::now();
    let mut ids = Vec::new();
    let mut results = Vec::new();
    let mut cancelled = false;
    let mut failed = 0;
    for (name, spec) in tasks {
        let start = Instant::now();
        let id = ledger.start("repair", Some(parent))?;
        let mut progress = super::Progress::default();
        let result = tokio::select! {
            biased;
            signal = &mut interrupt => {
                if let Err(error) = signal.map_err(std::io::Error::from).and_then(|s| s) {
                    let settled = progress.pending.settle(ledger, id, &spec.model);
                    ledger.finish(id, Outcome::Failed)?;
                    settled?;
                    return Err(error.into());
                }
                Ok(None)
            },
            value = timeout(Duration::from_secs(spec.timeout_secs), spec.solve(ledger, id, &mut progress)) => {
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
        if let Err(error) = progress.pending.settle(ledger, id, &spec.model) {
            ledger.finish(id, Outcome::Failed)?;
            return Err(error);
        }
        ledger.finish(id, outcome)?;
        ids.push(id);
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
    for (run, (name, elapsed, receipt, reason, outcomes)) in status.runs.into_iter().zip(results) {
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
        let extra = calls.saturating_sub(1);
        retries += extra;
        items.push(
            json!({"name":name,"run_id":run.id,"state":run.state,"elapsed_ms":elapsed,
                          "failure_reason":reason,"attempt_outcomes":outcomes,"retries":extra,"usage":u,"receipt":receipt}),
        );
    }
    let spec = &tasks[0].1;
    let base = spec.expect_head.as_deref().ok_or("missing plan revision")?;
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
    let report = json!({
        "run_id":parent,"base":base,"tasks":items,"elapsed_ms":started.elapsed().as_millis(),
        "succeeded":succeeded,"failed":failed,"cancelled":usize::from(cancelled),
        "patch_overlaps":patch_overlaps,
        "skipped":tasks.len()-ids.len(),"retries":retries,"usage":status.totals,
    });
    // A bounded write can complete after Ctrl-C. Never admit that report.
    let delivered = crate::publish_json(&report);
    if !cancelled && interrupt.is_finished() {
        interrupt.await??;
        return Ok(Outcome::Cancelled);
    }
    delivered?;
    Ok(if cancelled {
        Outcome::Cancelled
    } else if failed != 0 {
        Outcome::Failed
    } else {
        Outcome::Succeeded
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
