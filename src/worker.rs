//! Local worker simulation. Worker labels are routing metadata, not credentials.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) const SCHEMA: &str = "CREATE TABLE assignments (
    job_id INTEGER NOT NULL REFERENCES jobs(id),
    attempt INTEGER NOT NULL,
    worker TEXT NOT NULL,
    source_digest BLOB NOT NULL CHECK(length(source_digest)=32),
    PRIMARY KEY(job_id, attempt)
) STRICT, WITHOUT ROWID;
PRAGMA user_version = 5;";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub job_id: i64,
    pub attempt: i64,
    pub worker: String,
    pub line: usize,
    pub excerpt: String,
    pub answer: String,
}

// One fixed task: extract a unique workers setting from synthetic flat text.
// Neither the worker nor the queued label supplies the verification policy.
pub(crate) fn expected(source: &str) -> Result<(usize, &str, &str)> {
    if source.len() > 65536 {
        return Err(Error::Invalid("worker source exceeds 64 KiB"));
    }
    let hit = crate::skill::SettingSkill::extract("workers", " = ", source)
        .ok_or(Error::Invalid("expected one numeric workers setting"))?;
    Ok((hit.line, hit.excerpt, hit.answer))
}

pub(crate) fn digest(source: &str) -> [u8; 32] {
    Sha256::digest(source.as_bytes()).into()
}
