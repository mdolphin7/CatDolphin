//! Synthetic event intake. Labels are inert and never executed.
use crate::worker::{self, Reply};
use crate::{
    Error, Immediate, Ledger, OptionalExtension, Result, check_text, memory::project_path, params,
    version,
};
use serde::Serialize;
use std::path::Path;

const LEASE_SECONDS: i64 = 30;
const MAX_ATTEMPTS: i64 = 2;

pub(crate) const SCHEMA: &str = include_str!("queue.sql");

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Job {
    pub id: i64,
    pub event_id: String,
    pub label: String,
    pub due: i64,
    pub state: String,
    pub attempt: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease_until: Option<i64>,
}

/// A terminal escalation. The sequence belongs to the queue journal.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Review {
    pub seq: i64,
    pub event_id: String,
    pub attempt: i64,
}

fn lookup(db: &rusqlite::Connection, project: &str, event: &str) -> Result<Option<Job>> {
    Ok(db
        .query_row(
            "SELECT j.id, j.event_id, j.label, j.due, e.state, e.attempt, e.lease_until FROM jobs j
         JOIN job_events e ON e.job_id=j.id WHERE j.project=? AND j.event_id=?
         ORDER BY e.seq DESC LIMIT 1",
            params![project, event],
            |r| {
                Ok(Job {
                    id: r.get(0)?,
                    event_id: r.get(1)?,
                    label: r.get(2)?,
                    due: r.get(3)?,
                    state: r.get(4)?,
                    attempt: r.get(5)?,
                    lease_until: r.get(6)?,
                })
            },
        )
        .optional()?)
}

impl Job {
    fn active(&self, attempt: i64, now: i64) -> bool {
        self.state == "running"
            && self.attempt == attempt
            && self
                .lease_until
                .is_some_and(|end| (end.saturating_sub(LEASE_SECONDS)..end).contains(&now))
    }

    fn transition(
        mut self,
        tx: rusqlite::Transaction<'_>,
        state: &str,
        lease: Option<i64>,
    ) -> Result<Self> {
        self.state = state.to_owned();
        self.lease_until = lease;
        if lease.is_some() {
            self.attempt += 1;
        }
        tx.execute(
            "INSERT INTO job_events(job_id,state,attempt,lease_until) VALUES(?,?,?,?)",
            params![self.id, self.state, self.attempt, self.lease_until],
        )?;
        tx.commit()?;
        Ok(self)
    }
}

impl Ledger {
    pub fn enqueue(&mut self, project: &Path, event: &str, label: &str, due: i64) -> Result<Job> {
        check_text(event)?;
        check_text(label)?;
        if due < 0 {
            return Err(Error::Invalid("expected a nonnegative due time"));
        }
        let project = project_path(project)?;
        let tx = self.notes_transaction()?;
        if version(&tx)? == 3 {
            tx.execute_batch(SCHEMA)?;
        }
        if tx.execute(
            "INSERT INTO jobs(project,event_id,label,due) VALUES(?,?,?,?)
                       ON CONFLICT(project,event_id) DO NOTHING",
            params![project, event, label, due],
        )? == 1
        {
            tx.execute(
                "INSERT INTO job_events(job_id,state) VALUES(?,'pending')",
                [tx.last_insert_rowid()],
            )?;
        }
        let job = lookup(&tx, &project, event)?.ok_or(Error::Invalid("missing job history"))?;
        if job.label != label || job.due != due {
            return Err(Error::Invalid("conflicting event replay"));
        }
        tx.commit()?;
        Ok(job)
    }

    pub fn job(&self, project: &Path, event: &str) -> Result<Option<Job>> {
        check_text(event)?;
        let project = project_path(project)?;
        if version(&self.0)? < 4 {
            return Ok(None);
        }
        lookup(&self.0, &project, event)
    }

