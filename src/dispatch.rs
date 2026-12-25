//! One local subprocess, a fixed lookup protocol and no remote transport.
use catdolphin::{queue::Job, worker::Reply};
use serde::{Deserialize, Serialize};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    job_id: i64,
    attempt: i64,
    worker: String,
    source: String,
}

pub fn worker() -> Result<()> {
    let request: Request = serde_json::from_str(&crate::worker_input(512 * 1024)?)
        .map_err(|_| "invalid local task")?;
    if request.job_id < 1
        || request.attempt < 1
        || request.worker.trim().is_empty()
        || request.worker.len() > 256
        || request.worker.chars().any(char::is_control)
        || request.source.len() > 65536
    {
        return Err("invalid local task".into());
    }
    // Use a separate parser here. The controller checks every returned field.
    // Count field occurrences before requiring the exact assignment format.
    let mut candidates = request.source.lines().enumerate().filter(|(_, line)| {
        line.trim_start()
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            == Some("workers")
    });
    let (index, excerpt) = candidates.next().ok_or("missing setting")?;
    let answer = excerpt
        .strip_prefix("workers = ")
        .ok_or("invalid setting")?;
    if candidates.next().is_some()
        || !(1..=6).contains(&answer.len())
        || !answer.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid setting".into());
    }
    let reply = Reply {
        job_id: request.job_id,
        attempt: request.attempt,
        worker: request.worker,
        line: index + 1,
        excerpt: excerpt.into(),
        answer: answer.into(),
    };
    crate::output::publish(
        format!("{}\n", serde_json::to_string(&reply)?).into_bytes(),
        (),
    )?;
    Ok(())
}

pub fn lookup(job: &Job, worker: &str, source: &str) -> Result<Reply> {
    let request = Request {
        job_id: job.id,
        attempt: job.attempt,
        worker: worker.into(),
        source: source.into(),
    };
    let data = serde_json::to_vec(&request)?;
    let dir = tempfile::tempdir()?;
    let reply = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), exchange(&data, dir.path())).await
        })
        .map_err(|_| "local worker timed out")??;
    if reply.job_id != job.id || reply.attempt != job.attempt || reply.worker != worker {
        return Err("unexpected local reply".into());
    }
    Ok(reply)
}

async fn exchange(data: &[u8], dir: &std::path::Path) -> Result<Reply> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("worker")
        .env_clear()
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().ok_or("missing input pipe")?;
    input.write_all(data).await?;
    drop(input);
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .ok_or("missing output pipe")?
        .take(4097)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > 4096 || !child.wait().await?.success() {
        return Err("local worker failed".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "invalid local reply".into())
}
