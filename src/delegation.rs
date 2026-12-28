//! Owner-selected limits for synthetic local drafts.
mod batch;
use crate::{Error, Ledger, OptionalExtension, Result, memory::project_path, params, version};
pub use batch::{BatchResult, Receipt};
use serde::Serialize;
use std::path::Path;

pub(crate) const SCHEMA: &str = "CREATE TABLE draft_policies (
    revision INTEGER PRIMARY KEY,
    project TEXT NOT NULL,
    workflow TEXT NOT NULL CHECK(workflow IN ('report','reply')),
    max_items INTEGER NOT NULL CHECK(max_items BETWEEN 0 AND 100)
) STRICT;
CREATE INDEX policy_history ON draft_policies(project,workflow,revision);
PRAGMA user_version = 6;";

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Workflow {
    Report,
    Reply,
}

impl Workflow {
    fn name(self) -> &'static str {
        match self {
            Self::Report => "report",
            Self::Reply => "reply",
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub revision: i64,
    pub limit: u8,
}

fn current(db: &rusqlite::Connection, project: &str, workflow: Workflow) -> Result<Policy> {
    if version(db)? < 6 {
        return Ok(Policy::default());
    }
    Ok(db
        .query_row(
            "SELECT revision,max_items FROM draft_policies WHERE project=? AND workflow=?
         ORDER BY revision DESC LIMIT 1",
            params![project, workflow.name()],
            |r| {
                Ok(Policy {
                    revision: r.get(0)?,
                    limit: r.get(1)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

impl Ledger {
    pub fn policy(&self, project: &Path, workflow: Workflow) -> Result<Policy> {
        current(&self.0, &project_path(project)?, workflow)
    }

    /// Zero disables drafts. Repeating the current limit keeps its revision.
    pub fn set_policy(&mut self, project: &Path, workflow: Workflow, limit: u8) -> Result<Policy> {
        if limit > 100 {
            return Err(Error::Invalid("draft limit must be 0–100"));
        }
        let project = project_path(project)?;
        let tx = self.0.transaction_with_behavior(crate::Immediate)?;
        let prior = current(&tx, &project, workflow)?;
        if prior.limit == limit {
            return Ok(prior);
        }
        crate::migrate_to(&tx, 6)?;
        tx.execute(
            "INSERT INTO draft_policies(project,workflow,max_items) VALUES(?,?,?)",
            params![project, workflow.name(), limit],
        )?;
        let revision = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Policy { revision, limit })
    }
}

pub(crate) const DECISIONS: &str = "CREATE TABLE draft_decisions (
    project TEXT NOT NULL,
    request TEXT NOT NULL,
    workflow TEXT NOT NULL CHECK(workflow IN ('report','reply')),
    digest BLOB NOT NULL CHECK(length(digest)=32),
    revision INTEGER NOT NULL,
    run_id INTEGER NOT NULL UNIQUE REFERENCES runs(id),
    allowed INTEGER NOT NULL CHECK(allowed IN (0,1)),
    PRIMARY KEY(project,request)
) STRICT, WITHOUT ROWID;
PRAGMA user_version = 7;";

#[derive(Serialize)]
pub struct Decision {
    pub workflow: String,
    pub revision: i64,
    pub run_id: i64,
    pub allowed: bool,
    #[serde(skip)]
    digest: Vec<u8>,
}

#[derive(Serialize)]
pub struct Draft {
    pub run_id: i64,
    pub text: String,
}

fn lookup(db: &rusqlite::Connection, project: &str, request: &str) -> Result<Option<Decision>> {
    if version(db)? < 7 {
        return Ok(None);
    }
    let sql = "SELECT workflow, revision, run_id, allowed, digest FROM draft_decisions
               WHERE project=? AND request=?";
    Ok(db
        .query_row(sql, params![project, request], |r| {
            Ok(Decision {
                workflow: r.get(0)?,
                revision: r.get(1)?,
                run_id: r.get(2)?,
                allowed: r.get(3)?,
                digest: r.get(4)?,
            })
        })
        .optional()?)
}

impl Ledger {
    pub fn decision(&self, project: &Path, request: &str) -> Result<Option<Decision>> {
        crate::check_text(request)?;
        lookup(&self.0, &project_path(project)?, request)
    }

    /// Render only locally. A policy denial is committed before returning an error.
    pub fn draft(
        &mut self,
        project: &Path,
        workflow: Workflow,
        request: &str,
        values: &[u8],
    ) -> Result<Draft> {
        crate::check_text(request)?;
        validate_values(values)?;
        match self.draft_in(&project_path(project)?, workflow, request, values)? {
            BatchResult::Drafted(draft) => Ok(draft),
            BatchResult::Denied { .. } => Err(Error::Invalid("draft denied by policy")),
            BatchResult::Conflict => Err(Error::Invalid("conflicting draft request")),
            BatchResult::PolicyChanged => {
                Err(Error::Invalid("draft policy changed, use a new request ID"))
            }
        }
    }

    // Callers validate the request and percentages before entering the transaction.
    fn draft_in(
        &mut self,
        project: &str,
        workflow: Workflow,
        request: &str,
        values: &[u8],
    ) -> Result<BatchResult> {
        use crate::Outcome;
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(values);
        let tx = self.0.transaction_with_behavior(crate::Immediate)?;
        let policy = current(&tx, project, workflow)?;
        let allowed = values.len() <= usize::from(policy.limit);
        let run_id = if let Some(old) = lookup(&tx, project, request)? {
            if old.workflow != workflow.name() || old.digest != digest[..] {
                return Ok(BatchResult::Conflict);
            }
            if old.revision != policy.revision {
                return Ok(BatchResult::PolicyChanged);
            }
            if !old.allowed {
                return Ok(BatchResult::Denied { run_id: old.run_id });
            }
            old.run_id
        } else {
            crate::migrate_to(&tx, 7)?;
            let label = format!("Local {} draft", workflow.name());
            let id = Self::start_in(&tx, &label, None)?;
            let sql = "INSERT INTO draft_decisions
                       (project, request, workflow, digest, revision, run_id, allowed)
                       VALUES(?,?,?,?,?,?,?)";
            tx.execute(
                sql,
                params![
                    project,
                    request,
                    workflow.name(),
                    &digest[..],
                    policy.revision,
                    id,
                    allowed
                ],
            )?;
            let outcome = if allowed {
                Outcome::Succeeded
            } else {
                Outcome::Failed
            };
            Self::finish_in(&tx, id, outcome, None)?;
            id
        };
        let text = allowed.then(|| workflow.render(values));
        tx.commit()?;
        Ok(match text {
            Some(text) => BatchResult::Drafted(Draft { run_id, text }),
            None => BatchResult::Denied { run_id },
        })
    }
}

fn validate_values(values: &[u8]) -> Result<()> {
    if !(1..=100).contains(&values.len()) || values.iter().any(|v| *v > 100) {
        return Err(Error::Invalid("expected 1–100 percentages in 0–100"));
    }
    Ok(())
}

impl Workflow {
    // Input has already been checked for nonempty, bounded percentages.
    fn render(self, values: &[u8]) -> String {
        let last = values.last().unwrap();
        match self {
            Workflow::Report => format!(
                "Draft report. Observations {}. Range {}% to {}%. Latest {last}%.",
                values.len(),
                values.iter().min().unwrap(),
                values.iter().max().unwrap()
            ),
            Workflow::Reply => {
                let mut text = format!("Draft reply. The latest reported progress is {last}%.");
                if let Some(prior) = values.iter().rev().nth(1) {
                    text.push_str(&format!(" The previous update was {prior}%."));
                }
                text
            }
        }
    }
}
