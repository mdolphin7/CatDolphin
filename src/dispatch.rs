//! Bounded local subprocesses, a fixed lookup protocol and no remote transport.
use catdolphin::{Ledger, queue::Job, worker::Reply};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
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
    let request: Request = serde_json::from_str(&crate::bounded_input(512 * 1024)?)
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    event: String,
    attempt: i64,
    worker: String,
    source: String,
}

pub fn pair(
    ledger: &mut Ledger,
    project: &Path,
    now: i64,
    input: &str,
) -> Result<serde_json::Value> {
    let [a, b]: [Task; 2] = serde_json::from_str(input).map_err(|_| "expected two local tasks")?;
    if now < 0 || a.event == b.event || a.worker == b.worker {
        return Err("expected distinct jobs and workers and a nonnegative clock".into());
    }
    dispatch(ledger, &project.canonicalize()?, now, [a, b], execute)
}

fn dispatch(
    ledger: &mut Ledger,
    project: &Path,
    now: i64,
    [a, b]: [Task; 2],
    worker: impl AsyncFn(&Job, &str, &str) -> Result<Reply>,
) -> Result<serde_json::Value> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // Finish both assignments before polling either child. A busy database must
    // not block a running worker's deadline or cleanup on the shared runtime.
    let [first, second] = [&a, &b].map(|t| {
        ledger
            .assign_job(project, &t.event, t.attempt, now, &t.worker, &t.source)
            .ok()
    });
    let run =
        async |task: &Task, job: Option<Job>| Some(worker(&job?, &task.worker, &task.source).await);
    let (left, right) = runtime.block_on(async { tokio::join!(run(&a, first), run(&b, second)) });
    let outcomes =
        [(&a, left), (&b, right)].map(|(task, reply)| task.settle(ledger, project, now, reply));
    Ok(serde_json::json!({"outcomes":outcomes}))
}

impl Task {
    fn settle(
        &self,
        ledger: &mut Ledger,
        project: &Path,
        now: i64,
        result: Option<Result<Reply>>,
    ) -> &'static str {
        match result {
            None => "assignment_error",
            Some(Err(_)) => "worker_error",
            Some(Ok(reply)) => {
                match ledger.verify_job(project, &self.event, now, &self.source, &reply) {
                    Ok(true) => "accepted",
                    Ok(false) => "rejected",
                    Err(_) => "verification_error",
                }
            }
        }
    }
}

pub fn lookup(job: &Job, worker: &str, source: &str) -> Result<Reply> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(execute(job, worker, source))
}

async fn execute(job: &Job, worker: &str, source: &str) -> Result<Reply> {
    let request = Request {
        job_id: job.id,
        attempt: job.attempt,
        worker: worker.into(),
        source: source.into(),
    };
    let data = serde_json::to_vec(&request)?;
    let dir = tempfile::tempdir()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut child = Command::new(std::env::current_exe()?)
        .arg("worker")
        .env_clear()
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let reply = exchange(&mut child, &data, deadline).await?;
    if reply.job_id != job.id || reply.attempt != job.attempt || reply.worker != worker {
        return Err("unexpected local reply".into());
    }
    Ok(reply)
}

async fn exchange(child: &mut Child, data: &[u8], deadline: tokio::time::Instant) -> Result<Reply> {
    let result = tokio::time::timeout_at(deadline, transfer(child, data)).await;
    // A dropped future does not reap a child. Finish cleanup before the runtime
    // and its temporary directory go away, including on early pipe errors.
    if child.id().is_some() {
        tokio::time::timeout(Duration::from_secs(2), child.kill())
            .await
            .map_err(|_| "local worker cleanup timed out")??;
    }
    result.map_err(|_| "local worker timed out")?
}

