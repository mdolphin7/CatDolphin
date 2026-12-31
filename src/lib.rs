//! Durable, single-user accounting for local and delegated agent runs.
pub mod delegation;
mod experience;
mod memory;
pub use experience::{RepairBreakdown, RepairHistory, RepairSummary, RetryLimit};
pub mod queue;
pub mod skill;
pub mod worker;
pub use memory::MemoryKey;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc, time::Duration};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("run {0} does not exist")]
    Missing(i64),
    #[error("run {0} has already ended")]
    Closed(i64),
    #[error("finish the active children of run {0} first")]
    ActiveChildren(i64),
    #[error("call ID already recorded with different usage")]
    Conflict,
    #[error("unsupported ledger schema version {0}")]
    Version(i64),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub call_id: String,
    pub model: String,
    /// Includes any cached input. Never add cached tokens to this number.
    pub input: u32,
    pub output: u32,
    pub cached: u32,
    pub cost_microusd: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Started {
        label: String,
        parent: Option<i64>,
    },
    Usage(Usage),
    UsageMissing {
        call_id: String,
        model: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        invalid: bool,
    },
    Finished {
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unreported_calls: Option<u32>,
    },
}
#[derive(Debug, Serialize)]
pub struct Entry {
    pub seq: i64,
    pub at: String,
    pub run_id: i64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Default, Serialize)]
pub struct Totals {
    /// Calls with actual usage observations.
    pub calls: u64,
    /// Additional attempts without complete usage, including interrupted requests.
    pub unreported_calls: u64,
    /// Subset of unreported calls with malformed or inconsistent provider counts.
    pub invalid_calls: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub known_cost_microusd: u64,
    pub unpriced_calls: u64,
}
impl Totals {
    fn include(&mut self, u: &Self) -> Result<()> {
        self.calls += u.calls;
        self.unreported_calls += u.unreported_calls;
        self.invalid_calls += u.invalid_calls;
        self.input += u.input;
        self.output += u.output;
        self.cached += u.cached;
        self.known_cost_microusd = self
            .known_cost_microusd
            .checked_add(u.known_cost_microusd)
            .ok_or(Error::Invalid("cost total overflow"))?;
        self.unpriced_calls += u.unpriced_calls;
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Run {
    pub id: i64,
    pub label: String,
    pub parent: Option<i64>,
    pub state: String,
    pub usage: Totals,
}
#[derive(Debug, Default, Serialize)]
pub struct Status {
    pub runs: Vec<Run>,
    pub active: usize,
    pub active_children: usize,
    pub runs_without_usage: usize,
    pub totals: Totals,
}

#[derive(Debug, Serialize)]
pub struct Dashboard {
    pub ledger: Status,
    pub project_reviews: Vec<queue::Review>,
    pub more_reviews: bool,
}

/// Validated accounting metadata retained only when a call write hit SQLite contention.
#[derive(Debug, thiserror::Error)]
#[error("model call accounting blocked: {source}")]
pub struct PendingCall {
    source: rusqlite::Error,
    ledger: Arc<()>,
    run: i64,
    event: Event,
}

// The allocation identifies this open ledger even if the handle moves.
pub struct Ledger(Connection, Arc<()>);

fn check_text(s: &str) -> Result<()> {
    if s.trim().is_empty() || s.len() > 256 || s.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "expected 1–256 bytes of nonblank text without control characters",
        ));
    }
    Ok(())
}
fn state(db: &Connection, id: i64) -> Result<String> {
    db.query_row("SELECT state FROM runs WHERE id=?", [id], |r| r.get(0))
        .optional()?
        .ok_or(Error::Missing(id))
}
fn running(db: &Connection, id: i64) -> Result<()> {
    if state(db, id)? != "running" {
        return Err(Error::Closed(id));
    }
    Ok(())
}
fn append(db: &rusqlite::Transaction<'_>, id: i64, event: &Event) -> Result<()> {
    // Prevent v1 readers from miscounting a gap or silently ignoring a summary.
    if matches!(
        event,
        Event::UsageMissing { .. }
            | Event::Finished {
                unreported_calls: Some(1..),
                ..
            }
    ) && version(db)? == 1
    {
        db.pragma_update(None, "user_version", 2)?;
    }
    db.execute(
        "INSERT INTO events(run_id,payload) VALUES (?,?)",
        params![id, serde_json::to_string(event)?],
    )?;
    Ok(())
}
const APPLICATION_ID: i64 = i32::from_be_bytes(*b"CATD") as i64;
const SCHEMA: &str = include_str!("schema.sql");

