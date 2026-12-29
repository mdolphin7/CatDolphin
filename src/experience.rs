//! Bounded references only. Completed ledger children remain the accounting source.
use crate::{Error, Event, Ledger, MemoryKey, Outcome, Result, Run, Totals};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

const LIMIT: usize = 4; // At most 32 children across four reviewed batches.
const INVALID: Error = Error::Invalid("invalid repair history");

pub struct RepairHistory(MemoryKey);

#[derive(Default, Serialize)]
pub struct RepairSummary {
    pub batches: Vec<i64>,
    pub succeeded: usize,
    pub failed: usize,
    pub failed_without_call: usize,
    pub retries: u64,
    pub recovered_after_retry: usize,
    pub failed_after_retry: usize,
    pub usage: Totals,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_limits: Option<Vec<RetryLimit>>,
}

/// The same validated window plus one single-batch summary per parent, newest first.
#[derive(Serialize)]
pub struct RepairBreakdown {
    #[serde(flatten)]
    pub summary: RepairSummary,
    pub by_batch: Vec<RepairSummary>,
}

impl RepairSummary {
    fn count(&mut self, run: &Run) -> Result<()> {
        let calls = run.usage.calls + run.usage.unreported_calls;
        let passed = run.state == "succeeded";
        if calls > 4 || (passed && (calls == 0 || run.usage.unreported_calls != 0)) {
            return Err(INVALID);
        }
        if passed {
            self.succeeded += 1;
        } else {
            self.failed += 1;
            self.failed_without_call += usize::from(calls == 0);
        }
        if calls > 1 {
            self.retries += calls - 1;
            if passed {
                self.recovered_after_retry += 1;
            } else {
                self.failed_after_retry += 1;
            }
        }
        Ok(())
    }
}

/// Observed suffix discarded if each task had stopped after this many calls.
#[derive(Default, Serialize)]
pub struct RetryLimit {
    pub attempts: usize,
    pub reached: usize,
    pub verified_here: usize,
    pub lost_successes: usize,
    pub skipped_calls: usize,
    pub skipped_reported_tokens: u64,
    pub skipped_usage: Totals,
}

type Batch = (i64, usize); // Parent ID and delivered task count.

impl RepairHistory {
    pub fn new(project: &Path) -> Result<Self> {
        Ok(Self(MemoryKey::repairs(project)?))
    }

    // Bind the reference list to its namespace to detect accidental note swaps.
    fn encode(&self, ids: &[Batch]) -> Result<String> {
        let list = serde_json::to_string(ids)?;
        let digest = Sha256::new()
            .chain_update(self.0.scope())
            .chain_update(&list)
            .finalize();
        Ok(format!("{list}:{digest:x}"))
    }

    fn entries(&self, note: Option<String>) -> Result<Vec<Batch>> {
        let Some(note) = note else { return Ok(vec![]) };
        let (list, _) = note.split_once(':').ok_or(INVALID)?;
        let ids: Vec<Batch> = serde_json::from_str(list).map_err(|_| INVALID)?;
        if !(1..=LIMIT).contains(&ids.len())
            || ids
                .iter()
                .enumerate()
                .any(|(i, (id, _))| *id <= 0 || ids[..i].iter().any(|entry| entry.0 == *id))
            || self.encode(&ids)? != note
        {
            return Err(INVALID);
        }
        Ok(ids)
    }

    /// Finish a reported batch and remember it under the same write lock.
    pub fn finish(
        &self,
        ledger: &mut Ledger,
        parent: i64,
        tasks: usize,
        outcome: Outcome,
    ) -> Result<()> {
        self.finish_if(ledger, parent, tasks, outcome, || true)
            .map(|_| ())
    }

