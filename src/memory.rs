//! Exact, explicitly selected notes. No note content enters the event log.
use super::{Error, Immediate, Ledger, OptionalExtension, Result, check_text, params};
use std::path::{Path, PathBuf};

pub(super) const SCHEMA: &str = "CREATE TABLE notes (
    project TEXT NOT NULL,
    name TEXT NOT NULL,
    note TEXT NOT NULL,
    PRIMARY KEY(project, name)
) STRICT, WITHOUT ROWID;
PRAGMA user_version = 3;";

pub struct MemoryKey {
    project: String,
    name: String,
}

impl MemoryKey {
    pub fn new(project: &Path, name: &str) -> Result<Self> {
        check_text(name)?;
        let path = project
            .canonicalize()
            .map_err(|_| Error::Invalid("cannot resolve project"))?;
        if !path.is_dir() {
            return Err(Error::Invalid("expected a project directory"));
        }
        Ok(Self {
            project: path
                .to_str()
                .ok_or(Error::Invalid("expected UTF-8 project path"))?
                .to_owned(),
            name: name.to_owned(),
        })
    }

    // Canonical project paths are absolute. This versioned namespace cannot
    // collide with an ordinary user note, even when the names are identical.
    pub(crate) fn setting(project: &Path, name: &str) -> Result<Self> {
        let mut key = Self::new(project, name)?;
        key.project.insert_str(0, "setting-v1:");
        Ok(key)
    }

    /// Return the approved target so callers need not reopen the original symlink.
    pub fn resolve_source(&self, file: &Path) -> Result<PathBuf> {
        let target = file
            .canonicalize()
            .map_err(|_| Error::Invalid("cannot resolve source"))?;
        if !target.starts_with(&self.project) {
            return Err(Error::Invalid("source outside memory project"));
        }
        Ok(target)
    }
}

impl Ledger {
    pub fn remember(&mut self, key: &MemoryKey, note: &str) -> Result<()> {
        check_text(note)?;
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if super::version(&tx)? < 3 {
            tx.execute_batch(SCHEMA)?;
        }
        tx.execute(
            "INSERT INTO notes(project,name,note) VALUES(?,?,?)
                    ON CONFLICT(project,name) DO UPDATE SET note=excluded.note",
            params![key.project, key.name, note],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn recall(&self, key: &MemoryKey) -> Result<Option<String>> {
        if super::version(&self.0)? < 3 {
            return Ok(None);
        }
        let note: Option<String> = self
            .0
            .query_row(
                "SELECT note FROM notes WHERE project=? AND name=?",
                params![key.project, key.name],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(value) = &note {
            check_text(value)?;
        }
        Ok(note)
    }

    pub fn forget(&mut self, key: &MemoryKey) -> Result<bool> {
        if super::version(&self.0)? < 3 {
            return Ok(false);
        }
        Ok(self.0.execute(
            "DELETE FROM notes WHERE project=? AND name=?",
            params![key.project, key.name],
        )? == 1)
    }
}
