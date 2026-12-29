//! Shared bounded output for local Git and sandbox commands.
use crate::CliResult as Result;
use std::{path::Path, process::Stdio};
use tokio::{io::AsyncReadExt, process::Command};

pub(crate) async fn capture(cmd: &mut Command, root: &Path, limit: usize) -> Result<String> {
    Ok(String::from_utf8(capture_bytes(cmd, root, limit).await?)?)
}

pub(crate) async fn capture_bytes(cmd: &mut Command, root: &Path, limit: usize) -> Result<Vec<u8>> {
    bounded_output(cmd, root, limit, false).await
}

// git grep exits 1 with empty stdout when no lines matched.
pub(crate) async fn grep_output(cmd: &mut Command, root: &Path, limit: usize) -> Result<String> {
    Ok(String::from_utf8(
        bounded_output(cmd, root, limit, true).await?,
    )?)
}

async fn bounded_output(
    cmd: &mut Command,
    root: &Path,
    limit: usize,
    allow_no_match: bool,
) -> Result<Vec<u8>> {
    cmd.env_clear();
    if let Some(parent) = root.canonicalize()?.parent() {
        cmd.env("GIT_CEILING_DIRECTORIES", parent);
    }
    let mut child = cmd
        .current_dir(root)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut data = Vec::new();
    child
        .stdout
        .take()
        .ok_or("no output pipe")?
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .await?;
    if data.len() > limit {
        return Err("process output too large".into());
    }
    let status = child.wait().await?;
    if !(status.success() || (allow_no_match && status.code() == Some(1) && data.is_empty())) {
        return Err("Git or isolated test runner failed".into());
    }
    Ok(data)
}