// Compare persisted definitions, including constraints, generated columns and indexes.
// Both legacy versions used the same DDL. Ignore internal SQLite statistics tables.
fn definitions(db: &Connection) -> Result<Vec<String>> {
    let mut query = db.prepare(
        "SELECT sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type, name",
    )?;
    let rows = query.query_map([], |row| {
        row.get::<_, String>(0).map(|s| s.replace("\r\n", "\n"))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn version(db: &Connection) -> Result<i64> {
    Ok(db.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

// Called on a private reference database or inside a write transaction.
fn migrate_to(db: &Connection, target: i64) -> Result<()> {
    let from = version(db)?;
    for (v, schema) in [
        (3, memory::SCHEMA),
        (4, queue::SCHEMA),
        (5, worker::SCHEMA),
        (6, delegation::SCHEMA),
        (7, delegation::DECISIONS),
    ] {
        if from < v && v <= target {
            db.execute_batch(schema)?;
        }
    }
    Ok(())
}

fn validate_schema(db: &Connection, version: i64) -> Result<()> {
    use std::sync::OnceLock;
    static LEGACY: OnceLock<Vec<String>> = OnceLock::new();
    static NOTES: OnceLock<Vec<String>> = OnceLock::new();
    static QUEUE: OnceLock<Vec<String>> = OnceLock::new();
    static WORKERS: OnceLock<Vec<String>> = OnceLock::new();
    static POLICIES: OnceLock<Vec<String>> = OnceLock::new();
    static DRAFTS: OnceLock<Vec<String>> = OnceLock::new();
    let expected = match version {
        7 => &DRAFTS,
        6 => &POLICIES,
        5 => &WORKERS,
        4 => &QUEUE,
        3 => &NOTES,
        _ => &LEGACY,
    };
    if expected.get().is_none() {
        let reference = Connection::open_in_memory()?;
        reference.execute_batch(SCHEMA)?;
        migrate_to(&reference, version)?;
        let _ = expected.set(definitions(&reference)?);
    }
    if expected.get() != Some(&definitions(db)?) {
        return Err(Error::Invalid("unrecognized ledger schema"));
    }
    Ok(())
}

impl Ledger {
    /// Validate before creating directories or comparing file identities.
    pub fn validate_path(path: &Path) -> Result<()> {
        let name = path.as_os_str().as_encoded_bytes();
        if name.is_empty() {
            return Err(Error::Invalid("empty database path"));
        }
        if name.starts_with(b"file:") {
            return Err(Error::Invalid("expected a database path, not a SQLite URI"));
        }
        Ok(())
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_mode(path.as_ref(), false)
    }

    /// Inspect an existing ledger without creating or upgrading it.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_mode(path.as_ref(), true)
    }

    fn open_mode(path: &Path, read_only: bool) -> Result<Self> {
        Self::validate_path(path)?;
        let mut db = if read_only {
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?
        } else {
            Connection::open(path)?
        };
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        let tx = if read_only {
            db.transaction()?
        } else {
            db.transaction_with_behavior(Immediate)?
        };
        let app_id = tx.pragma_query_value(None, "application_id", |row| row.get::<_, i64>(0))?;
        if app_id != 0 && app_id != APPLICATION_ID {
            return Err(Error::Invalid("database belongs to another application"));
        }
        match version(&tx)? {
            0 if !read_only && app_id == 0 && definitions(&tx)?.is_empty() => {
                tx.execute_batch(SCHEMA)?
            }
            0 => {
                return Err(Error::Invalid(
                    "refusing to initialize a nonempty or marked database",
                ));
            }
            v @ (1 | 2) => validate_schema(&tx, v)?,
            v @ (3..=7) if app_id == APPLICATION_ID => validate_schema(&tx, v)?,
            v => return Err(Error::Version(v)),
        }
        if !read_only && app_id == 0 {
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        tx.commit()?;
        Ok(Self(db, Arc::new(())))
    }
    pub fn start(&mut self, label: &str, parent: Option<i64>) -> Result<i64> {
        check_text(label)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        let id = Self::start_in(&tx, label, parent)?;
        tx.commit()?;
        Ok(id)
    }

    fn start_in(tx: &rusqlite::Transaction<'_>, label: &str, parent: Option<i64>) -> Result<i64> {
        if let Some(id) = parent {
            running(tx, id)?;
        }
        tx.execute(
            "INSERT INTO runs(label,parent) VALUES (?,?)",
            params![label, parent],
        )?;
        let id = tx.last_insert_rowid();
        append(
            tx,
            id,
            &Event::Started {
                label: label.into(),
                parent,
            },
        )?;
        Ok(id)
    }
    /// Returns false for a replay, including a retry after the run ended.
    pub fn record(&mut self, id: i64, usage: Usage) -> Result<bool> {
        self.record_call(id, &Event::Usage(usage))
    }

    /// Journal a decoded response before another request can start.
    pub fn record_missing(&mut self, id: i64, call_id: String, model: String) -> Result<bool> {
        self.record_call(
            id,
            &Event::UsageMissing {
                call_id,
                model,
                invalid: false,
            },
        )
    }

    /// Record a provider anomaly without persisting an untrusted value or raw payload.
    pub fn record_invalid(&mut self, id: i64, call_id: String, model: String) -> Result<bool> {
        self.record_call(
            id,
            &Event::UsageMissing {
                call_id,
                model,
                invalid: true,
            },
        )
    }

    /// Retain a busy model write for atomic recovery at run completion.
    /// The ordinary record methods continue to return SQLite errors directly.
    pub fn record_or_defer(&mut self, id: i64, event: Event) -> Result<Option<PendingCall>> {
        match self.record_call(id, &event) {
            Err(Error::Db(source))
                if source.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) =>
            {
                Ok(Some(PendingCall {
                    source,
                    ledger: Arc::clone(&self.1),
                    run: id,
                    event,
                }))
            }
            result => result.map(|_| None),
        }
    }

    fn record_call(&mut self, id: i64, event: &Event) -> Result<bool> {
        if let Event::Usage(usage) = event {
            if usage.cached > usage.input {
                return Err(Error::Invalid("cached tokens exceed input"));
            }
            if usage.cost_microusd.is_some_and(|v| v > 1_000_000_000_000) {
                return Err(Error::Invalid("cost exceeds 1 million USD per call"));
            }
        }
        let (call_id, model) = match event {
            Event::Usage(Usage { call_id, model, .. })
            | Event::UsageMissing { call_id, model, .. } => (call_id, model),
            _ => return Err(Error::Invalid("expected a model call")),
        };
        check_text(call_id)?;
        check_text(model)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        let added = Self::record_in(&tx, id, event)?;
        tx.commit()?;
        Ok(added)
    }

    fn record_in(tx: &rusqlite::Transaction<'_>, id: i64, event: &Event) -> Result<bool> {
        let call_id = match event {
            Event::Usage(usage) => &usage.call_id,
            Event::UsageMissing { call_id, .. } => call_id,
            _ => return Err(Error::Invalid("expected a model call")),
        };
        let existing: Option<String> = tx
            .query_row(
                "SELECT payload FROM events WHERE run_id=? AND call_id=?",
                params![id, call_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(payload) = existing {
            return if serde_json::from_str::<Event>(&payload)? == *event {
                Ok(false)
            } else {
                Err(Error::Conflict)
            };
        }
        running(tx, id)?;
        append(tx, id, event)?;
        Ok(true)
    }
    pub fn finish(&mut self, id: i64, outcome: Outcome) -> Result<()> {
        self.finish_with_usage_gaps(id, outcome, None)
    }

    /// Persist a final gap count for clients that only report at completion.
    /// This is a total, never added to individually recorded gaps.
    pub fn finish_with_usage_gaps(
        &mut self,
        id: i64,
        outcome: Outcome,
        unreported_calls: Option<u32>,
    ) -> Result<()> {
        let tx = self.0.transaction_with_behavior(Immediate)?;
        Self::finish_in(&tx, id, outcome, unreported_calls)?;
        tx.commit()?;
        Ok(())
    }

    /// The last cancellation check before commit is the completion boundary.
    /// Keep the write lock while replacing both staged rows on interruption.
    pub fn finish_cancellable(
        &mut self,
        id: i64,
        outcome: Outcome,
        cancelled: impl FnOnce() -> bool,
    ) -> Result<Outcome> {
        self.finish_with_pending(id, outcome, None, cancelled)
    }

    /// Retry an interrupted accounting write atomically with the originating ledger instance and run.
    pub fn finish_with_pending(
        &mut self,
        id: i64,
        mut outcome: Outcome,
        pending: Option<&PendingCall>,
        cancelled: impl FnOnce() -> bool,
    ) -> Result<Outcome> {
        if pending.is_some_and(|call| call.run != id || !Arc::ptr_eq(&call.ledger, &self.1)) {
            return Err(Error::Invalid(
                "pending call belongs to another ledger or run",
            ));
        }
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
        // Cancellation must roll back only the outcome, never the call itself.
        if let Some(call) = pending {
            Self::record_in(&tx, id, &call.event)?;
        }
        tx.execute_batch("SAVEPOINT delivery")?;
        Self::finish_in(&tx, id, outcome, None)?;
        if outcome != Outcome::Cancelled && cancelled() {
            tx.execute_batch("ROLLBACK TO delivery")?;
            outcome = Outcome::Cancelled;
            Self::finish_in(&tx, id, outcome, None)?;
        }
        tx.commit()?;
        Ok(outcome)
    }

    fn finish_in(
        tx: &rusqlite::Transaction<'_>,
        id: i64,
        outcome: Outcome,
        unreported_calls: Option<u32>,
    ) -> Result<()> {
        running(tx, id)?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE parent=? AND state='running')",
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::ActiveChildren(id));
        }
        let name = match outcome {
            Outcome::Succeeded => "succeeded",
            Outcome::Failed => "failed",
            Outcome::Cancelled => "cancelled",
        };
        tx.execute("UPDATE runs SET state=? WHERE id=?", params![name, id])?;
        append(
            tx,
            id,
            &Event::Finished {
                outcome,
                unreported_calls,
            },
        )?;
        Ok(())
    }
    pub fn events(&self, after: i64, limit: u32) -> Result<Vec<Entry>> {
        if after < 0 || !(1..=1000).contains(&limit) {
            return Err(Error::Invalid(
                "after must be nonnegative and limit must be 1–1000",
            ));
        }
        let mut stmt = self
            .0
            .prepare("SELECT seq,at,run_id,payload FROM events WHERE seq>? ORDER BY seq LIMIT ?")?;
        let mut rows = stmt.query(params![after, limit])?;
        let mut entries = vec![];
        while let Some(row) = rows.next()? {
            entries.push(Entry {
                seq: row.get(0)?,
                at: row.get(1)?,
                run_id: row.get(2)?,
                event: serde_json::from_str(&row.get::<_, String>(3)?)?,
            })
        }
        Ok(entries)
    }
    /// One consistent frame for small ledgers. Review pages use a separate cursor.
    pub fn dashboard(&self, project: &Path) -> Result<Dashboard> {
        let tx = self.0.unchecked_transaction()?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs LIMIT 1 OFFSET 500)",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::Invalid(
                "dashboard supports up to 500 runs, use status instead",
            ));
        }
        let mut project_reviews = self.reviews(project, 0, 21)?;
        let more_reviews = project_reviews.len() > 20;
        project_reviews.truncate(20);
        let ledger = self.status()?;
        tx.commit()?;
        Ok(Dashboard {
            ledger,
            project_reviews,
            more_reviews,
        })
    }

    pub fn status(&self) -> Result<Status> {
        Self::snapshot(&self.0, None, None)
    }

    /// Include run events through seq. Zero selects the empty history.
    pub fn status_at(&self, seq: i64) -> Result<Status> {
        if seq < 0 {
            return Err(Error::Invalid("event sequence must be nonnegative"));
        }
        Self::snapshot(&self.0, Some(seq), None)
    }

    /// Aggregate only the selected runs, once per existing ID, in ascending ID order.
    pub fn status_for_runs(&self, ids: &[i64]) -> Result<Status> {
        if ids.len() > 32 {
            return Err(Error::Invalid("expected at most 32 run IDs"));
        }
        Self::snapshot(&self.0, None, Some(serde_json::to_string(ids)?))
    }

    fn snapshot(db: &Connection, seq: Option<i64>, ids: Option<String>) -> Result<Status> {
        // Live status also includes legacy runs without a start event.
        // Labels and parents are immutable. Only a finish event ends a run.
        // Use an indexed ID lookup for a batch, even on a long-lived ledger.
        let selection = if ids.is_some() {
            "r.id IN (SELECT value FROM json_each(?2))"
        } else {
            "?2 IS NULL"
        };
        let mut stmt = db.prepare(&format!(
            "SELECT r.id,r.label,r.parent,
            CASE WHEN ?1 IS NULL THEN r.state ELSE COALESCE(MAX(payload ->> 'outcome'),'running') END,
            COUNT(payload ->> 'input'),
            COALESCE(SUM(payload ->> 'input'),0),COALESCE(SUM(payload ->> 'output'),0),
            COALESCE(SUM(payload ->> 'cached'),0),COALESCE(SUM(payload ->> 'cost_microusd'),0),
            COUNT(payload ->> 'input')-COUNT(payload ->> 'cost_microusd'),
            MAX(COUNT(*) FILTER (WHERE payload ->> 'kind' = 'usage_missing'),
                COALESCE(MAX(payload ->> 'unreported_calls'),0)),
            COUNT(*) FILTER (WHERE payload ->> 'kind'='usage_missing' AND payload ->> 'invalid'=1)
            FROM runs r LEFT JOIN events e ON r.id=e.run_id
            WHERE ({selection}) AND (?1 IS NULL OR e.seq<=?1)
            GROUP BY r.id HAVING ?1 IS NULL OR MAX(payload ->> 'kind'='started')
            ORDER BY r.id",
        ))?;
        let mut rows = stmt.query(params![seq, ids])?;
        let mut s = Status::default();
        while let Some(r) = rows.next()? {
            let run = Run {
                id: r.get(0)?,
                label: r.get(1)?,
                parent: r.get(2)?,
                state: r.get(3)?,
                usage: Totals {
                    calls: r.get(4)?,
                    input: r.get(5)?,
                    output: r.get(6)?,
                    cached: r.get(7)?,
                    known_cost_microusd: r.get(8)?,
                    unpriced_calls: r.get(9)?,
                    unreported_calls: r.get(10)?,
                    invalid_calls: r.get(11)?,
                },
            };
            if run.state == "running" {
                s.active += 1;
                s.active_children += usize::from(run.parent.is_some());
            }
            let u = &run.usage;
            s.runs_without_usage += usize::from(u.calls == 0);
            s.totals.include(u)?;
            s.runs.push(run);
        }
        Ok(s)
    }
}