async fn transfer(child: &mut Child, data: &[u8]) -> Result<Reply> {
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
    if bytes.len() > 4096 {
        return Err("local worker reply too large".into());
    }
    if !child.wait().await?.success() {
        return Err("local worker failed".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "invalid local reply".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use catdolphin::Ledger;

    const FIXTURE: &str = "CATD_TEST_WORKER_MODE";

    #[cfg(unix)]
    #[test]
    fn oversized_exchange_keeps_peer_progress_and_retry_after_restart() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path();
        let db = path.join("ledger");
        let mut ledger = Ledger::open(&db)?;
        let tasks = ["a", "b"].map(|name| Task {
            event: name.into(),
            worker: name.into(),
            attempt: 1,
            source: "workers = 7".into(),
        });
        for task in &tasks {
            ledger.enqueue(path, &task.event, "demo", 0)?;
            ledger.tick(path, 0)?;
        }
        // Echo fixed fixture bytes through two real child pipes. Both children
        // must be waiting for input before either exchange can finish.
        let started = std::cell::Cell::new(0);
        let fixture = async |job: &Job, name: &str, source: &str| -> Result<Reply> {
            let mut child = Command::new("/bin/cat")
                .env_clear()
                .current_dir(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            started.set(started.get() + 1);
            tokio::task::yield_now().await;
            assert_eq!(started.get(), 2);
            let bytes = if name == "a" {
                vec![b'x'; 4097]
            } else {
                serde_json::to_vec(&Reply {
                    job_id: job.id,
                    worker: name.into(),
                    attempt: job.attempt,
                    excerpt: source.into(),
                    line: 1,
                    answer: "7".into(),
                })?
            };
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            let result = exchange(&mut child, &bytes, deadline).await;
            assert!(child.id().is_none());
            if name == "a" {
                assert_eq!(
                    result.as_ref().err().unwrap().to_string(),
                    "local worker reply too large"
                );
            }
            result
        };
        let receipt = dispatch(&mut ledger, path, 1, tasks, fixture)?;
        assert_eq!(
            receipt,
            serde_json::json!({"outcomes":["worker_error","accepted"]})
        );
        drop(ledger);
        let mut ledger = Ledger::open(&db)?;
        assert_eq!(ledger.job(path, "b")?.unwrap().state, "done");
        assert!(!ledger.complete_job(path, "a", 1, 2)?);
        assert!(ledger.tick(path, 29)?.is_none());
        let retry = ledger.tick(path, 30)?.unwrap();
        assert_eq!((retry.event_id.as_str(), retry.attempt), ("a", 2));
        let source = "workers = 7";
        ledger.assign_job(path, "a", 2, 30, "retry", source)?;
        let reply = Reply {
            job_id: retry.id,
            worker: "retry".into(),
            attempt: 2,
            line: 1,
            excerpt: source.into(),
            answer: "7".into(),
        };
        assert!(ledger.verify_job(path, "a", 31, source, &reply)?);
        assert_eq!(ledger.job(path, "a")?.unwrap().state, "done");
        Ok(())
    }

    #[test]
    fn rejected_or_failed_reply_does_not_prevent_peer_completion() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path();
        let mut ledger = Ledger::open(":memory:")?;
        let [a, b] = ["a", "b"].map(|name| Task {
            event: name.into(),
            attempt: 1,
            worker: name.into(),
            source: "workers = 7".into(),
        });
        for t in [&a, &b] {
            ledger.enqueue(path, &t.event, "demo", 0)?;
            ledger.tick(path, 0)?;
            ledger.assign_job(path, &t.event, t.attempt, 0, &t.worker, &t.source)?;
        }
        let peer = || {
            Some(Ok(Reply {
                job_id: 2,
                attempt: 1,
                worker: "b".into(),
                line: 1,
                excerpt: b.source.clone(),
                answer: "7".into(),
            }))
        };
        assert_eq!(a.settle(&mut ledger, path, 1, peer()), "rejected");
        assert_eq!(
            a.settle(&mut ledger, path, 1, Some(Err("worker failed".into()))),
            "worker_error"
        );
        assert_eq!(b.settle(&mut ledger, path, 1, peer()), "accepted");
        assert_eq!(b.settle(&mut ledger, path, 1, peer()), "rejected");
        assert_eq!(ledger.tick(path, 30)?.unwrap().event_id, "a");
        Ok(())
    }

    #[tokio::test]
    async fn failed_exchange_reaps_worker_and_preserves_assignment_for_retry() -> Result<()> {
        // Reinvoke the test binary only. Both fixtures keep the output pipe open
        // so an oversized reply must be rejected without waiting for EOF.
        if let Ok(mode) = std::env::var(FIXTURE) {
            if mode == "oversized" {
                use std::io::Write;
                let mut out = std::io::stdout().lock();
                out.write_all(&[b'x'; 4097])?;
                out.flush()?;
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
            return Ok(());
        }
        check_recovery(
            "silent",
            Duration::from_millis(150),
            "local worker timed out",
        )
        .await?;
        check_recovery(
            "oversized",
            Duration::from_secs(5),
            "local worker reply too large",
        )
        .await
    }

    async fn check_recovery(mode: &str, budget: Duration, expected: &str) -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path();
        let db = path.join("ledger");
        let mut ledger = Ledger::open(&db)?;
        let source = "workers = 42";
        let id = ledger.enqueue(path, "test", "demo", 10)?.id;
        ledger.tick(path, 10)?;
        let first = ledger.assign_job(path, "test", 1, 10, "A", source)?;
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "dispatch::tests::failed_exchange_reaps_worker_and_preserves_assignment_for_retry",
            ])
            .env_clear()
            .env(FIXTURE, mode)
            .current_dir(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let deadline = tokio::time::Instant::now() + budget;
        let failed = exchange(&mut child, b"{}", deadline).await;
        assert_eq!(
            failed.as_ref().err().expect("worker must fail").to_string(),
            expected
        );
        let task = Task {
            event: "test".into(),
            attempt: 1,
            worker: "A".into(),
            source: source.into(),
        };
        assert_eq!(
            task.settle(&mut ledger, path, 11, Some(failed)),
            "worker_error"
        );
        assert!(child.id().is_none());
        assert!(!child.try_wait()?.unwrap().success());
        drop(ledger);
        let mut ledger = Ledger::open(&db)?;
        assert_eq!(ledger.job(path, "test")?, Some(first));
        assert!(!ledger.complete_job(path, "test", 1, 11)?);
        assert!(ledger.tick(path, 39)?.is_none());
        assert_eq!(ledger.tick(path, 40)?.unwrap().attempt, 2);
        ledger.assign_job(path, "test", 2, 40, "B", source)?;
        let mut reply = Reply {
            job_id: id,
            worker: "A".into(),
            attempt: 1,
            line: 1,
            excerpt: source.into(),
            answer: "42".into(),
        };
        assert!(!ledger.verify_job(path, "test", 41, source, &reply)?);
        reply.worker = "B".into();
        reply.attempt = 2;
        assert!(ledger.verify_job(path, "test", 41, source, &reply)?);
        assert_eq!(ledger.job(path, "test")?.unwrap().state, "done");
        Ok(())
    }
}
