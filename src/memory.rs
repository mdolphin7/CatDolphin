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

pub(crate) fn project_path(project: &Path) -> Result<String> {
    let path = project
        .canonicalize()
        .map_err(|_| Error::Invalid("cannot resolve project"))?;
    if !path.is_dir() {
        return Err(Error::Invalid("expected a project directory"));
    }
    path.into_os_string()
        .into_string()
        .map_err(|_| Error::Invalid("expected UTF-8 project path"))
}

pub struct MemoryKey {
    project: String,
    name: String,
}

impl MemoryKey {
    pub(crate) fn scope(&self) -> &str {
        &self.project
    }

    pub fn new(project: &Path, name: &str) -> Result<Self> {
        check_text(name)?;
        Ok(Self {
            project: project_path(project)?,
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

    pub(crate) fn repairs(project: &Path) -> Result<Self> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(project_path(project)?.as_bytes());
        Ok(Self {
            project: format!("repairs-v1:{digest:x}"),
            name: "batches".into(),
        })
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
        let tx = self.notes_transaction()?;
        Self::write_note(&tx, key, note)?;
        Ok(tx.commit()?)
    }

    pub(crate) fn notes_transaction(&mut self) -> Result<rusqlite::Transaction<'_>> {
        let tx = self.0.transaction_with_behavior(Immediate)?;
        if super::version(&tx)? < 3 {
            tx.execute_batch(SCHEMA)?;
        }
        Ok(tx)
    }

    pub(crate) fn write_note(
        tx: &rusqlite::Transaction<'_>,
        key: &MemoryKey,
        note: &str,
    ) -> Result<()> {
        tx.execute(
            "INSERT INTO notes(project,name,note) VALUES(?,?,?)
                    ON CONFLICT(project,name) DO UPDATE SET note=excluded.note",
            params![key.project, key.name, note],
        )?;
        Ok(())
    }

    // Read and replace in the same write transaction so two learners cannot
    // both record a stale predecessor. Failed edits roll back schema setup too.
    pub(crate) fn update_rule(
        &mut self,
        key: &MemoryKey,
        completed_run: Option<i64>,
        edit: impl FnOnce(Option<&str>) -> Result<String>,
    ) -> Result<()> {
        let tx = self.notes_transaction()?;
        let current = Self::read_note(&tx, key)?;
        let updated = edit(current.as_deref())?;
        check_text(&updated)?;
        if let Some(id) = completed_run {
            Self::finish_in(&tx, id, super::Outcome::Succeeded, None)?;
        }
        Self::write_note(&tx, key, &updated)?;
        Ok(tx.commit()?)
    }

    pub fn recall(&self, key: &MemoryKey) -> Result<Option<String>> {
        if super::version(&self.0)? < 3 {
            return Ok(None);
        }
        Self::read_note(&self.0, key)
    }

    pub(crate) fn read_note(db: &rusqlite::Connection, key: &MemoryKey) -> Result<Option<String>> {
        let note: Option<String> = db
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