#[test]
fn pending_call_is_bound_to_its_run_and_survives_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut ledger = Ledger::open(&path).unwrap();
    let run = ledger.start("across", None).unwrap();
    let other = ledger.start("other", None).unwrap();
    ledger.0.busy_timeout(Duration::ZERO).unwrap();
    let lock = Connection::open(&path).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    for result in [
        ledger.record_missing(run, "1".into(), "fixture".into()),
        ledger.record_invalid(run, "1".into(), "fixture".into()),
        ledger.record(
            run,
            Usage {
                call_id: "1".into(),
                model: "fixture".into(),
                input: 7,
                output: 3,
                cached: 0,
                cost_microusd: None,
            },
        ),
    ] {
        assert!(
            matches!(result, Err(Error::Db(e)) if e.sqlite_error_code()==Some(rusqlite::ErrorCode::DatabaseBusy))
        );
    }
    let pending = ledger
        .record_or_defer(
            run,
            Event::UsageMissing {
                call_id: "1".into(),
                model: "fixture".into(),
                invalid: true,
            },
        )
        .unwrap()
        .unwrap();
    drop(lock);
    let mut reopened = Ledger::open(&path).unwrap();
    assert!(
        reopened
            .finish_with_pending(run, Outcome::Failed, Some(&pending), || false)
            .is_err()
    );
    let mut separate = Ledger::open(dir.path().join("second")).unwrap();
    assert_eq!(separate.start("separate", None).unwrap(), run);
    assert!(
        separate
            .finish_with_pending(run, Outcome::Failed, Some(&pending), || false)
            .is_err()
    );
    let untouched = separate.status().unwrap();
    assert_eq!(untouched.runs[0].state, "running");
    assert_eq!(
        untouched.totals.calls + untouched.totals.unreported_calls,
        0
    );
    assert_eq!(separate.events(0, 10).unwrap().len(), 1);
    assert!(
        ledger
            .finish_with_pending(other, Outcome::Failed, Some(&pending), || false)
            .is_err()
    );
    assert_eq!(
        ledger
            .finish_with_pending(run, Outcome::Failed, Some(&pending), || true)
            .unwrap(),
        Outcome::Cancelled
    );
    assert!(
        !ledger
            .record_invalid(run, "1".into(), "fixture".into())
            .unwrap()
    );
    let status = ledger.status().unwrap();
    assert_eq!(status.totals.unreported_calls, 1);
    assert_eq!(status.totals.invalid_calls, 1);
    assert_eq!(status.runs[0].state, "cancelled");
    assert_eq!(status.runs[1].state, "running");
}