    /// Read project escalations in arrival order, including late retries of older jobs.
    pub fn reviews(&self, project: &Path, after: i64, limit: u32) -> Result<Vec<Review>> {
        if after < 0 || !(1..=1000).contains(&limit) {
            return Err(Error::Invalid(
                "after must be nonnegative and limit must be 1–1000",
            ));
        }
        let project = project_path(project)?;
        if version(&self.0)? < 4 {
            return Ok(Vec::new());
        }
        let mut stmt = self.0.prepare(
            "SELECT e.seq,j.event_id,e.attempt FROM job_events e JOIN jobs j ON j.id=e.job_id
             WHERE j.project=? AND e.state='review' AND e.seq>? ORDER BY e.seq LIMIT ?",
        )?;
        let rows = stmt.query_map(params![project, after, limit], |row| {
            Ok(Review {
                seq: row.get(0)?,
                event_id: row.get(1)?,
                attempt: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn cancel_job(&mut self, project: &Path, event: &str) -> Result<bool> {
        check_text(event)?;
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if version(&tx)? < 4 {
            return Ok(false);
        }
        let Some(job) = lookup(&tx, &project, event)? else {
            return Ok(false);
        };
        if !matches!(job.state.as_str(), "pending" | "running") {
            return Ok(false);
        }
        job.transition(tx, "cancelled", None)?;
        Ok(true)
    }

    /// Advance at most one eligible job. The caller supplies trusted Unix seconds.
    pub fn tick(&mut self, project: &Path, now: i64) -> Result<Option<Job>> {
        if now < 0 {
            return Err(Error::Invalid("expected a nonnegative clock"));
        }
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if version(&tx)? < 4 {
            return Ok(None);
        }
        let event: Option<String> = tx
            .query_row(
                "SELECT j.event_id FROM jobs j JOIN job_events e ON e.seq=(
                 SELECT max(seq) FROM job_events WHERE job_id=j.id)
             WHERE j.project=? AND j.due<=? AND (e.state='pending' OR
                 (e.state='running' AND e.lease_until<=?))
             ORDER BY j.due,j.id LIMIT 1",
                params![project, now, now],
                |r| r.get(0),
            )
            .optional()?;
        let Some(event) = event else { return Ok(None) };
        let job = lookup(&tx, &project, &event)?.ok_or(Error::Invalid("missing job history"))?;
        if job.attempt >= MAX_ATTEMPTS {
            return job.transition(tx, "review", None).map(Some);
        }
        let until = now
            .checked_add(LEASE_SECONDS)
            .ok_or(Error::Invalid("lease expiry overflow"))?;
        job.transition(tx, "running", Some(until)).map(Some)
    }

    /// Acknowledge the current attempt only during its half-open lease interval.
    pub fn complete_job(
        &mut self,
        project: &Path,
        event: &str,
        attempt: i64,
        now: i64,
    ) -> Result<bool> {
        check_text(event)?;
        if now < 0 || attempt < 1 {
            return Err(Error::Invalid("invalid clock or attempt"));
        }
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if version(&tx)? < 4 {
            return Ok(false);
        }
        let Some(job) = lookup(&tx, &project, event)? else {
            return Ok(false);
        };
        if !job.active(attempt, now) {
            return Ok(false);
        }
        // Once delegated, even a retry needs a verified worker reply.
        if version(&tx)? >= 5
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM assignments WHERE job_id=?)",
                [job.id],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(false);
        }
        job.transition(tx, "done", None)?;
        Ok(true)
    }
    /// Bind the current lease to a synthetic worker and immutable task input.
    pub fn assign_job(
        &mut self,
        project: &Path,
        event: &str,
        attempt: i64,
        now: i64,
        worker: &str,
        source: &str,
    ) -> Result<Job> {
        check_text(event)?;
        check_text(worker)?;
        worker::expected(source)?;
        let digest = worker::digest(source);
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        let inactive = Error::Invalid("no matching active lease");
        if version(&tx)? < 4 {
            return Err(inactive);
        }
        let Some(job) = lookup(&tx, &project, event)? else {
            return Err(inactive);
        };
        if !job.active(attempt, now) {
            return Err(inactive);
        }
        if version(&tx)? == 4 {
            tx.execute_batch(worker::SCHEMA)?;
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM assignments WHERE job_id=? AND
            (source_digest<>? OR (attempt=? AND worker<>?)))",
            params![job.id, digest, attempt, worker],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::Invalid("conflicting assignment"));
        }
        tx.execute(
            "INSERT INTO assignments(job_id,attempt,worker,source_digest) VALUES(?,?,?,?)
            ON CONFLICT(job_id,attempt) DO NOTHING",
            params![job.id, attempt, worker, digest],
        )?;
        tx.commit()?;
        Ok(job)
    }

    /// Check controller-supplied source and worker evidence before completing a lease.
    pub fn verify_job(
        &mut self,
        project: &Path,
        event: &str,
        now: i64,
        source: &str,
        reply: &Reply,
    ) -> Result<bool> {
        check_text(event)?;
        check_text(&reply.worker)?;
        let expected = worker::expected(source)?;
        if expected != (reply.line, reply.excerpt.as_str(), reply.answer.as_str()) {
            return Ok(false);
        }
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if version(&tx)? < 5 {
            return Ok(false);
        }
        let Some(job) = lookup(&tx, &project, event)? else {
            return Ok(false);
        };
        if job.id != reply.job_id || !job.active(reply.attempt, now) {
            return Ok(false);
        }
        let assigned = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM assignments
             WHERE job_id=? AND attempt=? AND worker=? AND source_digest=?)",
            params![job.id, reply.attempt, reply.worker, worker::digest(source)],
            |r| r.get::<_, bool>(0),
        )?;
        if !assigned {
            return Ok(false);
        }
        job.transition(tx, "done", None)?;
        Ok(true)
    }
}

#[test]
fn journal_failure_rolls_back_queue_transitions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut ledger = Ledger::open(":memory:").unwrap();
    let pending = ledger.enqueue(root, "a", "first", 0).unwrap();
    ledger
        .0
        .execute_batch(
            "CREATE TEMP TRIGGER reject_entry BEFORE INSERT ON job_events
        BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )
        .unwrap();
    assert!(ledger.enqueue(root, "b", "second", 1).is_err());
    assert!(ledger.cancel_job(root, "a").is_err());
    assert!(ledger.tick(root, 0).is_err());
    assert_eq!(ledger.job(root, "a").unwrap(), Some(pending));
    ledger.0.execute_batch("DROP TRIGGER reject_entry").unwrap();
    assert!(ledger.enqueue(root, "b", "second", 1).is_ok());
}

#[test]
fn verification_cannot_commit_without_a_completion_event() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut ledger = Ledger::open(":memory:").unwrap();
    let id = ledger.enqueue(root, "test", "demo", 0).unwrap().id;
    let leased = ledger.tick(root, 0).unwrap().unwrap();
    let source = "workers = 2";
    ledger.assign_job(root, "test", 1, 0, "A", source).unwrap();
    ledger
        .0
        .execute_batch(
            "CREATE TEMP TRIGGER fail_done BEFORE INSERT ON job_events
            BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )
        .unwrap();
    let reply = Reply {
        job_id: id,
        attempt: 1,
        worker: "A".into(),
        line: 1,
        excerpt: source.into(),
        answer: "2".into(),
    };
    assert!(ledger.verify_job(root, "test", 1, source, &reply).is_err());
    assert_eq!(ledger.job(root, "test").unwrap(), Some(leased));
    ledger.0.execute_batch("DROP TRIGGER fail_done").unwrap();
    assert!(ledger.verify_job(root, "test", 1, source, &reply).unwrap());
}