    /// Check for cancellation under the write lock, immediately before commit.
    /// A false result rolls back both the finish event and the history update.
    pub fn finish_if(
        &self,
        ledger: &mut Ledger,
        parent: i64,
        tasks: usize,
        outcome: Outcome,
        should_commit: impl FnOnce() -> bool,
    ) -> Result<bool> {
        let tx = ledger.notes_transaction()?;
        let mut ids = self.entries(Ledger::read_note(&tx, &self.0)?)?;
        Ledger::finish_in(&tx, parent, outcome, None)?;
        ids.insert(0, (parent, tasks));
        ids.truncate(LIMIT);
        let note = self.encode(&ids)?;
        Self::collect(&tx, ids)?;
        Ledger::write_note(&tx, &self.0, &note)?;
        if !should_commit() {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn summary(&self, ledger: &Ledger) -> Result<RepairSummary> {
        Ok(self.read(ledger, false)?.0)
    }

    /// Replay observed calls without changing the budget or the project history.
    pub fn retry_limits(&self, ledger: &Ledger) -> Result<RepairSummary> {
        Ok(self.read(ledger, true)?.0)
    }

    /// Group the same snapshot by parent. Optional retry replay covers the full window.
    pub fn by_batch(&self, ledger: &Ledger, replay: bool) -> Result<RepairBreakdown> {
        let (summary, runs) = self.read(ledger, replay)?;
        let mut by_batch = Vec::with_capacity(summary.batches.len());
        for &id in &summary.batches {
            let mut batch = RepairSummary {
                batches: vec![id],
                ..Default::default()
            };
            for run in runs.iter().filter(|run| run.parent == Some(id)) {
                batch.count(run)?;
                batch.usage.include(&run.usage)?;
            }
            by_batch.push(batch);
        }
        Ok(RepairBreakdown { summary, by_batch })
    }

    fn read(&self, ledger: &Ledger, replay: bool) -> Result<(RepairSummary, Vec<Run>)> {
        // A concurrent clear and inspection must each see a consistent window.
        let tx = ledger.0.unchecked_transaction()?;
        let batches = self.entries(ledger.recall(&self.0)?)?;
        let (mut result, runs) = Self::collect(&tx, batches)?;
        if replay {
            result.retry_limits = Some(replay_limits(&tx, &runs)?);
        }
        tx.commit()?;
        Ok((result, runs))
    }

    fn collect(
        db: &rusqlite::Connection,
        batches: Vec<Batch>,
    ) -> Result<(RepairSummary, Vec<Run>)> {
        let mut ids = Vec::new();
        for &(id, tasks) in &batches {
            ids.extend(children(db, id, tasks)?);
        }
        let status = Ledger::snapshot(db, None, Some(serde_json::to_string(&ids)?))?;
        if status.active != 0 || status.runs.len() != ids.len() {
            return Err(INVALID);
        }
        let mut summary = RepairSummary {
            batches: batches.into_iter().map(|(id, _)| id).collect(),
            usage: status.totals,
            ..Default::default()
        };
        for run in &status.runs {
            summary.count(run)?;
        }
        Ok((summary, status.runs))
    }

    pub fn clear(&self, ledger: &mut Ledger) -> Result<bool> {
        ledger.forget(&self.0)
    }
}

fn children(db: &rusqlite::Connection, parent: i64, tasks: usize) -> Result<Vec<i64>> {
    let mut stmt = db.prepare(
        "SELECT c.id,c.label,c.state,p.state FROM runs p JOIN runs c ON c.parent=p.id
        WHERE p.id=? AND p.label='repair_batch' AND p.parent IS NULL LIMIT 9",
    )?;
    let mut rows = stmt.query([parent])?;
    let mut ids = vec![];
    let mut failed = false;
    let mut state = String::new();
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)? != "repair" {
            return Err(INVALID);
        }
        match row.get::<_, String>(2)?.as_str() {
            "failed" => failed = true,
            "succeeded" => (),
            _ => return Err(INVALID),
        }
        state = row.get(3)?;
        ids.push(row.get(0)?);
    }
    let expected = if failed { "failed" } else { "succeeded" };
    if !(2..=8).contains(&tasks) || ids.len() != tasks || state != expected {
        return Err(INVALID);
    }
    Ok(ids)
}

impl RetryLimit {
    fn skip(&mut self, event: Option<&Event>) -> Result<()> {
        self.skipped_calls += 1;
        let u = &mut self.skipped_usage;
        match event {
            Some(Event::Usage(call)) => {
                self.skipped_reported_tokens += u64::from(call.input) + u64::from(call.output);
                u.calls += 1;
                u.input += u64::from(call.input);
                u.cached += u64::from(call.cached);
                u.output += u64::from(call.output);
                if let Some(cost) = call.cost_microusd {
                    u.known_cost_microusd =
                        u.known_cost_microusd.checked_add(cost).ok_or(INVALID)?;
                } else {
                    u.unpriced_calls += 1;
                }
            }
            Some(Event::UsageMissing { invalid, .. }) => {
                u.unreported_calls += 1;
                u.invalid_calls += u64::from(*invalid);
            }
            None => u.unreported_calls += 1,
            _ => return Err(INVALID),
        }
        Ok(())
    }
}

fn replay_limits(db: &rusqlite::Connection, runs: &[Run]) -> Result<Vec<RetryLimit>> {
    // Repair requests are serial within each child. Call IDs are labels, not order.
    let mut stmt = db.prepare(
        "SELECT payload FROM events WHERE run_id=?
         AND payload ->> 'kind' IN ('usage','usage_missing') ORDER BY seq LIMIT 5",
    )?;
    let mut limits = Vec::new();
    for run in runs {
        let calls = (run.usage.calls + run.usage.unreported_calls) as usize;
        let mut events = stmt.query([run.id])?;
        let mut measured = 0;
        for index in 0..calls {
            let event = match events.next()? {
                Some(row) => Some(serde_json::from_str::<Event>(&row.get::<_, String>(0)?)?),
                // A timeout can leave one final dispatch with only a finish gap.
                None if index + 1 == calls => None,
                None => return Err(INVALID),
            };
            measured += u64::from(matches!(event, Some(Event::Usage(_))));
            if limits.len() == index {
                limits.push(RetryLimit {
                    attempts: index + 1,
                    ..Default::default()
                });
            }
            let verified = usize::from(run.state == "succeeded" && index + 1 == calls);
            limits[index].reached += 1;
            limits[index].verified_here += verified;
            for lower in &mut limits[..index] {
                lower.lost_successes += verified;
                lower.skip(event.as_ref())?;
            }
        }
        if measured != run.usage.calls || events.next()?.is_some() {
            return Err(INVALID);
        }
    }
    Ok(limits)
}