#[test]
fn busy_usage_commit_rolls_back_then_settles_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut ledger = Ledger::open(&path).unwrap();
    let id = ledger.start("across", None).unwrap();
    ledger.0.busy_timeout(Duration::ZERO).unwrap();
    // A shared reader allows BEGIN IMMEDIATE and INSERT but blocks COMMIT.
    let reader = Connection::open(&path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM events;")
        .unwrap();
    let usage = || Usage {
        call_id: "1".into(),
        model: "fixture".into(),
        input: 17,
        output: 4,
        cached: 5,
        cost_microusd: None,
    };
    let pending = ledger
        .record_or_defer(id, Event::Usage(usage()))
        .unwrap()
        .unwrap();
    assert!(ledger.0.is_autocommit());
    assert_eq!(ledger.events(0, 10).unwrap().len(), 1);
    drop(reader);
    ledger
        .finish_with_pending(id, Outcome::Failed, Some(&pending), || false)
        .unwrap();
    assert!(!ledger.record(id, usage()).unwrap());
    let status = ledger.status().unwrap();
    assert_eq!(status.active, 0);
    let u = status.totals;
    assert_eq!(
        (u.calls, u.input, u.output, u.cached, u.unreported_calls),
        (1, 17, 4, 5, 0)
    );
}
