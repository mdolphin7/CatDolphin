//! Owner-selected limits for synthetic local drafts.
use crate::{Error, Ledger, OptionalExtension, Result, memory::project_path, params, version};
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
