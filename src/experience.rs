//! Bounded references only. Completed ledger children remain the accounting source.
use crate::{Error, Ledger, MemoryKey, Outcome, Result, Totals};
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
        // A concurrent clear and inspection must each see a consistent window.
        let tx = ledger.0.unchecked_transaction()?;
        let batches = self.entries(ledger.recall(&self.0)?)?;
        let result = Self::collect(&tx, batches)?;
        tx.commit()?;
        Ok(result)
    }

    fn collect(db: &rusqlite::Connection, batches: Vec<Batch>) -> Result<RepairSummary> {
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
        for run in status.runs {
            let calls = run.usage.calls + run.usage.unreported_calls;
            let passed = run.state == "succeeded";
            if calls > 4 || (passed && (calls == 0 || run.usage.unreported_calls != 0)) {
                return Err(INVALID);
            }
            if passed {
                summary.succeeded += 1;
            } else {
                summary.failed += 1;
                summary.failed_without_call += usize::from(calls == 0);
            }
            if calls > 1 {
                summary.retries += calls - 1;
                if passed {
                    summary.recovered_after_retry += 1;
                } else {
                    summary.failed_after_retry += 1;
                }
            }
        }
        Ok(summary)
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
